//! The `ensemble` character of `chorus`.
mod common;
use autosynth::Options;
use common::{at_hz, render, render_with, rms_db, tone};
use serde_json::{json, Value};
use std::f64::consts::TAU;

/// An osc through a chorus, held to the end of so many beats at 120 bpm.
fn patch(osc: Value, beats: u32, chorus: Value) -> Value {
    let mut p = tone(
        osc,
        json!([{"bar": 0, "beat": 0, "length_beats": beats, "note": "A2"}]),
    );
    p["instrument"]["shared_nodes"] =
        json!([{"id": "ens", "type": "chorus", "inputs": {"in": "voices"}, "params": chorus}]);
    p["instrument"]["out"] = json!("ens");
    p["instrument"]["guard"] = json!("off");
    p["performance"]["bars"] = json!(beats.div_ceil(4));
    p["performance"]["loop"] = json!(false);
    p
}

fn go(p: &Value) -> (Vec<f32>, Vec<f32>) {
    let x = render_with(p, &Options::default());
    (x.left, x.right)
}

fn mono(p: &Value) -> Vec<f32> {
    let (l, r) = go(p);
    l.iter().zip(&r).map(|(l, r)| 0.5 * (l + r)).collect()
}

/// The furthest a tenth of a second lies from the mean level, and the mean.
fn swing(x: &[f32]) -> (f64, f64) {
    let mean = rms_db(x);
    let parts = x.chunks_exact(4800).map(|c| (rms_db(c) - mean).abs());
    (parts.fold(0.0, f64::max), mean)
}

/// Up to 4 ms the six copies hold a saw at 110 Hz steady in mono; further out
/// its fundamental, which then turns by more than a cycle, comes and goes.
#[test]
fn a_saw_in_mono_swings_only_when_the_copies_are_far_apart() {
    let (mut near, mut far, mut mixed) = (0.0f64, 0.0f64, 0.0f64);
    for depth in [1.0, 2.0, 3.0, 4.0, 5.0, 7.0, 8.0, 10.0, 12.0, 15.0] {
        for rate in [0.2, 0.3, 0.4, 0.67, 1.0, 1.5] {
            for mix in [0.4, 1.0] {
                let chorus = json!({"character": "ensemble", "depth_ms": depth, "rate_hz": rate, "mix": mix});
                let x = mono(&patch(json!({"wave": "saw"}), 42, chorus));
                let (off, _) = swing(&x[24_000..984_000]);
                println!("{depth} ms, {rate} Hz, mix {mix}: {off:.2} dB");
                let most = match (depth <= 4.0, mix < 1.0) {
                    (_, true) => &mut mixed,
                    (true, _) => &mut near,
                    _ => &mut far,
                };
                *most = most.max(off);
            }
        }
    }
    println!("near {near:.2}, far {far:.2}, mix 0.4 {mixed:.2}");
    assert!(
        near < 3.0 && mixed < 3.0 && far < 6.0,
        "{near} {far} {mixed}"
    );
}

#[test]
fn a_delay_shorter_than_the_depth_is_held_at_it() {
    let at = |delay: f64| {
        let chorus = json!({"character": "ensemble", "depth_ms": 15, "delay_ms": delay});
        go(&patch(json!({"wave": "saw"}), 4, chorus))
    };
    assert!(at(1.0) == at(14.0) && at(14.0) != at(20.0));
}

#[test]
fn its_level_is_that_of_the_dry_sound() {
    let level = |depth: f64, mix: f64| {
        let chorus = json!({"character": "ensemble", "depth_ms": depth, "mix": mix});
        let mut p = patch(json!({}), 8, chorus);
        p["instrument"]["voice_nodes"][0] =
            json!({"id": "osc", "type": "noise", "params": {"color": "pink"}});
        rms_db(&go(&p).0[9600..190_000])
    };
    let dry = level(0.0, 0.0);
    for depth in [0.0, 0.1, 0.5, 2.0, 5.0, 15.0] {
        let off = level(depth, 1.0) - dry;
        println!("{depth} ms: {off:+.2} dB");
        assert!(off.abs() < 0.6, "{depth} ms: {off:+.2} dB");
    }
}

/// What the copies of a sine at 1 kHz are, by their formula, against what is
/// played at the fastest and deepest movement.
#[test]
fn nothing_but_the_movement_is_heard() {
    for rate in [22_050, 48_000] {
        let osc = json!({"wave": "sine", "fixed_hz": 1000});
        let chorus = json!({"character": "ensemble", "depth_ms": 15, "delay_ms": 20, "rate_hz": 10, "mix": 1});
        let mut p = patch(osc, 4, chorus);
        p["instrument"]["oversample"] = json!(1);
        let o = Options {
            rate,
            ..Options::default()
        };
        let x = render_with(&p, &o).left;
        let fs = f64::from(rate);
        let from = rate as usize / 2;
        let n = rate as usize;
        let copies = |i: usize, turn: f64| -> f64 {
            let t = i as f64 / fs;
            let third = |k: usize| {
                let at = k as f64 / 3.0;
                let slow = (TAU * (10.0 * t + at)).sin();
                let fast = (TAU * (6.0 * t + at)).sin();
                let late = 0.020 + 0.015 * (0.9 * slow + 0.1 * fast);
                (TAU * (1000.0 * (t - late) + turn)).sin()
            };
            (0..3).map(third).sum()
        };
        // The phase and the level of the sine come out of a fit.
        let wave = |turn| -> Vec<f64> { (from..from + n).map(|i| copies(i, turn)).collect() };
        let (s, c) = (wave(0.0), wave(0.25));
        let dot = |a: &[f64], b: &[f64]| a.iter().zip(b).map(|(a, b)| a * b).sum::<f64>();
        let y: Vec<f64> = x[from..from + n].iter().map(|x| f64::from(*x)).collect();
        let (ss, sc, cc) = (dot(&s, &s), dot(&s, &c), dot(&c, &c));
        let (ys, yc) = (dot(&y, &s), dot(&y, &c));
        let det = ss * cc - sc * sc;
        let (a, b) = ((ys * cc - yc * sc) / det, (yc * ss - ys * sc) / det);
        let left: Vec<f32> = (0..n)
            .map(|i| (y[i] - a * s[i] - b * c[i]) as f32)
            .collect();
        // The input is at -12 dBFS; the rest is given for one at 0.
        let most = (1..500)
            .map(|k| at_hz(&left, rate, 20.0 * f64::from(k)))
            .fold(-300.0, f64::max)
            + 12.0;
        println!(
            "{rate}: {most:.1} dBFS, all of it {:.1}",
            rms_db(&left) + 12.0
        );
        assert!(
            rms_db(&left) + 12.0 < -90.0 && most < -90.0,
            "{rate}: {most}"
        );
    }
}

#[test]
fn a_part_hears_an_ensemble_where_the_whole_does() {
    for moves in [false, true] {
        for looped in [false, true] {
            let late = json!({"character": "ensemble", "delay_ms": 40, "depth_ms": 15});
            let mut p = patch(json!({"wave": "sine"}), 4, late);
            p["performance"]["loop"] = json!(looped);
            if moves {
                p["performance"]["automation"] = json!([{"target": "ens.rate_hz",
                    "points": [{"beat": 0, "value": 0.5}, {"beat": 4, "value": 6}]}]);
            }
            let whole = render(&p);
            let part = render_with(
                &p,
                &Options {
                    window: Some((1.3, 2.0)),
                    ..Options::default()
                },
            );
            for (w, x) in [(&whole.left, &part.left), (&whole.right, &part.right)] {
                let pairs = w[31_200..].iter().zip(x);
                let apart = pairs.map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
                assert!(apart < 1e-6, "{moves} {looped}: {apart}");
            }
        }
    }
}

#[test]
fn without_mix_an_ensemble_changes_nothing() {
    let p = patch(
        json!({"wave": "saw"}),
        2,
        json!({"character": "ensemble", "mix": 0}),
    );
    let mut dry = p.clone();
    dry["instrument"]["out"] = json!("voices");
    dry["instrument"]["shared_nodes"] = json!([]);
    let (a, b) = (go(&p), go(&dry));
    let n = a.0.len().min(b.0.len());
    assert!(n > 48_000 && a.0[..n] == b.0[..n] && a.1[..n] == b.1[..n]);
}

#[test]
fn the_last_copy_is_heard_and_then_silence() {
    let mut p = patch(
        json!({"wave": "sine"}),
        4,
        json!({"character": "ensemble", "mix": 1, "delay_ms": 40, "depth_ms": 15, "rate_hz": 10}),
    );
    p["instrument"]["voice_nodes"][1]["params"]["release_ms"] = json!(1);
    p["performance"]["notes"][0]["length_beats"] = json!(2);
    let x = go(&p).0;
    let end = x.iter().rposition(|x| *x != 0.0).unwrap();
    let ms = (end as f64 - 48_000.0) / 48.0;
    println!("the last copy ends {ms:.1} ms after the note");
    // The furthest copy is at most 55 ms late, and one of three is near that.
    assert!(ms > 45.0 && ms < 65.0 && x.len() > 60_000, "{ms}");
}
