//! What hands do to a string of `pluck`: bends, ties, strings and mutes.
mod common;
use autosynth::measure::{loudness, Sound};
use autosynth::variant::Patch;
use autosynth::{Options, Registry};
use common::*;
use serde_json::{json, Value};
use std::f64::consts::TAU;

/// Notes on a plain `pluck`, two beats a second.
fn plucked(params: Value, notes: Value) -> Value {
    json!({
        "instrument": {
            "voice_nodes": [{"id": "str", "type": "pluck", "params": params}],
            "voice_out": "str", "guard": "off"
        },
        "performance": {"beats": 8, "bpm": 120, "gain_db": -12, "notes": notes}
    })
}

fn at_rate(p: &Value, rate: u32) -> Vec<f32> {
    let o = Options {
        rate,
        ..Options::default()
    };
    render_with(p, &o).left
}

fn long() -> Value {
    json!({"decay_s": 6, "release_s": 6})
}

/// The partial `k` round frame `at` against a pitch that moves: its level,
/// and its phase in cycles. `turns` are the cycles that were asked for.
fn partial(x: &[f32], turns: &[f64], k: f64, at: usize) -> (f64, f64) {
    let (mut re, mut im, mut sum) = (0.0, 0.0, 0.0);
    let far = |i: usize| (turns[i] - turns[at]) / 4.0;
    let mut add = |i: usize| {
        // A Hann window over four cycles leaves the other partials out.
        let w = 0.5 + 0.5 * (TAU * far(i)).cos();
        let w = w * (turns[i] - turns[i - 1]);
        let (s, c) = (TAU * (k * turns[i]).fract()).sin_cos();
        re += f64::from(x[i]) * w * c;
        im -= f64::from(x[i]) * w * s;
        sum += w;
    };
    (1..at)
        .rev()
        .take_while(|&i| far(i) > -0.5)
        .for_each(&mut add);
    (at..x.len())
        .take_while(|&i| far(i) < 0.5)
        .for_each(&mut add);
    (2.0 * re.hypot(im) / sum, im.atan2(re) / TAU)
}

/// The cycles of a pitch in semitones over `hz`, a function of seconds.
fn turns(rate: u32, frames: usize, hz: f64, st: impl Fn(f64) -> f64) -> Vec<f64> {
    let mut sum = 0.0;
    (0..frames)
        .map(|i| {
            sum += hz * (st(i as f64 / f64::from(rate)) / 12.0).exp2() / f64::from(rate);
            sum
        })
        .collect()
}

/// Cents of a partial off the pitch asked for, over 40 ms round a time.
fn off(x: &[f32], turns: &[f64], rate: u32, k: f64, s: f64) -> f64 {
    let at = |s: f64| (s * f64::from(rate)) as usize;
    let (a, b) = (at(s - 0.02), at(s + 0.02));
    let d = partial(x, turns, k, b).1 - partial(x, turns, k, a).1;
    1200.0 * (1.0 + (d - d.round()) / (turns[b] - turns[a]) / k).log2()
}

fn largest_step(x: &[f32]) -> f32 {
    let steps = x.windows(2).map(|w| (w[1] - w[0]).abs());
    steps.fold(0.0, f32::max)
}

fn apart(a: &[f32], b: &[f32]) -> f32 {
    a.iter()
        .zip(b)
        .map(|(a, b)| (a - b).abs())
        .fold(0.0, f32::max)
}

#[test]
fn a_bend_follows_its_curve_and_keeps_the_level() {
    for rate in [22_050, 48_000, 96_000] {
        for (note, hz, most) in [
            ("E1", 41.203, 5),
            ("E2", 82.407, 5),
            ("E4", 329.628, 3),
            ("E6", 1318.51, 1),
        ] {
            let play = |bend: Value| {
                let n = json!([{"bar": 0, "beat": 0, "length_beats": 7, "note": note, "string": 1, "bend": bend}]);
                at_rate(&plucked(long(), n), rate)
            };
            let still = play(json!([]));
            let flat = turns(rate, still.len(), hz, |_| 0.0);
            for st in [1.0, -1.0, 2.0] {
                // From 1.5 s, in 100 ms a semitone.
                let long = 0.1 * f64::abs(st);
                let x =
                    play(json!([{"beat": 3, "value": 0}, {"beat": 3.0 + 2.0 * long, "value": st}]));
                let asked = turns(rate, x.len(), hz, |t| {
                    st * ((t - 1.5) / long).clamp(0.0, 1.0)
                });
                for s in [1.55, 1.58, 1.62, 1.7, 2.0] {
                    for k in 1..=most {
                        let k = f64::from(k);
                        let own = off(&still, &flat, rate, k, 1.6);
                        let c = off(&x, &asked, rate, k, s) - own;
                        assert!(
                            c.abs() < 2.0,
                            "{rate} {note} {st} at {s}, partial {k}: {c:.2} cents"
                        );
                    }
                }
                if st.abs() < 1.5 {
                    for s in [1.53, 1.57, 1.6] {
                        let i = (s * f64::from(rate)) as usize;
                        let l = partial(&x, &asked, 1.0, i).0 / partial(&still, &flat, 1.0, i).0;
                        let l = 20.0 * l.log10();
                        assert!(l.abs() < 1.0, "{rate} {note} {st} at {s}: {l:.2} dB");
                    }
                }
                let near = |a: f64, b: f64| {
                    let at = |s: f64| (s * f64::from(rate)) as usize;
                    largest_step(&x[at(a)..at(b)])
                };
                let (before, on) = (near(1.3, 1.49), near(1.5, 1.8));
                assert!(on < 1.3 * before, "{rate} {note}: {on} over {before}");
            }
        }
    }
}

#[test]
fn an_lfo_bends_a_ringing_string() {
    let mut p = plucked(
        long(),
        json!([{"bar": 0, "beat": 0, "length_beats": 7, "note": "A3"}]),
    );
    let nodes = p["instrument"]["voice_nodes"].as_array_mut().unwrap();
    nodes.push(json!({"id": "wave", "type": "lfo", "params": {"rate_hz": 5, "start": "note"}}));
    p["instrument"]["modulation"] = json!([{"from": "wave", "to": "str.bend_st", "amount": 0.3}]);
    let x = at_rate(&p, 48_000);
    let asked = turns(48_000, x.len(), 220.0, |t| 0.3 * (TAU * 5.0 * t).sin());
    for k in 0..10 {
        let s = 0.5 + 0.037 * f64::from(k);
        let c = off(&x, &asked, 48_000, 1.0, s);
        assert!(c.abs() < 2.0, "{s}: {c:.2} cents");
    }
}

#[test]
fn a_bend_moves_any_source_and_a_glide_starts_where_it_stands() {
    let mut p = tone(
        json!({"wave": "sine"}),
        json!([
            {"bar": 0, "beat": 0, "length_beats": 1, "note": "A3",
                "bend": [{"beat": 0.2, "value": 0}, {"beat": 0.6, "value": 2, "curve": "hold"}]},
            {"bar": 0, "beat": 1, "length_beats": 2.5, "note": "E4", "slide": true}
        ]),
    );
    p["instrument"]["voice"] = json!({"mode": "mono", "glide_ms": 400});
    let x = at_rate(&p, 48_000);
    let asked = turns(48_000, x.len(), 220.0, |t| {
        if t < 0.5 {
            2.0 * ((t - 0.1) / 0.2).clamp(0.0, 1.0)
        } else {
            2.0 + 5.0 * ((t - 0.5) / 0.4).min(1.0)
        }
    });
    for s in [0.05, 0.2, 0.4, 0.55, 0.7, 1.2] {
        let c = off(&x, &asked, 48_000, 1.0, s);
        assert!(c.abs() < 1.0, "{s}: {c:.2} cents");
    }
}

/// Cents of a sine line off the pitch asked for, at some seconds.
fn sine_off(p: &Value, rounds: usize, st: impl Fn(f64) -> f64, at: &[f64]) {
    let x = at_rate(p, 48_000);
    let x: Vec<f32> = (0..rounds).flat_map(|_| x.iter().copied()).collect();
    let asked = turns(48_000, x.len(), 220.0, st);
    for &s in at {
        let c = off(&x, &asked, 48_000, 1.0, s);
        assert!(c.abs() < 1.0, "{s}: {c:.2} cents");
    }
}

#[test]
fn a_bend_runs_in_beats_and_along_its_curves() {
    for bpm in [47.0, 120.0, 203.7] {
        let mut p = tone(
            json!({"wave": "sine"}),
            json!([{"bar": 0, "beat": 0.5, "length_beats": 3.4, "note": "A3", "bend": [
                {"beat": 0, "value": 0, "curve": "hold"},
                {"beat": 0.8, "value": 2, "curve": "smooth"},
                {"beat": 1.8, "value": -3, "curve": "ease_in"},
                {"beat": 2.8, "value": 4}
            ]}]),
        );
        p["performance"]["bpm"] = json!(bpm);
        let beat = 60.0 / bpm;
        let bend = |s: f64| match s / beat - 0.5 {
            b if b < 0.8 => 0.0,
            b if b < 1.8 => {
                let t = b - 0.8;
                2.0 - 5.0 * t * t * (3.0 - 2.0 * t)
            }
            b if b < 2.8 => -3.0 + 7.0 * (b - 1.8).powi(3),
            _ => 4.0,
        };
        let at = [0.9, 1.15, 1.55, 1.8, 2.05, 2.55, 2.9, 3.1, 3.5].map(|b| b * beat);
        sine_off(&p, 1, bend, &at);
    }
}

#[test]
fn a_mono_loop_bends_in_every_round() {
    // Two seconds a round; the last note is held over the seam.
    let up = |b: f64| (b / 0.5).clamp(0.0, 1.0);
    for first in [false, true] {
        let mut p = tone(
            json!({"wave": "sine"}),
            json!([
                {"bar": 0, "beat": 0, "length_beats": 2, "note": "A3", "slide": first,
                    "bend": [{"beat": 0.5, "value": 0}, {"beat": 1, "value": 2}]},
                {"bar": 0, "beat": 2, "length_beats": if first { 2.0 } else { 1.9 }, "note": "C4", "slide": true,
                    "bend": [{"beat": 0, "value": -1}, {"beat": 0.5, "value": 0}]}
            ]),
        );
        p["instrument"]["voice"] = json!({"mode": "mono", "legato": true});
        p["performance"]["loop"] = json!(true);
        let bend = |s: f64| match (2.0 * s).rem_euclid(4.0) {
            b if b < 2.0 => 2.0 * up(b - 0.5),
            b => 2.0 + up(b - 2.0),
        };
        let mut at = vec![0.1, 0.3, 0.4, 0.7, 1.07, 1.15, 1.5, 2.1, 2.35];
        if first {
            // Without a break over the seam.
            at.extend([1.96, 2.04]);
        }
        sine_off(&p, 2, bend, &at);
    }
}

/// A2, then a second later a note tied to it on the same string.
fn tied(note: &str, params: Value) -> Value {
    plucked(
        params,
        json!([
            {"bar": 0, "beat": 0, "length_beats": 1, "note": "A2", "string": 5},
            {"bar": 0, "beat": 2, "length_beats": 5, "note": note, "string": 5, "slide": true}
        ]),
    )
}

#[test]
fn a_tied_note_moves_the_ringing_string_without_a_click() {
    for rate in [22_050, 48_000, 96_000] {
        let r = rate as usize;
        for (note, st) in [("B2", 2.0), ("E2", -5.0), ("A3", 12.0)] {
            let x = at_rate(&tied(note, long()), rate);
            let before = largest_step(&x[r * 8 / 10..r - 2]);
            let on = largest_step(&x[r - 2..r * 11 / 10]);
            // The same wave run through faster is steeper by as much.
            let steeper = f32::max(1.0, 2f32.powf(st / 12.0));
            assert!(on < 1.05 * steeper * before, "{rate} {note}: {on} {before}");
            let hz = 110.0 * f64::from(2f32.powf(st / 12.0));
            let asked = turns(rate, x.len(), hz, |_| 0.0);
            for s in [1.07, 1.3, 2.0] {
                let c = off(&x, &asked, rate, 1.0, s);
                assert!(c.abs() < 2.0, "{rate} {note} at {s}: {c:.2} cents");
            }
        }
    }
}

#[test]
fn a_hammer_strikes_the_string_anew_and_lets_it_ring() {
    let ring = |hammer: f64| {
        let p = json!({"decay_s": 1.2, "release_s": 1.2, "hammer": hammer});
        at_rate(&tied("B2", p), 48_000)
    };
    let (none, some, more) = (ring(0.0), ring(0.2), ring(0.6));
    // The filter back to the output rate hears 32 samples ahead.
    assert_eq!(none[..47_900], some[..47_900]);
    let l = |x: &[f32]| rms_db(&x[48_000 + 1_000..48_000 + 6_000]);
    assert!(l(&some) > l(&none) + 3.0, "{} {}", l(&some), l(&none));
    assert!(l(&more) > l(&some) + 6.0, "{} {}", l(&more), l(&some));
    // It counts its end from the new strike: 1.2 s after the first it still
    // rings.
    let late = rms_db(&more[67_200..72_000]);
    assert!(late > l(&more) - 35.0, "{late}");
    let pick = rms_db(&more[1_000..6_000]);
    assert!(l(&more) < pick, "a hammer of 0.6 is softer than the pick");
}

#[test]
fn a_struck_string_stops_its_last_note_and_no_other() {
    let n = |note: &str, beat: f64, string: Value| {
        let mut n = json!({"bar": 0, "beat": beat, "length_beats": 4, "note": note});
        if !string.is_null() {
            n["string"] = string;
        }
        n
    };
    for rate in [22_050, 48_000, 96_000] {
        let play = |notes: Value| at_rate(&plucked(long(), notes), rate);
        let low = n("E2", 0.0, json!(6));
        let old = n("A2", 0.0, json!(5));
        let new = n("C3", 2.0, json!(5));
        let all = play(json!([low, old, new]));
        let rest = play(json!([low, new]));
        // What is left is the old note alone.
        let left: Vec<f32> = all.iter().zip(&rest).map(|(a, b)| a - b).collect();
        let r = rate as usize;
        assert!(rms_db(&left[r * 9 / 10..r]) > -55.0);
        let gone = left[r + r / 100..].iter().fold(0f32, |a, x| a.max(x.abs()));
        assert!(gone < 1e-6, "{rate}: {gone}");
        let (before, on) = (
            largest_step(&left[r * 8 / 10..r]),
            largest_step(&left[r - 1..r + r / 100]),
        );
        assert!(on < 1.1 * before, "{rate}: {on} over {before}");
        // On another string it rings on.
        let both = play(json!([low, old, n("C3", 2.0, json!(4))]));
        assert!(rms_db(&both[r + r / 100..2 * r]) > rms_db(&all[r + r / 100..2 * r]));
    }
}

#[test]
fn a_wide_jump_keeps_its_pitch_and_never_grows() {
    let peak = |x: &[f32]| x.iter().fold(0f32, |a, x| a.max(x.abs()));
    for rate in [22_050, 48_000, 96_000] {
        let r = rate as usize;
        for (from, to, hz) in [
            ("C1", "C8", 4186.009),
            ("E1", "C8", 4186.009),
            ("E1", "E6", 1318.51),
            ("C8", "E1", 41.2034),
            ("C8", "C1", 32.7032),
            ("E6", "E1", 41.2034),
        ] {
            for bright in [0.0, 0.05, 0.1, 0.15, 0.2, 0.25, 0.5, 0.75, 1.0] {
                let place = format!("{rate} {from} to {to} at {bright}");
                let n = |note: &str, beat: f64, long: f64, slide: bool| json!({"bar": 0, "beat": beat, "length_beats": long, "note": note, "string": 1, "slide": slide});
                let play = |notes: Value| {
                    at_rate(
                        &plucked(json!({"brightness": bright, "decay_s": 20}), notes),
                        rate,
                    )
                };
                let x = play(json!([n(from, 0.0, 0.2, false), n(to, 0.2, 7.0, true)]));
                let fresh = peak(&play(json!([n(to, 0.0, 7.0, false)])));
                let tie = r / 10;
                let (before, after) = (peak(&x[tie - r / 30..tie - 40]), peak(&x[tie - 40..]));
                // It rings on, or it is struck again when it was silent.
                let most = f32::max(1.05 * before, 1.6 * fresh);
                assert!(after < most, "{place}: {before} {after} {fresh}");
                if before > 0.004 {
                    assert!(after < 1.05 * before, "{place}: {before} {after}");
                } else if before < 1e-4 {
                    assert!(after > 0.5 * fresh, "{place}: {after} {fresh}");
                }
                let asked = turns(rate, x.len(), hz, |_| 0.0);
                let s = 0.13 + 2.0 / hz;
                let level = partial(&x, &asked, 1.0, (s * f64::from(rate)) as usize).0;
                if before > 0.004 && level > 1e-4 {
                    let c = off(&x, &asked, rate, 1.0, s);
                    assert!(c.abs() < 2.0, "{place}: {c:.2} cents");
                }
            }
        }
    }
}

#[test]
fn a_tie_to_a_dead_string_strikes_it() {
    let hit = |x: &[f32]| rms_db(&x[96_500..100_000]);
    let two = |params: Value, slide: bool| {
        let notes = json!([
            {"bar": 0, "beat": 0, "length_beats": 1, "note": "E2", "string": 1},
            {"bar": 1, "beat": 0, "length_beats": 3, "note": "G2", "string": 1, "slide": slide}
        ]);
        plucked(params, notes)
    };
    // Its voice is over: 1.5 s of decay, 2 s to the tie.
    let (tied, struck) = (
        at_rate(&two(json!({}), true), 48_000),
        at_rate(&two(json!({}), false), 48_000),
    );
    assert!((hit(&tied) - hit(&struck)).abs() < 0.1, "{}", hit(&tied));
    // Its voice goes on, but a hand has silenced it.
    let muted = |to: f64| {
        let mut p = two(json!({"decay_s": 6}), true);
        p["performance"]["automation"] = json!([{"target": "str.mute", "smooth_ms": 0, "points": [
            {"beat": 0, "value": to, "curve": "hold"}, {"beat": 3.9, "value": 0}]}]);
        at_rate(&p, 48_000)
    };
    assert!(
        hit(&muted(1.0)) > hit(&struck) - 6.0,
        "{}",
        hit(&muted(1.0))
    );
    // One that still sounds is not struck.
    assert!(
        hit(&muted(0.0)) < hit(&struck) - 6.0,
        "{}",
        hit(&muted(0.0))
    );
}

/// Seconds to -60 dB of partials 1, 5 and 10 of an A2.
fn decays(mute: f64) -> [f64; 3] {
    let n = json!([{"bar": 0, "beat": 0, "length_beats": 7.9, "note": "A2", "string": 1}]);
    let x = at_rate(&plucked(json!({"mute": mute}), n), 48_000);
    let asked = turns(48_000, x.len(), 110.0, |_| 0.0);
    [1.0, 5.0, 10.0].map(|k| {
        let level = |s: f64| 20.0 * partial(&x, &asked, k, (s * 48_000.0) as usize).0.log10();
        // From the end of the burst over a third of the fall.
        let first = level(0.03);
        let mut s = 0.03;
        while level(s) > first - 20.0 {
            s += 0.002;
        }
        3.0 * (s - 0.03)
    })
}

#[test]
fn a_mute_shortens_every_partial_and_the_highs_most() {
    let all: Vec<[f64; 3]> = (0..=5).map(|k| decays(0.2 * f64::from(k))).collect();
    for (k, w) in all.windows(2).enumerate() {
        for p in 0..3 {
            assert!(w[1][p] < 0.95 * w[0][p], "{k} {p}: {all:?}");
        }
    }
    for d in &all[2..] {
        assert!(d[0] > d[1] && d[1] > d[2], "{all:?}");
    }
    // The lowest falls by the law between its own decay and 0.06 s.
    let want = 1.5 * (0.06f64 / 1.5).powf(0.4);
    assert!((all[2][0] / want - 1.0).abs() < 0.1, "{all:?}");
    assert!(all[5][0] < 0.08, "{all:?}");
}

#[test]
fn a_hand_that_falls_when_the_note_ends_does_not_click() {
    for (rate, note) in [
        (22_050, "E2"),
        (48_000, "E1"),
        (96_000, "E1"),
        (48_000, "E4"),
    ] {
        let n = json!([{"bar": 0, "beat": 0, "length_beats": 2, "note": note}]);
        let mut p = plucked(json!({"decay_s": 6, "release_s": 6, "mute": 1}), n);
        p["instrument"]["modulation"] =
            json!([{"from": "note.gate", "to": "str.mute", "amount": -1}]);
        let x = at_rate(&p, rate);
        let r = rate as usize;
        let (before, on) = (
            largest_step(&x[r * 8 / 10..r - 2]),
            largest_step(&x[r - 2..r * 11 / 10]),
        );
        assert!(on < 1.1 * before, "{rate} {note}: {on} over {before}");
        let fell = rms_db(&x[r * 9 / 10..r]) - rms_db(&x[r * 11 / 10..r * 12 / 10]);
        assert!(fell > 40.0, "{rate} {note}: {fell}");
    }
}

/// A loop in which most of it moves; string 3 goes over the seam and 2 is
/// never struck.
fn busy() -> Value {
    let mut p = plucked(
        json!({"hammer": 0.3, "mute": 0.1, "decay_s": 3, "release_s": 1}),
        json!([
            {"bar": 0, "beat": 0.5, "length_beats": 1, "note": "E3", "string": 3, "slide": true},
            {"bar": 0, "beat": 2.03, "length_beats": 1, "note": "G3", "string": 3,
                "bend": [{"beat": 0.1, "value": 0}, {"beat": 0.7, "value": 2, "curve": "smooth"}]},
            {"bar": 1, "beat": 3, "length_beats": 1, "note": "D3", "string": 3},
            {"bar": 0, "beat": 0, "length_beats": 2, "note": "B3", "string": 2, "slide": true},
            {"bar": 1, "beat": 1, "length_beats": 1, "note": "C4", "string": 2, "slide": true},
            {"bar": 0, "beat": 1, "length_beats": 1, "note": "E2"},
            {"bar": 1, "beat": 0.4, "length_beats": 2, "note": "A2"}
        ]),
    );
    p["performance"]["loop"] = json!(true);
    p["instrument"]["voice"] = json!({"polyphony": 3, "glide_ms": 30});
    let nodes = p["instrument"]["voice_nodes"].as_array_mut().unwrap();
    nodes.push(json!({"id": "wave", "type": "lfo", "params": {"rate_hz": 5}}));
    p["instrument"]["modulation"] = json!([{"from": "wave", "to": "str.bend_st", "amount": 0.2}]);
    p
}

#[test]
fn a_part_with_strings_is_the_same_part_of_the_whole() {
    let mut mono = busy();
    mono["instrument"]["voice"] = json!({"mode": "mono", "glide_ms": 30});
    for n in mono["performance"]["notes"].as_array_mut().unwrap() {
        n.as_object_mut().unwrap().remove("string");
    }
    for p in [busy(), mono] {
        let whole = at_rate(&p, 48_000);
        for (from, long) in [
            (0.0, 1.0),
            (2.5, 1.5),
            (7.0, 1.0),
            (0.0, 2.807),
            (1.0, 1.4003),
            (4.0, 0.503),
        ] {
            let o = Options {
                window: Some((from, long)),
                ..Options::default()
            };
            let x = render_with(&p, &o).left;
            let at = (from * 24_000.0) as usize;
            assert!(rms_db(&x) > -60.0);
            let d = apart(&x, &whole[at..at + x.len()]);
            assert!(d == 0.0, "{from}, {long}: {d}");
        }
    }
}

#[test]
fn a_part_that_ends_beside_a_step_of_the_pitch_is_exact() {
    let n = json!([{"bar": 0, "beat": 0, "length_beats": 7, "note": "E3"}]);
    let mut p = plucked(json!({"brightness": 0.3, "decay_s": 6}), n);
    let nodes = p["instrument"]["voice_nodes"].as_array_mut().unwrap();
    nodes.push(json!({"id": "wave", "type": "lfo", "params": {"rate_hz": 20, "shape": "square"}}));
    p["instrument"]["modulation"] = json!([{"from": "wave", "to": "str.bend_st", "amount": 12}]);
    let whole = at_rate(&p, 48_000);
    // The pitch steps every 1200 frames.
    for frames in (1_190..1_240).step_by(7).chain((2_390..2_440).step_by(7)) {
        let o = Options {
            window: Some((0.0, f64::from(frames) / 24_000.0)),
            ..Options::default()
        };
        let x = render_with(&p, &o).left;
        assert!(apart(&x, &whole[..x.len()]) == 0.0, "{frames}");
    }
}

#[test]
fn a_tie_goes_over_the_seam_of_a_loop() {
    let p = |bars: u32, notes: Value| {
        let mut p = plucked(
            json!({"decay_s": 2, "release_s": 0.3, "hammer": 0.3}),
            notes,
        );
        p["performance"]["beats"] = json!(4 * bars);
        p["performance"]["loop"] = json!(true);
        p
    };
    let first = |bar: u32| json!({"bar": bar, "beat": 0.5, "length_beats": 1, "note": "E3", "string": 1, "slide": true});
    let last =
        |bar: u32| json!({"bar": bar, "beat": 3.2, "length_beats": 0.8, "note": "D3", "string": 1});
    let once = at_rate(&p(1, json!([first(0), last(0)])), 48_000);
    let twice = at_rate(&p(2, json!([first(0), last(0), first(1), last(1)])), 48_000);
    // Before its slide the string still sounds the note of the round before.
    assert!(rms_db(&once[..12_000]) > -55.0);
    let step = largest_step(&once[11_000..11_990]).max(1e-4);
    let seam = (once[0] - once[once.len() - 1]).abs();
    assert!(seam < 3.0 * step, "{seam} {step}");
    // The burst differs from round to round, so the levels are compared.
    for k in 0..8 {
        let (a, b) = (k * 12_000, (k + 1) * 12_000);
        let d = rms_db(&once[a..b]) - rms_db(&twice[96_000 + a..96_000 + b]);
        assert!(d.abs() < 6.0, "{k}: {d}");
    }
    // A string that no note strikes is struck by its first.
    let p = p(1, json!([first(0)]));
    assert!(rms_db(&at_rate(&p, 48_000)[12_000..24_000]) > -50.0);
}

#[test]
fn a_string_is_one_voice_and_a_stolen_one_is_struck_again() {
    let n = |note: &str, beat: f64, string: u32, slide: bool| json!({"bar": 0, "beat": beat, "length_beats": 1, "note": note, "string": string, "slide": slide});
    let play = |notes: Value, most: u32| {
        let mut p = plucked(long(), notes);
        p["instrument"]["voice"] = json!({"polyphony": most});
        render(&p)
    };
    // Two strings are two voices, however often they are struck.
    let o = play(
        json!([
            n("A2", 0.0, 1, false),
            n("E3", 0.5, 2, false),
            n("B2", 1.0, 1, false),
            n("C3", 1.5, 1, true),
            n("F3", 2.0, 2, false)
        ]),
        2,
    );
    assert_eq!((o.report.cost.voices, o.report.cost.stolen_voices), (2, 0));
    // With one voice the second string takes it from the first, whose tied
    // note then has nothing to be tied to.
    let o = play(
        json!([
            n("A2", 0.0, 1, false),
            n("E3", 1.0, 2, false),
            n("B2", 2.0, 1, true)
        ]),
        1,
    );
    assert_eq!((o.report.cost.voices, o.report.cost.stolen_voices), (1, 2));
    assert!(rms_db(&o.left[49_000..60_000]) > -45.0);
}

#[test]
fn strings_count_in_the_cost() {
    let a2 = |more: Value| {
        let mut n = json!({"bar": 0, "beat": 0, "length_beats": 7, "note": "A2"});
        let fields = more.as_object().unwrap().clone();
        n.as_object_mut().unwrap().extend(fields);
        json!([n])
    };
    let cost = |more: Value| {
        let o = render(&plucked(json!({}), a2(more)));
        o.report.cost.estimated_seconds
    };
    let open = cost(json!({}));
    let string = cost(json!({"string": 1}));
    let bent = cost(json!({"bend": [{"beat": 0, "value": 1}]}));
    assert!(open < string && string < bent, "{open} {string} {bent}");
    // A hand that comes later does not shorten what is counted.
    let mut p = plucked(json!({}), a2(json!({})));
    p["instrument"]["modulation"] =
        json!([{"from": "note.accent", "to": "str.mute", "amount": 0.5}]);
    let muted = render(&p).report.cost.estimated_seconds;
    assert!(muted > 1.3 * open, "{open} {muted}");
    let mut p = plucked(json!({"evenness": 0}), a2(json!({})));
    let of = |p: &Value| render(p).report.cost.estimated_seconds;
    assert_eq!(of(&p), open);
    p["instrument"]["voice_nodes"][0]["params"]["evenness"] = json!(0.1);
    assert!(of(&p) > open, "{open} {}", of(&p));
}

#[test]
fn every_strike_of_an_even_string_counts() {
    // Ties strike one voice at two pitches in turn, the lowest there are.
    let cost = |count: usize, evenness: f64, oversample: u32| {
        let n: Vec<Value> = (0..count)
            .map(|i| {
                let note = if i % 2 == 0 { "C0" } else { "D0" };
                json!({"bar": 0, "beat": i as f64 / 128.0, "length_beats": 0.0078125,
                    "note": note, "string": 1, "slide": i > 0})
            })
            .chain([json!({"bar": 0, "beat": 7.9, "length_beats": 0.1, "note": "D0"})])
            .collect();
        let params = json!({"hammer": 1, "bend_st": -12, "evenness": evenness});
        let mut p = plucked(params, json!(n));
        p["instrument"]["oversample"] = json!(oversample);
        let r = Registry::standard();
        let c = Patch::from_json(&p).unwrap().plan(&r).unwrap();
        c.cost(&Options::default()).unwrap().estimated_seconds
    };
    for oversample in [1, 4] {
        let more = |n| cost(n, 1.0, oversample) - cost(n, 0.0, oversample);
        // A table for the 2445 partials of 8.2 Hz up to 20 kHz, at eight
        // points each: at least a nanosecond for each of its butterflies.
        let table = 32_768.0 * 15.0 / 2.0 * 1e-9;
        let each = (more(1001) - more(1)) / 1000.0;
        assert!(each > table, "x{oversample}: {each} s a strike");
        // It does not grow with the rate beyond the reading of the cycle.
        assert!(each < 0.01, "x{oversample}: {each} s a strike");
    }
}

#[test]
fn an_even_high_note_is_even_too() {
    for (rate, note) in [(48_000, "C8"), (22_050, "C7")] {
        let spread = |evenness: f64| {
            let n: Vec<Value> = (0..32)
                .map(|i| json!({"bar": 0, "beat": i, "length_beats": 0.9, "note": note}))
                .collect();
            let params = json!({"release_s": 0.05, "evenness": evenness});
            let mut p = plucked(params, json!(n));
            p["performance"]["beats"] = json!(32);
            p["instrument"]["oversample"] = json!(1);
            let x = at_rate(&p, rate);
            let l = x.chunks_exact(rate as usize / 2).map(rms_db);
            let (a, b) = l.fold((f64::MAX, f64::MIN), |(a, b), l| (a.min(l), b.max(l)));
            b - a
        };
        let (random, even) = (spread(0.0), spread(1.0));
        println!("{rate} {note}: {random:.1} {even:.1} dB");
        assert!(random > 5.0 && even < 1.5, "{rate} {note}: {random} {even}");
    }
}

#[test]
fn evenness_makes_equal_notes_alike_and_keeps_their_average() {
    // A hand that hardly touches takes the way of a string that bends.
    for (rate, note, hz, mute) in [
        (22_050, "E3", 164.814, 0.0),
        (48_000, "E2", 82.407, 0.0),
        (48_000, "E5", 659.255, 0.001),
        (96_000, "A3", 220.0, 0.0),
    ] {
        // For each of 32 notes the loudness and the level of its partials.
        let play = |evenness: f64| {
            let n: Vec<Value> = (0..32)
                .map(|i| json!({"bar": 0, "beat": i, "length_beats": 0.9, "note": note}))
                .collect();
            let params = json!({"release_s": 0.05, "evenness": evenness, "mute": mute});
            let mut p = plucked(params, json!(n));
            p["performance"]["beats"] = json!(32);
            let x = at_rate(&p, rate);
            let notes: Vec<Vec<f32>> = (x.chunks_exact(rate as usize / 2))
                .map(<[f32]>::to_vec)
                .collect();
            let loud: Vec<f64> = (notes.iter())
                .map(|x| {
                    let (left, right) = (&x[..], &x[..]);
                    loudness(&Sound { rate, left, right }).unwrap()
                })
                .collect();
            let partials: Vec<Vec<f64>> = (1..=7)
                .map(|k| {
                    let of = |x: &Vec<f32>| at_hz(x, rate, hz * f64::from(k));
                    notes.iter().map(of).collect()
                })
                .collect();
            (notes, loud, partials)
        };
        let range = |x: &[f64]| {
            let over = |a: f64, f: fn(f64, f64) -> f64| x.iter().copied().fold(a, f);
            over(f64::MIN, f64::max) - over(f64::MAX, f64::min)
        };
        let mean = |x: &[f64]| {
            let p: f64 = x.iter().map(|x| 10f64.powf(x / 10.0)).sum();
            10.0 * (p / x.len() as f64).log10()
        };
        let (_, loud, partials) = play(0.0);
        let (_, near, _) = play(0.75);
        let (_, half, _) = play(0.5);
        let (notes, even, evens) = play(1.0);
        let [a, b, c] = [&loud, &near, &even].map(|x| range(x));
        println!("{rate} {note}: {a:.1} {b:.1} {c:.1} LU");
        assert!(
            a > 1.5 && c < b && b < a && c < 0.6,
            "{rate} {note}: {a} {b} {c}"
        );
        for x in [&half, &even] {
            let more = mean(x) - mean(&loud);
            assert!(more.abs() < 0.8, "{rate} {note}: {more:.2} LU");
        }
        for (random, even) in partials.iter().zip(&evens) {
            let (a, b) = (range(random), range(even));
            assert!(a > 10.0 && b < 2.0, "{rate} {note}: {a} {b}");
        }
        // The averages of the partials from 4 to 7, an octave.
        let more = mean(&evens[3..].concat()) - mean(&partials[3..].concat());
        assert!(more.abs() < 1.0, "{rate} {note}: {more:.2} dB");
        // Alike, but no copies: the difference is as strong as the notes.
        for x in &notes[1..] {
            let d: Vec<f32> = x.iter().zip(&notes[0]).map(|(a, b)| a - b).collect();
            let d = rms_db(&d) - rms_db(x);
            assert!(d > -3.0, "{rate} {note}: {d}");
        }
    }
}
