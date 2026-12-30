//! The bank of sines: where its partials are, how loud, for how long, and
//! that nothing that moves them clicks.
mod common;
use autosynth::Options;
use common::*;
use serde_json::{json, Value};

/// The pitch of C4.
const C4: f64 = 261.625_565_300_598_6;

const RATES: [u32; 4] = [22_050, 44_100, 48_000, 96_000];

/// One note of a source at a level that no guard touches.
fn note(kind: &str, params: Value, note: &str) -> Value {
    json!({
        "instrument": {
            "voice_nodes": [
                {"id": "x", "type": kind, "params": params},
                {"id": "vca", "type": "amp", "inputs": {"in": "x"}, "params": {"level_db": -20}}
            ],
            "voice_out": "vca",
            "guard": "off"
        },
        "performance": {"beats": 8, "bpm": 120, "notes": [{"bar": 0, "beat": 0, "length_beats": 7.9, "note": note}]}
    })
}

fn at_rate(p: &Value, rate: u32) -> Vec<f32> {
    let o = Options {
        rate,
        ..Options::default()
    };
    render_with(p, &o).left
}

fn lane(p: &mut Value, target: &str, smooth_ms: f64, points: Value) {
    p["performance"]["automation"] =
        json!([{"target": target, "smooth_ms": smooth_ms, "points": points}]);
}

/// The level of a sine `osc` in the same patch.
fn unit(rate: u32) -> f64 {
    let x = at_rate(&note("osc", json!({"wave": "sine"}), "A4"), rate);
    at_hz(&x[..rate as usize], rate, 440.0)
}

/// Each partial is where it was asked for, as loud as it was asked for.
fn holds(params: Value, want: &[(f64, f64)]) {
    let mut worst = (0.0f64, 0.0f64);
    for rate in RATES {
        let x = at_rate(&note("additive", params.clone(), "A4"), rate);
        let x = &x[rate as usize / 2..rate as usize * 5 / 2];
        let one = unit(rate);
        for &(hz, db) in want.iter().filter(|w| w.0 < 0.45 * f64::from(rate)) {
            let (c, d) = (off_pitch(x, rate, hz), at_hz(x, rate, hz) - one - db);
            worst = (worst.0.max(c.abs()), worst.1.max(d.abs()));
            assert!(c.abs() < 0.17, "{rate}: {hz} Hz is off by {c} cents");
            assert!(d.abs() < 0.1, "{rate}: {hz} Hz is off by {d} dB");
        }
    }
    println!("worst: {:.1e} cents, {:.1e} dB", worst.0, worst.1);
}

#[test]
fn listed_partials_are_exact() {
    let list = [
        (0.5, -6.0),
        (1.0, 0.0),
        (2.756, -3.5),
        (5.404, -12.0),
        (8.933, -20.0),
        (13.344, -40.0),
        (21.7, -9.0),
        (22.3, -9.0),
        (40.0, -1.0),
    ];
    let partials: Vec<Value> = list
        .iter()
        .map(|(r, l)| json!({"ratio": r, "level_db": l}))
        .collect();
    let want: Vec<(f64, f64)> = list.iter().map(|(r, l)| (440.0 * r, *l)).collect();
    holds(json!({"partials": partials}), &want);
}

#[test]
fn the_row_tilts_stretches_and_leaves_out_every_second() {
    let row = |of: &dyn Fn(f64) -> (f64, f64)| -> Vec<(f64, f64)> {
        (1..=32).map(|n| of(f64::from(n))).collect()
    };
    let db = |x: f64| 20.0 * x.log10();
    holds(json!({}), &row(&|n| (440.0 * n, -db(n))));
    holds(
        json!({"tilt_db": -4, "stretch": 1.05}),
        &row(&|n| (440.0 * n.powf(1.05), -db(n) - 4.0 * n.log2())),
    );
    holds(
        json!({"odd_even": 0.5, "ratio": 0.5, "tune_st": 12}),
        &row(&|n| {
            (
                440.0 * n,
                -db(n) - if n % 2.0 == 0.0 { db(2.0) } else { 0.0 },
            )
        }),
    );
    for (odd_even, gone) in [(1, 0), (-1, 1)] {
        let x = at_rate(
            &note("additive", json!({"odd_even": odd_even}), "A4"),
            48_000,
        );
        for n in 1..32 {
            let l = at_hz(&x[..48_000], 48_000, 440.0 * f64::from(n));
            assert_eq!(n % 2 == gone, l < -120.0, "{odd_even}, {n}: {l} dB");
        }
    }
}

#[test]
fn after_a_glide_the_partials_are_on_the_pitch() {
    let ratios = [0.5, 1.0, 2.756, 5.404, 8.933];
    let list: Vec<Value> = ratios.iter().map(|r| json!({"ratio": r})).collect();
    let mut worst = 0.0f64;
    for (from, to, hz) in [
        ("A3", "A4", 440.0),
        ("A5", "A4", 440.0),
        ("A4", "C5", 523.251_130_601_197_3),
    ] {
        let mut p = note("additive", json!({"partials": list}), from);
        p["instrument"]["voice"] = json!({"mode": "mono", "legato": true, "glide_ms": 370});
        p["performance"]["notes"] = json!([
            {"bar": 0, "beat": 0, "length_beats": 1.5, "note": from},
            {"bar": 0, "beat": 1, "length_beats": 6.9, "note": to}
        ]);
        for rate in RATES {
            let x = at_rate(&p, rate);
            // The glide ends at 0.87 s.
            let x = &x[rate as usize * 9 / 10..rate as usize * 39 / 10];
            for r in ratios {
                let c = off_pitch(x, rate, hz * r).abs();
                worst = worst.max(c);
                assert!(c < 1e-5, "{from} to {to}, {rate}: {r} is off by {c} cents");
            }
        }
    }
    println!("worst: {worst:.1e} cents");
}

#[test]
fn stretch_stops_at_its_ends() {
    // `note.gate` is 1 while the note is held.
    for (end, amount) in [(1.3, 0.5), (0.7, -0.5)] {
        let mut p = note("additive", json!({}), "A4");
        p["instrument"]["modulation"] =
            json!([{"from": "note.gate", "to": "x.stretch", "amount": amount}]);
        let still = note("additive", json!({"stretch": end}), "A4");
        for rate in RATES {
            let (a, b) = (at_rate(&p, rate), at_rate(&still, rate));
            let held = ..rate as usize * 39 / 10;
            assert!(a[held] == b[held], "{rate}: {end}");
        }
        let place = |n: i32| (440.0 * f64::from(n).powf(end), -20.0 * f64::from(n).log10());
        holds(
            json!({"stretch": end}),
            &(1..=32).map(place).collect::<Vec<_>>(),
        );
    }
}

#[test]
fn a_high_partial_stretched_out_of_the_band_is_gone() {
    let of = |list: Value, rate: u32| {
        at_rate(
            &note("additive", json!({"partials": list, "stretch": 1.3}), "A4"),
            rate,
        )
    };
    for rate in RATES {
        let r = f64::from(rate);
        // The ratio that `stretch` takes to a part of the rate.
        let to = |part: f64| (part * r / 440.0).powf(1.0 / 1.3);
        let alone = of(json!([{"ratio": 1}]), rate);
        for part in [0.491, 0.75, 1.01] {
            let x = of(json!([{"ratio": 1}, {"ratio": to(part)}]), rate);
            assert!(x == alone, "{rate}: {part}");
        }
        // Halfway through its fade, without the filter of oversampling.
        let list = json!([{"ratio": to(0.47)}]);
        let mut p = note("additive", json!({"partials": list, "stretch": 1.3}), "A4");
        p["instrument"]["oversample"] = json!(1);
        let x = at_rate(&p, rate);
        let d = at_hz(&x[..rate as usize], rate, 0.47 * r) - unit(rate);
        println!("{rate}: {d:.4} dB");
        assert!((d + 6.02).abs() < 0.01, "{rate}: {d} dB");
    }
}

/// Seconds to -60 dB of a partial, from its level in two places.
fn decay_of(x: &[f32], rate: u32, hz: f64, within: f64) -> f64 {
    let r = f64::from(rate);
    let (len, gap) = ((0.25 * within * r) as usize, (0.35 * within * r) as usize);
    let at = |from: usize| at_hz(&x[from..from + len], rate, hz);
    60.0 * gap as f64 / r / (at(0) - at(gap))
}

#[test]
fn partials_decay_by_the_law_and_by_their_own() {
    let list = json!([{"ratio": 1}, {"ratio": 3, "decay_s": 0.8}, {"ratio": 5}, {"ratio": 9, "decay_s": 3},
        {"ratio": 14}, {"ratio": 20, "decay_s": 100}]);
    for rate in RATES {
        let p = json!({"partials": list, "decay_s": 2, "damping": 0.25});
        let x = at_rate(&note("additive", p, "A4"), rate);
        for (ratio, want) in [
            (1.0, 2.0),
            (3.0, 0.8),
            (5.0, 2.0 / 3.0),
            (9.0, 3.0),
            (14.0, 2.0 / 7.5),
        ] {
            let got = decay_of(&x, rate, 440.0 * ratio, want);
            let off = got / want - 1.0;
            println!("{rate}, {ratio}: {:.2} % off", 100.0 * off);
            assert!(off.abs() < 0.02, "{rate}, {ratio}: {got} s for {want}");
        }
        let held = &x[rate as usize * 3..rate as usize * 7 / 2];
        let d = at_hz(held, rate, 8800.0) - unit(rate);
        assert!(d.abs() < 0.1, "{rate}: {d} dB");
    }
}

#[test]
fn a_decayed_voice_is_silent_and_a_new_note_brings_it_back() {
    let mut p = note(
        "additive",
        json!({"count": 4, "decay_s": 0.4, "damping": 0}),
        "A4",
    );
    let x = render(&p).left;
    // It is followed to -90 dB: 0.6 s.
    assert!(rms_db(&x[26_000..28_000]) > -110.0);
    assert!(x[28_900..].iter().all(|x| *x == 0.0));
    p["instrument"]["voice"] = json!({"mode": "mono"});
    // One that comes before the end of the last, one tied, one after it.
    p["performance"]["notes"] = json!([
        {"bar": 0, "beat": 0, "length_beats": 0.9, "note": "A4"},
        {"bar": 0, "beat": 0.8, "length_beats": 0.5, "note": "A4"},
        {"bar": 0, "beat": 4, "length_beats": 0.5, "note": "A4"}
    ]);
    let loud = |x: &[f32], at: usize| rms_db(&x[at + 480..at + 1_440]);
    let x = render(&p).left;
    // It is back in 5 ms and decays from there.
    assert!((loud(&x, 19_200) - loud(&x, 0) - 0.75).abs() < 0.1);
    assert!((loud(&x, 96_000) - loud(&x, 0)).abs() < 0.2);
    assert!(x[19_200 + 29_200..95_900].iter().all(|x| *x == 0.0));
    let steepest = |x: &[f32]| x.windows(2).fold(0.0f32, |a, w| a.max((w[1] - w[0]).abs()));
    let (again, first) = (steepest(&x[19_000..19_600]), steepest(&x[..600]));
    assert!(again < 1.02 * first, "{again} after {first}");
    p["instrument"]["voice"]["legato"] = json!(true);
    assert!(loud(&render(&p).left, 19_200) < loud(&x, 0) - 50.0);
}

#[test]
fn one_partial_is_a_sine_osc() {
    let one = json!([{"ratio": 1}]);
    for extra in [
        json!({}),
        json!({"phase": 0.3}),
        json!({"phase_mode": "free", "phase": 0.1}),
        json!({"tune_st": 7, "fine_cents": 20, "ratio": 2}),
        json!({"fixed_hz": 300}),
    ] {
        let (mut a, mut b) = (extra.clone(), extra.clone());
        a["partials"] = one.clone();
        b["wave"] = json!("sine");
        let (mut a, mut b) = (note("additive", a, "A4"), note("osc", b, "A4"));
        for p in [&mut a, &mut b] {
            p["performance"]["notes"][0]["beat"] = json!(0.37);
            p["performance"]["notes"][0]["length_beats"] = json!(6);
        }
        let (a, b) = (render(&a).left, render(&b).left);
        let off = a
            .iter()
            .zip(&b)
            .fold(0.0f32, |m, (a, b)| m.max((a - b).abs()));
        assert!(off < 1e-6, "{extra}: {off}");
    }
    // As with the copies of an `osc`, by the seed.
    let random = |seed: u32| {
        let mut p = note("additive", json!({"phase_mode": "random"}), "A4");
        p["performance"]["seed"] = json!(seed);
        render(&p).left
    };
    assert!(random(1) == random(1) && random(1) != random(2));
}

/// The level of every bin, dB, a sine at full scale at 0.
fn spectrum(x: &[f32]) -> Vec<f64> {
    let n = x.len();
    let window = |i: usize| {
        let t = std::f64::consts::TAU * i as f64 / n as f64;
        0.35875 - 0.48829 * t.cos() + 0.14128 * (2.0 * t).cos() - 0.01168 * (3.0 * t).cos()
    };
    let mut re: Vec<f64> = (0..n).map(|i| f64::from(x[i]) * window(i)).collect();
    let mut im = vec![0.0; n];
    autosynth::dsp::fft(&mut re, &mut im, false);
    let one = 0.35875 * n as f64 / 2.0;
    let power = |k: usize| (re[k].powi(2) + im[k].powi(2)) / (one * one);
    (0..n / 2)
        .map(|k| 10.0 * power(k).max(1e-30).log10())
        .collect()
}

#[test]
fn a_partial_fades_before_the_end_of_the_band_and_does_not_alias() {
    for (rate, over) in [
        (22_050u32, 1),
        (22_050, 2),
        (48_000, 1),
        (48_000, 2),
        (48_000, 4),
    ] {
        let r = f64::from(rate);
        let mut p = note(
            "additive",
            json!({"partials": [{"ratio": 1}], "fixed_hz": 0.24 * r}),
            "A4",
        );
        p["instrument"]["oversample"] = json!(over);
        p["instrument"]["voice_nodes"][1]["params"]["level_db"] = json!(0);
        // Up through the end of the band and back.
        lane(
            &mut p,
            "x.tune_st",
            5.0,
            json!([{"beat": 0, "value": 0}, {"beat": 4, "value": 14}, {"beat": 8, "value": 0}]),
        );
        let x = at_rate(&p, rate);
        let len = 4096;
        let (mut worst, mut quiet) = (-300.0f64, 0);
        for from in (0..x.len() - len).step_by(len / 2) {
            let x = &x[from..from + len];
            if x.iter().all(|x| *x == 0.0) {
                quiet += 1;
                continue;
            }
            let beat = (from + len / 2) as f64 / r * 2.0;
            let hz = 0.24
                * r
                * ((4.0 - (beat - 4.0).abs()) * 3.5 / 12.0)
                    .exp2()
                    .min(0.49 / 0.24);
            if beat > 7.6 {
                break;
            }
            for (k, db) in spectrum(x).into_iter().enumerate() {
                if (k as f64 * r / len as f64 - hz).abs() > 0.02 * r {
                    worst = worst.max(db);
                }
            }
        }
        println!("{rate} x{over}: {worst:.1} dBFS beside the partial, {quiet} silent windows");
        assert!(worst < -90.0, "{rate}: {worst} dBFS");
        assert!(quiet > 1, "{rate}: {quiet}");
        // Its level falls and rises again without a step.
        let peaks: Vec<f32> = x
            .chunks(128)
            .enumerate()
            .filter(|(k, _)| {
                let beat = (k * 128) as f64 / r * 2.0;
                (3.1..4.9).contains(&beat)
            })
            .map(|(_, x)| x.iter().fold(0.0f32, |a, x| a.max(x.abs())))
            .collect();
        let step = peaks
            .windows(2)
            .fold(0.0f32, |a, w| a.max((w[1] - w[0]).abs()));
        assert!(peaks[0] > 0.98 && step < 0.05, "{rate}: {step}");
    }
}

/// The parameters that move, with a low and a high place.
const MOVED: [(&str, f64, f64); 10] = [
    ("tilt_db", -12.0, 0.0),
    ("odd_even", -1.0, 1.0),
    ("stretch", 0.9, 1.1),
    ("detune_cents", 0.0, 100.0),
    ("decay_s", 0.5, 100.0),
    ("damping", 0.0, 1.0),
    ("motion_db", 0.0, 12.0),
    ("motion_hz", 0.01, 10.0),
    ("tune_st", 0.0, 12.0),
    ("fine_cents", -100.0, 100.0),
];

fn above(x: &[f32], hz: f64) -> f32 {
    // Two poles high up: what a click has and these partials do not.
    let a = (-std::f64::consts::TAU * hz / 48_000.0).exp();
    let (mut s, mut worst) = ([0.0f64; 4], 0.0f64);
    for (i, x) in x.iter().enumerate() {
        let mut y = f64::from(*x);
        for s in &mut s {
            *s += (1.0 - a) * (y - *s);
            y -= *s;
        }
        if i > 200 {
            worst = worst.max(y.abs());
        }
    }
    worst as f32
}

#[test]
fn a_jump_of_any_parameter_does_not_click() {
    // Eight partials up to 880 Hz: what is far above them is a click.
    let peak = |x: &[f32]| x.iter().fold(0.0f32, |a, x| a.max(x.abs()));
    for (param, lo, hi) in MOVED {
        let still = |v: f64| {
            let mut q = json!({"count": 8, "phase_mode": "random", "decay_s": 60});
            q[param] = json!(v);
            render(&note("additive", q, "A2")).left
        };
        let (a, b) = (still(lo), still(hi));
        let steady = peak(&a[..90_000]).max(peak(&b[..90_000]));
        let mut p = note(
            "additive",
            json!({"count": 8, "phase_mode": "random", "decay_s": 60}),
            "A2",
        );
        lane(
            &mut p,
            &format!("x.{param}"),
            0.0,
            json!([{"beat": 0, "value": lo, "curve": "hold"}, {"beat": 1, "value": hi, "curve": "hold"}, {"beat": 2, "value": lo}]),
        );
        let x = render(&p).left;
        let high = above(&x[20_000..60_000], 6_000.0);
        println!(
            "{param}: peak {:.2}, above 6 kHz {:.4} of the steady peak",
            peak(&x) / steady,
            high / steady
        );
        assert!(peak(&x) < 1.1 * steady && high < 0.002 * steady, "{param}");
    }
}

#[test]
fn fast_steps_do_not_raise_the_peak() {
    for (param, lo, hi) in [
        ("tilt_db", -6.0, 0.0),
        ("stretch", 1.0, 1.02),
        ("stretch", 0.98, 1.0),
    ] {
        let peak = |x: &[f32]| x.iter().fold(0.0f32, |a, x| a.max(x.abs()));
        let steady = |v: f64| {
            let mut q = json!({"phase_mode": "random"});
            q[param] = json!(v);
            peak(&render(&note("additive", q, "A3")).left)
        };
        let steady = steady(lo).max(steady(hi));
        // A step every 5 ms, up and down again.
        let points: Vec<Value> = (0..400)
            .map(|k| {
                let up = 1.0 - (f64::from(k % 40) / 20.0 - 1.0).abs();
                json!({"beat": f64::from(k) * 0.01, "value": lo + (hi - lo) * up, "curve": "hold"})
            })
            .collect();
        let mut p = note("additive", json!({"phase_mode": "random"}), "A3");
        lane(&mut p, &format!("x.{param}"), 0.0, json!(points));
        let x = peak(&render(&p).left) / steady;
        println!("{param} {lo} to {hi}: {x:.3} of the steady peak");
        assert!(x < 1.1, "{param}: {x}");
    }
}

#[test]
fn levels_wander_apart_from_each_other_by_the_seed() {
    let p = |seed: u32| {
        let mut p = note(
            "additive",
            json!({"tilt_db": 6, "count": 6, "motion_db": 6, "motion_hz": 2}),
            "A4",
        );
        p["performance"]["seed"] = json!(seed);
        p
    };
    let x = render(&p(1)).left;
    assert!(x == render(&p(1)).left && x != render(&p(2)).left);
    let one = unit(48_000);
    let line = |n: u32| -> Vec<f64> {
        let at = |k: usize| at_hz(&x[k * 4_800..][..4_800], 48_000, 440.0 * f64::from(n));
        (0..39).map(|k| at(k) - one).collect()
    };
    let lines: Vec<Vec<f64>> = (1..=6).map(line).collect();
    let spread = |x: &[f64]| {
        let m = x.iter().sum::<f64>() / x.len() as f64;
        x.iter().map(|x| x - m).collect::<Vec<f64>>()
    };
    let dot = |a: &[f64], b: &[f64]| a.iter().zip(b).map(|(a, b)| a * b).sum::<f64>();
    for (k, a) in lines.iter().enumerate() {
        assert!(a.iter().all(|x| x.abs() < 6.1), "{a:?}");
        let a = spread(a);
        assert!((dot(&a, &a) / 39.0).sqrt() > 1.0, "{a:?}");
        for b in &lines[..k] {
            let b = spread(b);
            let like = dot(&a, &b) / (dot(&a, &a) * dot(&b, &b)).sqrt();
            assert!(like.abs() < 0.8, "{like}");
        }
    }
}

#[test]
fn after_motion_the_levels_are_those_that_were_set() {
    let set = json!({"count": 12, "tilt_db": -3, "odd_even": 0.4, "motion_hz": 5});
    let still = note("additive", set, "A4");
    let mut p = still.clone();
    lane(
        &mut p,
        "x.motion_db",
        0.0,
        json!([{"beat": 0, "value": 12, "curve": "hold"}, {"beat": 2, "value": 0}]),
    );
    for rate in RATES {
        let (a, b) = (at_rate(&p, rate), at_rate(&still, rate));
        let (before, after) = (rate as usize * 9 / 10, rate as usize * 11 / 10);
        assert!(a[..before] != b[..before]);
        assert!(a[after..] == b[after..], "{rate}");
    }
}

#[test]
fn detune_is_alike_in_every_note_and_leaves_the_first() {
    let mut p = note("additive", json!({"count": 6, "detune_cents": 40}), "A4");
    let whole = render(&p).left;
    let off: Vec<f64> = (1..=6)
        .map(|n| {
            cents(
                pitch(&whole[..48_000], 48_000, 440.0 * f64::from(n)),
                440.0 * f64::from(n),
            )
        })
        .collect();
    println!("{off:.1?}");
    assert!(off[0].abs() < 0.1 && off.iter().all(|c| c.abs() < 40.1));
    assert!(off[1..].iter().all(|c| c.abs() > 0.1));
    p["performance"]["notes"][0]["beat"] = json!(2);
    p["performance"]["notes"][0]["length_beats"] = json!(5);
    let late = &render(&p).left[48_000..];
    let worst = (0..90_000).fold(0.0f32, |a, i| a.max((late[i] - whole[i]).abs()));
    assert!(worst < 1e-6, "{worst}");
}

#[test]
fn a_part_is_the_whole_with_everything_moving() {
    let mut p = note(
        "additive",
        json!({"count": 64, "phase_mode": "free", "motion_db": 12, "motion_hz": 5, "decay_s": 20, "detune_cents": 30}),
        "C5",
    );
    p["instrument"]["voice_nodes"][1]["params"]["level_db"] = json!(-30);
    lane(
        &mut p,
        "x.stretch",
        5.0,
        json!([{"beat": 0, "value": 0.9}, {"beat": 8, "value": 1.3}]),
    );
    for rate in RATES {
        let mut o = Options {
            rate,
            ..Options::default()
        };
        let whole = render_with(&p, &o).left;
        assert!(whole.iter().all(|x| x.is_finite()));
        o.window = Some((3.0, 2.0));
        let part = render_with(&p, &o).left;
        let from = rate as usize * 3 / 2;
        assert_eq!(part, whole[from..from + part.len()]);
    }
}

#[test]
fn the_estimate_grows_with_the_partials() {
    let cost = |params: Value| {
        let p = autosynth::variant::Patch::from_json(&note("additive", params, "A4")).unwrap();
        let r = autosynth::Registry::standard();
        let c = p.plan(&r).unwrap().cost(&Options::default()).unwrap();
        c.estimated_seconds
    };
    let few = cost(json!({"count": 8}));
    let many = cost(json!({"count": 64}));
    let list: Vec<Value> = (1..=64).map(|n| json!({"ratio": n})).collect();
    assert_eq!(many, cost(json!({"partials": list})));
    assert!(many - few > 56.0 * 1.2e-9 * 3.9 * 96_000.0, "{few} {many}");
    assert!(cost(json!({"count": 64, "motion_db": 3})) > many);
}

/// Partials with two decays: some short, some of nearly one, some of nearly
/// the other.
fn strings(count: u32) -> Vec<(f64, f64, f64, f64, f64)> {
    let of = |n: u32| {
        let k = f64::from(n);
        let uneven = 1.0 + 0.5 * (k * 2.4).sin();
        (
            k * (1.0 + 1e-4 * k * k).sqrt(),
            -5.0 * k.log2() - 12.0,
            1.5 * uneven / (1.0 + 0.1 * k),
            5.0 * uneven / (1.0 + 0.05 * k),
            -20.0 + 8.0 * (k * 1.7).sin(),
        )
    };
    (1..=count).map(of).collect()
}

fn listed(list: &[(f64, f64, f64, f64, f64)]) -> Value {
    let one = |&(ratio, level, fast, slow, under): &(f64, f64, f64, f64, f64)| json!({"ratio": ratio, "level_db": level, "decay_s": fast, "slow_s": slow, "slow_db": under});
    list.iter().map(one).collect()
}

/// What is left of a level after a time with two decays.
fn left(t: f64, (_, level, fast, slow, under): (f64, f64, f64, f64, f64)) -> f64 {
    let at = |db: f64| 10f64.powf(db / 20.0);
    let share = at(under);
    at(level) * ((1.0 - share) * at(-60.0 * t / fast) + share * at(-60.0 * t / slow))
}

#[test]
fn a_partial_rings_on_with_its_slow_part() {
    let list = [
        (1.0, 0.0, 2.0, 9.0, -21.0),
        (3.0, -6.0, 0.5, 4.0, -12.0),
        (7.0, -10.0, 0.3, 2.0, 0.0),
        (11.0, -10.0, 1.0, 60.0, -30.0),
    ];
    for rate in RATES {
        let x = at_rate(
            &note("additive", json!({"partials": listed(&list)}), "A4"),
            rate,
        );
        let (one, mut worst) = (unit(rate), 0.0f64);
        for p in list {
            for t in [0.1, 0.4, 0.9, 1.7, 3.0] {
                // Over so short a window the level is that of its middle.
                let (from, n) = (((t - 0.025) * f64::from(rate)) as usize, rate as usize / 20);
                let want = 20.0 * left(t, p).log10();
                if want < -70.0 {
                    continue;
                }
                let got = at_hz(&x[from..from + n], rate, 440.0 * p.0) - one;
                worst = worst.max((got - want).abs());
                assert!(
                    (got - want).abs() < 0.15,
                    "{rate}, {p:?}, {t} s: {got} dB for {want}"
                );
            }
        }
        println!("{rate}: {worst:.3} dB off at most");
    }
}

#[test]
fn a_bank_that_drops_partials_is_still_their_sum() {
    for count in [40, 128] {
        let list = strings(count);
        let p = note("additive", json!({"partials": listed(&list)}), "A1");
        let x = render(&p).left;
        let mut worst = 0.0f64;
        for i in (200..x.len() - 1000).step_by(7) {
            let t = i as f64 / 48_000.0;
            let one = |p: &(f64, f64, f64, f64, f64)| {
                (std::f64::consts::TAU * (55.0 * p.0 * t).fract()).sin() * left(t, *p)
            };
            // The amp is at -20 dB.
            let want = 0.1 * list.iter().map(one).sum::<f64>();
            worst = worst.max((f64::from(x[i]) - want).abs());
        }
        println!("{count}: {:.1} dBFS off at most", 20.0 * worst.log10());
        assert!(worst < 2e-5, "{count}: {worst}");
    }
}

#[test]
fn all_128_partials_are_exact() {
    let place = |n: u32| (440.0 * f64::from(n), -20.0 * f64::from(n).log10());
    let mut want: Vec<(f64, f64)> = (1..=40).map(place).collect();
    want.extend((41..=128).map(place));
    holds(json!({"count": 128}), &want);
}

#[test]
fn a_stiff_string_has_its_partials_apart() {
    let hz = |key: f64, b: f64, n: u32| {
        let n = f64::from(n);
        key * n * ((1.0 + b * n * n) / (1.0 + b)).sqrt()
    };
    for b in [1.2e-4, 3.1e-4, 8e-3] {
        let place = |n| (hz(440.0, b, n), -20.0 * f64::from(n).log10());
        holds(
            json!({"inharmonicity": b}),
            &(1..=32).map(place).collect::<Vec<_>>(),
        );
    }
    // By the key: 1.5 octaves of it for each octave.
    for (key, f0, b) in [
        ("C3", 130.812_782_650_299_3, 3e-4 / 1.5f64.exp2()),
        ("C6", 1_046.502_261_202_394_6, 3e-4 * 3f64.exp2()),
    ] {
        let mut p = note("additive", json!({"count": 12, "inharmonicity": 3e-4}), key);
        p["instrument"]["modulation"] =
            json!([{"from": "note.key", "to": "x.inharmonicity", "amount": 1.5}]);
        let x = render(&p).left;
        for n in 1..=12 {
            let c = off_pitch(&x[24_000..120_000], 48_000, hz(f0, b, n));
            assert!(c.abs() < 0.01, "{key}, {n}: {c} cents");
        }
    }
    let none = render(&note("additive", json!({}), "A4")).left;
    let lowest = note("additive", json!({"inharmonicity": 1e-7}), "A4");
    assert!(render(&lowest).left == none);
}

#[test]
fn dropped_partials_leave_without_a_click_and_come_back() {
    let list = strings(16);
    let mut p = note("additive", json!({"partials": listed(&list)}), "A2");
    p["performance"]["beats"] = json!(24);
    let x = render(&p).left;
    // 16 partials up to 1.8 kHz: what is far above them is a click.
    let peak = |x: &[f32]| x.iter().fold(0.0f32, |a, x| a.max(x.abs()));
    let high = above(&x[4_800..], 6_000.0);
    println!("above 6 kHz: {high:.1e} of {:.2}", peak(&x));
    assert!(high < 1e-3 * peak(&x), "{high}");
    // It ends by itself, under -100 dB before the amp.
    let end = x.iter().rposition(|x| *x != 0.0).unwrap();
    println!("the end is at {:.2} s", end as f64 / 48_000.0);
    assert!(end < 11 * 48_000 && peak(&x[end - 480..end]) < 4e-6);

    p["instrument"]["voice"] = json!({"mode": "mono"});
    p["performance"]["notes"] = json!([
        {"bar": 0, "beat": 0, "length_beats": 2, "note": "A2"},
        {"bar": 1, "beat": 2, "length_beats": 2, "note": "A2"}
    ]);
    let y = render(&p).left;
    let again = 3 * 48_000;
    for n in [1, 5, 9, 16] {
        let hz = 110.0 * list[n - 1].0;
        let at = |from: usize| at_hz(&y[from + 480..from + 5_280], 48_000, hz);
        let d = at(again) - at(0);
        assert!(d.abs() < 1.0, "{n}: {d} dB");
    }
}

#[test]
fn a_part_of_a_bank_that_drops_is_the_whole() {
    let mut p = note(
        "additive",
        json!({"partials": listed(&strings(100)), "phase_mode": "random", "inharmonicity": 1e-4, "motion_db": 6}),
        "A2",
    );
    lane(
        &mut p,
        "x.tune_st",
        5.0,
        json!([{"beat": 0, "value": 0}, {"beat": 3, "value": 12}, {"beat": 8, "value": 12}]),
    );
    let mut o = Options::default();
    let whole = render_with(&p, &o).left;
    o.window = Some((3.0, 2.0));
    let part = render_with(&p, &o).left;
    assert_eq!(part, whole[72_000..72_000 + part.len()]);
}

#[test]
fn the_estimate_leaves_out_what_is_not_heard() {
    let cost = |params: Value, key: &str| {
        let p = autosynth::variant::Patch::from_json(&note("additive", params, key)).unwrap();
        let r = autosynth::Registry::standard();
        let c = p.plan(&r).unwrap().cost(&Options::default()).unwrap();
        c.estimated_seconds
    };
    let none = cost(json!({"count": 1}), "A1");
    let held = cost(json!({"count": 128}), "A1") - none;
    // 4 s at twice 48 kHz.
    assert!(held > 127.0 * 0.6e-9 * 4.0 * 96_000.0, "{held}");
    // Over the band there is nothing to render, and nothing after the end.
    let high = cost(json!({"count": 128}), "A6") - none;
    assert!(high < 0.2 * held, "{high} of {held}");
    let short = cost(json!({"count": 128, "decay_s": 2, "damping": 1}), "A1") - none;
    assert!(short < 0.2 * held, "{short} of {held}");
}

/// What a partial of a struck string might be at a key and a velocity: smooth
/// in both, or bent to stand for what a measurement finds.
fn string(key: f64, velocity: f64, k: usize) -> (f64, f64, f64, f64, f64) {
    let (n, x) = (k as f64 + 1.0, (key - 60.0) / 12.0);
    let b = 3e-4 * (1.5 * x).exp2();
    let dark = 6.0 + 1.5 * x + 4.0 * (1.0 - velocity);
    (
        n * ((1.0 + b * n * n) / (1.0 + b)).sqrt(),
        (-dark * n.log2() - 24.0 * (1.0 - velocity) - 3.0 * (1.1 * n + 0.8 * x).sin() - 3.0)
            .max(-96.0),
        4.0 * (-0.8 * x).exp2() / (1.0 + 0.1 * n),
        14.0 * (-0.8 * x).exp2() / (1.0 + 0.08 * n),
        -20.0 + 4.0 * (0.7 * n + x).sin(),
    )
}

fn table(name: &str, key: f64, velocity: f64, partials: usize) -> Value {
    // None that nobody hears.
    let f0 = 440.0 * ((key - 69.0) / 12.0).exp2();
    let all = (0..partials).map(|k| string(key, velocity, k));
    let all: Vec<_> = all.take_while(|p| f0 * p.0 < 26_000.0).collect();
    let digits = |x: f64, d: i32| (x * 10f64.powi(d)).round() / 10f64.powi(d);
    let of = |f: fn(&(f64, f64, f64, f64, f64)) -> f64, d| -> Value {
        all.iter().map(|p| json!(digits(f(p), d))).collect()
    };
    json!({
        "key": name, "velocity": velocity,
        "ratio": of(|p| p.0, 4), "level_db": of(|p| p.1, 1),
        "decay_s": of(|p| p.2, 2), "slow_s": of(|p| p.3, 2), "slow_db": of(|p| p.4, 1),
    })
}

const NAMES: [&str; 12] = [
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];

fn name(key: i32) -> String {
    format!("{}{}", NAMES[key as usize % 12], key / 12 - 1)
}

/// 30 keys, three apart, at three velocities.
fn instrument() -> Value {
    let keys = (21..=108).step_by(3);
    keys.flat_map(|k| [0.3, 0.6, 1.0].map(|v| table(&name(k), f64::from(k), v, 60)))
        .collect()
}

fn played(tables: &Value, key: &str, velocity: f64) -> Value {
    let mut p = note("additive", json!({"tables": tables}), key);
    p["performance"]["notes"][0]["velocity"] = json!(velocity);
    // The tables hold the loudness, so the amp leaves it.
    p["instrument"]["voice_nodes"][1]["params"] = json!({"level_db": -20, "velocity": 0});
    p
}

#[test]
fn a_note_lies_between_the_tables_around_it() {
    let a = [("C4", 0.5, -10.0, 1.0, 2.0), ("C4", 1.0, -4.0, 1.0, 4.0)];
    let b = [("C5", 0.5, -30.0, 4.0, 0.5), ("C5", 1.0, -12.0, 4.0, 1.0)];
    let one = |(key, velocity, level, second, decay): (&str, f64, f64, f64, f64)| {
        // The third partial is in the tables of C4 alone.
        let n = if key == "C4" { 3 } else { 2 };
        let cut = |x: [f64; 3]| json!(x[..n]);
        json!({
            "key": key, "velocity": velocity,
            "level_db": cut([level, level - 6.0, -8.0]), "ratio": cut([1.0, 2.0 * second, 7.0]),
            "decay_s": cut([decay; 3]), "slow_s": cut([8.0; 3]), "slow_db": cut([-30.0; 3]),
        })
    };
    let tables: Value = [b[1], a[0], b[0], a[1]].map(one).into_iter().collect();
    // Key, velocity, then the level, half the second ratio, the decay and the
    // third level that are due.
    for (key, v, level, second, decay, third) in [
        ("C4", 1.0, -4.0, 1.0, 4.0, Some(-8.0)),
        ("C4", 0.75, -7.0, 1.0, 8f64.sqrt(), Some(-8.0)),
        ("C4", 0.1, -10.0, 1.0, 2.0, Some(-8.0)),
        ("C3", 1.0, -4.0, 1.0, 4.0, Some(-8.0)),
        ("C5", 1.0, -12.0, 4.0, 1.0, None),
        ("C6", 0.5, -30.0, 4.0, 0.5, None),
        ("F#4", 1.0, -8.0, 2.0, 2.0, Some(-52.0)),
        ("F#4", 0.75, -14.0, 2.0, 2f64.sqrt(), Some(-52.0)),
        ("D#4", 0.5, -15.0, 2f64.sqrt(), 2f64.sqrt(), Some(-30.0)),
    ] {
        // It rings as it does there.
        let own = 2.0 * (2.0 * f64::max(v, 0.5) - 1.0).exp2();
        let partial = |ratio: f64, level: f64, decay: f64| json!({"ratio": ratio, "level_db": level, "decay_s": decay, "slow_s": 8, "slow_db": -30});
        let mut list = vec![
            partial(1.0, level, decay),
            partial(2.0 * second, level - 6.0, decay),
        ];
        list.extend(third.map(|db| partial(7.0, db, own)));
        let got = render(&played(&tables, key, v)).left;
        let mut want = played(&json!([]), key, v);
        want["instrument"]["voice_nodes"][0]["params"] = json!({"partials": list});
        let want = render(&want).left;
        // A frequency that is off by its last digit drifts a little.
        let far = got.iter().zip(&want).map(|(a, b)| (a - b).abs());
        let far = far.fold(0.0, f32::max);
        assert!(far < 1e-6, "{key} at {v}: {far} apart");
    }
}

#[test]
fn tables_give_the_numbers_asked_for() {
    let tables = instrument();
    // On a table, and as far from the next ones as a key can be.
    for (key, midi) in [("A2", 45.0), ("C4", 60.0), ("C#4", 61.0), ("G5", 79.0)] {
        let x = render(&played(&tables, key, 0.6)).left;
        let f0 = 440.0 * ((midi - 69.0) / 12.0f64).exp2();
        let one = unit(48_000);
        let mut worst = (0.0f64, 0.0f64);
        for k in 0..12 {
            let low = ((midi - 21.0) / 3.0).floor() * 3.0 + 21.0;
            let (a, b, far) = (
                string(low, 0.6, k),
                string(low + 3.0, 0.6, k),
                (midi - low) / 3.0,
            );
            let line = |a: f64, b: f64| a + (b - a) * far;
            let curve = |a: f64, b: f64| a * (b / a).powf(far);
            let p = (
                curve(a.0, b.0),
                line(a.1, b.1),
                curve(a.2, b.2),
                curve(a.3, b.3),
                line(a.4, b.4),
            );
            // What is between the tables is close to what they were taken from.
            let law = string(midi, 0.6, k);
            assert!((1200.0 * (p.0 / law.0).log2()).abs() < 1.5 && (p.1 - law.1).abs() < 0.1);
            let hz = f0 * p.0;
            let c = off_pitch(&x[2_400..50_400], 48_000, hz);
            for t in [0.1, 0.5, 1.5, 3.0] {
                let from = (t * 48_000.0) as usize - 2_400;
                let got = at_hz(&x[from..from + 4_800], 48_000, hz) - one;
                let due = 20.0 * left(t, p).log10();
                if due > -75.0 {
                    worst.0 = worst.0.max((got - due).abs());
                }
            }
            worst.1 = worst.1.max(c.abs());
        }
        println!("{key}: {:.2} dB, {:.2} cents off at most", worst.0, worst.1);
        assert!(worst.0 < 0.5 && worst.1 < 0.5, "{key}: {worst:?}");
    }
}

#[test]
fn keys_and_velocities_follow_each_other_without_a_step() {
    let tables = instrument();
    // Level in dB and centroid in semitones of the first second.
    let heard = |key: i32, v: f64| {
        let mut p = played(&tables, &name(key), v);
        p["performance"]["beats"] = json!(2);
        p["performance"]["notes"][0]["length_beats"] = json!(2);
        let x = render(&p).left;
        let f0 = 440.0 * (f64::from(key - 69) / 12.0).exp2();
        let (mut power, mut sum) = (0.0, 0.0);
        for k in 0..60 {
            let hz = f0 * string(f64::from(key), v, k).0;
            if hz < 20_000.0 {
                let a = 10f64.powf(at_hz(&x[..48_000], 48_000, hz) / 10.0);
                (power, sum) = (power + a, sum + a * hz);
            }
        }
        (10.0 * power.log10(), 12.0 * (sum / power).log2())
    };
    for v in [0.45, 1.0] {
        let all: Vec<_> = (21..=108).map(|k| heard(k, v)).collect();
        let step = |f: fn(&(f64, f64)) -> f64| {
            let steps = all.windows(2).map(|w| (f(&w[1]) - f(&w[0])).abs());
            steps.fold(0.0, f64::max)
        };
        let (level, centre) = (step(|x| x.0), step(|x| x.1));
        println!("{v}: {level:.2} dB and {centre:.2} semitones from key to key at most");
        assert!(level < 2.5 && centre < 3.0, "{v}: {level} dB, {centre}");
    }
    let all: Vec<_> = (1..=20).map(|v| heard(61, f64::from(v) / 20.0)).collect();
    for w in all.windows(2) {
        let (level, centre) = (w[1].0 - w[0].0, w[1].1 - w[0].1);
        assert!(level > -0.01 && level < 2.5 && centre.abs() < 3.0, "{w:?}");
    }
}

#[test]
fn a_held_note_between_tables_does_not_beat() {
    // Ratios that differ from table to table, and no decay.
    let of = |key: &str, off: f64| {
        let ratio: Vec<f64> = (1..=20)
            .map(|n| f64::from(n) * (1.0 + off * f64::from(n - 1)))
            .collect();
        json!([1.0, 0.4].map(
            |v| json!({"key": key, "velocity": v, "level_db": vec![-20.0; 20], "ratio": ratio})
        ))
    };
    let mut tables = of("C4", 0.0);
    let more = of("E4", 2e-4);
    tables
        .as_array_mut()
        .unwrap()
        .extend(more.as_array().unwrap().iter().cloned());
    let x = render(&played(&tables, "D4", 0.7)).left;
    let f0 = 293.664_767_917_407_6;
    for n in 1..=20 {
        let n = f64::from(n);
        let ratio = n * (1.0 + 2e-4 * (n - 1.0)).sqrt();
        let level = |i: usize| at_hz(&x[i..i + 4_800], 48_000, f0 * ratio);
        let all: Vec<f64> = (4_800..180_000).step_by(4_800).map(level).collect();
        let (lo, hi) = all
            .iter()
            .fold((0.0f64, -200.0f64), |(a, b), x| (a.min(*x), b.max(*x)));
        assert!(hi - lo < 0.01, "{n}: {lo} to {hi} dB");
    }
}

#[test]
fn a_voice_goes_from_one_table_to_another_without_a_click() {
    let low: Vec<f64> = (0..30).map(|k| -30.0 - f64::from(k % 3) * 6.0).collect();
    // Fewer partials, some louder and some softer.
    let high: Vec<f64> = (0..9).map(|k| -20.0 - f64::from(k % 4) * 12.0).collect();
    let tables = json!([{"key": "A2", "level_db": low}, {"key": "A#2", "level_db": high}]);
    let mut p = played(&tables, "A2", 1.0);
    p["instrument"]["voice"] = json!({"mode": "mono"});
    p["performance"]["notes"] = json!([
        {"bar": 0, "beat": 0, "length_beats": 2.5, "note": "A2"},
        {"bar": 0, "beat": 2, "length_beats": 2.5, "note": "A#2"},
        {"bar": 1, "beat": 0, "length_beats": 2.5, "note": "A2"}
    ]);
    let x = render(&p).left;
    let steady = above(&x[24_000..40_000], 8_000.0);
    let change = above(&x[44_000..110_000], 8_000.0);
    println!("above 8 kHz: {change:.1e} at the changes, {steady:.1e} between");
    let peak = x.iter().fold(0.0f32, |a, x| a.max(x.abs()));
    assert!(change < steady + 2e-3 * peak, "{change}, {steady}, {peak}");
    let one = unit(48_000);
    let level = |from: usize, hz: f64| at_hz(&x[from..from + 24_000], 48_000, hz) - one;
    for (k, was) in low.iter().enumerate() {
        let n = k as f64 + 1.0;
        assert!((level(20_000, 110.0 * n) - was).abs() < 0.01);
        assert!((level(110_000, 110.0 * n) - was).abs() < 0.01, "{n}");
        let got = level(60_000, 116.540_940_379_522_5 * n);
        match high.get(k) {
            Some(db) => assert!((got - db).abs() < 0.01, "{n}: {got} for {db}"),
            None => assert!(got < -100.0, "{n}: {got}"),
        }
    }
}

#[test]
fn an_instrument_of_tables_is_small_and_counted() {
    let tables = instrument();
    let p = played(&tables, "C4", 0.8);
    let text = p.to_string().len();
    println!("90 tables of 60 partials: {text} bytes");
    // A message over MCP holds 512 KiB.
    assert!(text < 200_000);
    let r = autosynth::Registry::standard();
    let cost = |p: &Value| {
        let p = autosynth::variant::Patch::from_json(p).unwrap();
        p.plan(&r).unwrap().cost(&Options::default()).unwrap()
    };
    let few = json!([tables[0], tables[1]]);
    let more = cost(&p).memory_bytes as i64 - cost(&played(&few, "C4", 0.8)).memory_bytes as i64;
    let numbers = |t: &Value| -> i64 {
        let all = t.as_array().unwrap().iter();
        all.map(|t| t["ratio"].as_array().unwrap().len() as i64 * 5 * 8)
            .sum()
    };
    let numbers = numbers(&tables) - numbers(&few);
    assert!((numbers..numbers + 88 * 200).contains(&more), "{more}");
    // It is the note that is played that counts.
    let low = cost(&played(&tables, "A1", 0.8)).estimated_seconds;
    let high = cost(&played(&tables, "C8", 0.8)).estimated_seconds;
    assert!(low > 1.3 * high, "{low}, {high}");
}

#[test]
fn a_voice_of_tables_ends_with_its_last_partial() {
    let of = |key: &str, level: f64, decay: f64| json!({"key": key, "level_db": [level], "decay_s": [decay]});
    let tables = json!([
        of("C3", -60.0, 6.0),
        of("C4", 0.0, 1.0),
        of("C5", 0.0, 30.0)
    ]);
    let end = |key: &str| {
        let mut p = played(&tables, key, 1.0);
        p["performance"]["beats"] = json!(24);
        let x = render(&p).left;
        x.iter().rposition(|x| *x != 0.0).unwrap() as f64 / 48_000.0
    };
    // 100 dB down, or what is left of them.
    let (low, between, high) = (end("C3"), end("F#3"), end("C4"));
    println!("ends at {low:.3}, {between:.3} and {high:.3} s");
    assert!((low - 4.0).abs() < 0.02 && (high - 1.667).abs() < 0.02);
    assert!((between - 70.0 / 60.0 * 6f64.sqrt()).abs() < 0.02);
}

#[test]
fn a_part_of_a_note_from_tables_is_the_whole() {
    let mut p = played(&instrument(), "D3", 0.5);
    p["instrument"]["voice"] = json!({"mode": "mono", "glide_ms": 300, "glide": "always"});
    p["performance"]["notes"] = json!([
        {"bar": 0, "beat": 0, "length_beats": 2.5, "note": "D3", "velocity": 0.5},
        {"bar": 0, "beat": 2, "length_beats": 4, "note": "B3", "velocity": 0.9}
    ]);
    let mut o = Options::default();
    let whole = render_with(&p, &o).left;
    o.window = Some((3.0, 2.0));
    let part = render_with(&p, &o).left;
    assert_eq!(part, whole[72_000..72_000 + part.len()]);
}

#[test]
fn a_voice_lasts_whatever_part_of_it_is_slow() {
    // What rings longest is the part that `decay_s` is for, and the softer
    // table leaves nothing to it.
    let of = |v: f64, under: f64| {
        json!({"key": "C4", "velocity": v, "level_db": [0],
            "decay_s": [30], "slow_s": [1], "slow_db": [under]})
    };
    let tables = json!([of(0.5, 0.0), of(1.0, -40.0)]);
    let x = render(&played(&tables, "C4", 1.0)).left;
    let one = unit(48_000);
    for t in [0.5, 1.9, 3.5] {
        let got = at_hz(&x[(t * 48_000.0) as usize - 2_400..][..4_800], 48_000, C4) - one;
        let due = 20.0 * left(t, (1.0, 0.0, 30.0, 1.0, -40.0)).log10();
        assert!((got - due).abs() < 0.05, "{t} s: {got} dB for {due}");
    }
}

/// Two tables whose long partials are others.
fn turned() -> (Value, [Vec<f64>; 2]) {
    let long = |on: &dyn Fn(usize) -> bool| -> Vec<f64> {
        (0..64).map(|k| if on(k) { 20.0 } else { 0.3 }).collect()
    };
    let decays = [
        long(&|k| k % 8 == 0),
        long(&|k| k == 0 || (k > 8 && k % 9 == 1)),
    ];
    let of =
        |key: &str, decay: &[f64]| json!({"key": key, "level_db": vec![-30; 64], "decay_s": decay});
    let tables = json!([of("C2", &decays[0]), of("C#2", &decays[1])]);
    (tables, decays)
}

#[test]
fn a_retriggered_voice_keeps_its_partials_apart() {
    let (tables, decays) = turned();
    let mut p = played(&tables, "C2", 1.0);
    p["instrument"]["voice"] = json!({"mode": "mono"});
    p["performance"]["notes"] = json!([
        {"bar": 0, "beat": 0, "length_beats": 2.5, "note": "C2"},
        {"bar": 0, "beat": 2, "length_beats": 5, "note": "C#2"}
    ]);
    let x = render(&p).left;
    let one = unit(48_000);
    let f0 = C4 / 4.0 * (1.0f64 / 12.0).exp2();
    for (k, decay) in decays[1].iter().enumerate() {
        let hz = f0 * (k + 1) as f64;
        // The decay starts once the partials are back, 5 ms on.
        let t = 0.2;
        let from = ((1.0 + t + 0.005) * 48_000.0) as usize - 4_800;
        let got = at_hz(&x[from..from + 9_600], 48_000, hz) - one;
        let due = -30.0 - 60.0 * t / decay;
        // The two kinds are 39 dB apart; the window rounds a fast decay up.
        assert!((got - due).abs() < 3.0, "{k}: {got} dB for {due}");
    }
    // What goes on in another place goes on where it was.
    let steady = above(&x[24_000..47_000], 9_000.0);
    let change = above(&x[24_000..52_000], 9_000.0);
    println!("above 9 kHz: {change:.1e} with the change, {steady:.1e} before");
    let peak = x[24_000..].iter().fold(0.0f32, |a, x| a.max(x.abs()));
    assert!(change < steady + 5e-3 * peak, "{change}, {steady}, {peak}");
}

#[test]
fn the_estimate_counts_a_bend() {
    let mut p = note("additive", json!({"count": 128}), "C2");
    let seconds = |p: &Value| {
        let p = autosynth::variant::Patch::from_json(p).unwrap();
        let r = autosynth::Registry::standard();
        let c = p.plan(&r).unwrap().cost(&Options::default()).unwrap();
        c.estimated_seconds
    };
    let still = seconds(&p);
    p["performance"]["notes"][0]["bend"] =
        json!([{"beat": 0, "value": 0}, {"beat": 7, "value": 2}]);
    assert!(seconds(&p) > 1.8 * still);
}

#[test]
fn the_estimate_counts_a_route_from_the_note_where_the_note_moves() {
    let seconds = |from: Option<&str>, voice: Value, bend: Value| {
        let mut p = note("additive", json!({"count": 128}), "C2");
        p["instrument"]["voice"] = voice;
        let nodes = p["instrument"]["voice_nodes"].as_array_mut().unwrap();
        nodes.push(json!({"id": "l", "type": "lfo", "params": {"rate_hz": 1}}));
        if let Some(from) = from {
            p["instrument"]["modulation"] =
                json!([{"from": from, "to": "x.fine_cents", "amount": 5}]);
        }
        p["performance"]["notes"][0]["bend"] = bend;
        let p = autosynth::variant::Patch::from_json(&p).unwrap();
        let r = autosynth::Registry::standard();
        let c = p.plan(&r).unwrap().cost(&Options::default()).unwrap();
        c.estimated_seconds
    };
    let poly = || json!({"mode": "poly"});
    let none = seconds(None, poly(), json!([]));
    let lfo = seconds(Some("l"), poly(), json!([]));
    assert!(lfo > 1.5 * none, "{lfo} {none}");
    for from in ["note.key", "note.velocity", "note.random", "note.gate"] {
        let still = seconds(Some(from), poly(), json!([]));
        assert!(
            still >= none && still < 1.02 * none,
            "{from} {still} {none}"
        );
    }
    // In a glide and in a bend the key moves.
    let glide = json!({"mode": "mono", "glide_ms": 500});
    assert!(seconds(Some("note.key"), glide, json!([])) > 1.5 * none);
    let bend = || json!([{"beat": 0, "value": 0}, {"beat": 1, "value": 2}]);
    let held = seconds(None, poly(), bend());
    let key = seconds(Some("note.key"), poly(), bend());
    let velocity = seconds(Some("note.velocity"), poly(), bend());
    assert!(
        key >= velocity && velocity < 1.02 * held,
        "{key} {velocity} {held}"
    );
}

/// A partial with an attack: ratio, level, attack in ms, decay.
type Rising = (f64, f64, f64, f64);

fn rising(list: &[Rising]) -> Value {
    let one = |&(ratio, level, attack, decay): &Rising| json!({"ratio": ratio, "level_db": level, "attack_ms": attack, "decay_s": decay});
    list.iter().map(one).collect()
}

/// Where a partial is some seconds after its note: up in a straight line,
/// then down.
fn risen(t: f64, (_, level, attack, decay): Rising) -> f64 {
    let from = t - attack / 1000.0;
    let at = |db: f64| 10f64.powf(db / 20.0);
    at(level)
        * if from < 0.0 {
            1.0 + from * 1000.0 / attack
        } else {
            at(-60.0 * from / decay)
        }
}

#[test]
fn each_partial_rises_in_its_own_time_and_falls_from_there() {
    // The long list is one that drops what is gone.
    for count in [3, 100] {
        let one = |k: i32| {
            let k = f64::from(k);
            (k, -12.0 - 6.0 * k.log2(), 10.0 * (k % 7.0), 0.5 + 2.0 / k)
        };
        let list: Vec<Rising> = (1..=count).map(one).collect();
        let x = render(&note("additive", json!({"partials": rising(&list)}), "A1")).left;
        let mut worst = 0.0f64;
        for i in (0..48_000).step_by(3) {
            let t = i as f64 / 48_000.0;
            let one = |p: &Rising| {
                (std::f64::consts::TAU * (55.0 * p.0 * t).fract()).sin() * risen(t, *p)
            };
            // The amp is at -20 dB, and up after 5 ms.
            if t > 0.006 {
                let want = 0.1 * list.iter().map(one).sum::<f64>();
                worst = worst.max((f64::from(x[i]) - want).abs());
            }
        }
        println!("{count}: {:.1} dBFS off at most", 20.0 * worst.log10());
        // Many that are let go at about the same time add up.
        assert!(worst < 4e-5, "{count}: {worst}");
    }
}

#[test]
fn an_attack_ends_with_its_block() {
    // 33.3 ms are 49.95 blocks of 32, 5.1 ms are 7.65.
    for (attack, most) in [(33.3, 1e-3), (5.1, 0.07)] {
        let p = (1.0, 0.0, attack, 0.2);
        let mut patch = note("additive", json!({"partials": rising(&[p])}), "A4");
        patch["instrument"]["voice_nodes"][1]["params"] = json!({"level_db": -20, "velocity": 0});
        let x = render(&patch).left;
        let far = (300..9_600).map(|i| {
            let t = i as f64 / 48_000.0;
            let sine = (std::f64::consts::TAU * (440.0 * t).fract()).sin();
            (10.0 * f64::from(x[i]) - sine * risen(t, p)).abs()
        });
        let far = far.fold(0.0, f64::max);
        println!("{attack} ms: {far:.1e} off at most");
        assert!(far < most, "{attack} ms: {far}");
    }
}

#[test]
fn a_new_note_is_free_of_the_attacks_of_the_last() {
    let tables = json!([
        {"key": "A3", "level_db": [-10, -10, -10], "attack_ms": [5, 3000, 3000], "decay_s": [20, 20, 20]},
        {"key": "A4", "level_db": [-10, -60], "attack_ms": [5, 3000], "decay_s": [20, 20]}
    ]);
    let mut p = played(&tables, "A3", 1.0);
    p["instrument"]["voice"] = json!({"mode": "mono"});
    p["performance"]["notes"] = json!([
        {"bar": 0, "beat": 0, "length_beats": 7.5, "note": "A3"},
        {"bar": 1, "beat": 3, "length_beats": 1, "note": "A4"}
    ]);
    let x = render(&p).left;
    let one = unit(48_000);
    let at = |hz: f64| at_hz(&x[170_400..177_600], 48_000, hz) - one;
    // The second goes down to its level in 5 ms, and the third is gone.
    assert!((at(880.0) + 60.0).abs() < 1.5, "{}", at(880.0));
    assert!(at(1320.0) < -85.0, "{}", at(1320.0));
}

#[test]
fn a_partial_nobody_hears_has_no_attack() {
    let of = |attack: f64| {
        let mut list = vec![json!({"ratio": 1, "decay_s": 20})];
        list.extend(
            (4..100)
                .map(|k| json!({"ratio": k, "level_db": -96, "attack_ms": attack, "decay_s": 20})),
        );
        let params = json!({"partials": list, "tilt_db": -6});
        render(&note("additive", params, "A1")).left
    };
    assert_eq!(of(4_000.0), of(0.0));
}

#[test]
fn an_attack_of_no_time_is_none() {
    for count in [5, 100] {
        let list = strings(count);
        let without = listed(&list);
        let mut with = without.clone();
        for p in with.as_array_mut().unwrap() {
            p["attack_ms"] = json!(0);
        }
        let of = |list: Value| render(&note("additive", json!({"partials": list}), "A2")).left;
        assert_eq!(of(with), of(without));
    }
}

#[test]
fn an_attack_between_two_tables_lies_between_theirs() {
    let of = |key: &str, attack: [f64; 2]| json!({"key": key, "level_db": [0, -6], "attack_ms": attack, "decay_s": [2, 1]});
    let tables = json!([of("C4", [20.0, 200.0]), of("E4", [60.0, 0.0])]);
    let got = render(&played(&tables, "D4", 1.0)).left;
    let mut want = played(&json!([]), "D4", 1.0);
    let list = [(1.0, 0.0, 40.0, 2.0), (2.0, -6.0, 100.0, 1.0)];
    want["instrument"]["voice_nodes"][0]["params"] = json!({"partials": rising(&list)});
    let want = render(&want).left;
    let far = got.iter().zip(&want).map(|(a, b)| (a - b).abs());
    let far = far.fold(0.0, f32::max);
    assert!(far < 1e-5, "{far} apart");
}

#[test]
fn a_new_note_of_a_mono_voice_rises_from_where_the_last_was() {
    let mut p = note(
        "additive",
        json!({"partials": rising(&[(1.0, 0.0, 200.0, 0.5)])}),
        "A4",
    );
    p["instrument"]["voice"] = json!({"mode": "mono"});
    p["performance"]["notes"] = json!([
        {"bar": 0, "beat": 0, "length_beats": 1.5, "note": "A4"},
        {"bar": 0, "beat": 1, "length_beats": 4, "note": "A4"}
    ]);
    let x = render(&p).left;
    let one = unit(48_000);
    let at = |t: f64| {
        let from = (t * 48_000.0) as usize - 240;
        10f64.powf((at_hz(&x[from..from + 480], 48_000, 440.0) - one) / 20.0)
    };
    let last = risen(0.5, (1.0, 0.0, 200.0, 0.5));
    for (t, due) in [
        (0.1, 0.5),
        (0.495, risen(0.495, (1.0, 0.0, 200.0, 0.5))),
        (0.6, last + (1.0 - last) * 0.5),
        (0.9, risen(0.4, (1.0, 0.0, 200.0, 0.5))),
    ] {
        let got = at(t);
        assert!((got - due).abs() < 0.01, "{t} s: {got} for {due}");
    }
}

#[test]
fn a_voice_lasts_until_its_slowest_partial_has_risen_and_rung() {
    let end = |params: Value| {
        let x = render(&note("additive", params, "A4")).left;
        x.iter().rposition(|x| *x != 0.0).unwrap() as f64 / 48_000.0
    };
    // 1.5 times the decay is 90 dB, and what drops is let go at 100.
    let few = end(json!({"partials": rising(&[(1.0, 0.0, 1500.0, 0.6), (2.0, 0.0, 0.0, 0.6)])}));
    assert!((few - 2.4).abs() < 0.02, "{few}");
    // Each has its own sum of the two.
    let apart = end(json!({"partials": rising(&[(1.0, 0.0, 1500.0, 0.1), (2.0, 0.0, 0.0, 1.2)])}));
    assert!((apart - 1.8).abs() < 0.02, "{apart}");
    let table =
        json!([{"key": "A4", "level_db": [0, 0], "attack_ms": [1500, 0], "decay_s": [0.6, 0.6]}]);
    let table = end(json!({"tables": table}));
    assert!((table - 2.5).abs() < 0.02, "{table}");
}

#[test]
fn a_part_of_a_slow_attack_is_the_whole() {
    let list: Vec<Rising> = (1..=80)
        .map(|k| (f64::from(k), -20.0, 25.0 * f64::from(k), 3.0))
        .collect();
    let p = note("additive", json!({"partials": rising(&list)}), "A2");
    let mut o = Options::default();
    let whole = render_with(&p, &o).left;
    o.window = Some((1.0, 2.0));
    let part = render_with(&p, &o).left;
    assert_eq!(part, whole[24_000..24_000 + part.len()]);
}
