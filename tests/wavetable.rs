mod common;
use autosynth::measure::{measure, Sound};
use autosynth::variant::Patch;
use autosynth::{Options, Registry, Rendered};
use common::*;
use serde_json::{json, Value};
use std::f64::consts::TAU;

const WARPS: [&str; 4] = ["sync", "squeeze", "mirror", "fold"];

/// A wavetable that plays one note of 3.5 beats.
fn table(params: Value, note: &str) -> Value {
    let notes = json!([{"bar": 0, "beat": 0, "length_beats": 3.5, "note": note}]);
    let mut v = tone(json!({}), notes);
    v["instrument"]["voice_nodes"][0] = json!({"id": "osc", "type": "wavetable", "params": params});
    v["instrument"]["guard"] = json!("off");
    v
}

fn lane(target: &str, values: &[(f64, f64)], smooth_ms: f64) -> Value {
    let points = values
        .iter()
        .map(|(beat, value)| json!({"beat": beat, "value": value, "curve": "hold"}));
    json!([{"target": target, "points": points.collect::<Vec<_>>(), "smooth_ms": smooth_ms}])
}

fn loudness(o: &Rendered) -> f64 {
    let m = measure(&Sound {
        rate: o.rate,
        left: &o.left,
        right: &o.right,
    });
    m.loudness_lufs.expect("a sound")
}

/// The steepest step between two samples.
fn steepest(x: &[f32]) -> f32 {
    x.windows(2).fold(0.0, |a, w| a.max((w[1] - w[0]).abs()))
}

#[test]
fn equal_frames_of_two_nodes_are_held_once() {
    let take = |second: f64, morph: &str| {
        let mut v = table(json!({}), "A3");
        v["instrument"]["voice_nodes"] = json!([
            {"id": "a", "type": "wavetable", "params": {"frames": [{"level_db": [0, -6]}]}},
            {"id": "b", "type": "wavetable", "params": {"frames": [{"level_db": [0, second]}], "morph": morph}},
            {"id": "sum", "type": "amp", "inputs": {"in": ["a", "b"]}},
        ]);
        v["instrument"]["voice_out"] = json!("sum");
        let patch = Patch::from_json(&v).unwrap();
        let registry = Registry::standard();
        let plan = patch.plan(&registry).unwrap();
        plan.cost(&Options::default()).unwrap()
    };
    let one = take(-6.0, "blend");
    // Other frames, or the same in one phase, are waves of their own.
    for two in [take(-7.0, "blend"), take(-6.0, "even")] {
        assert!(two.memory_bytes > one.memory_bytes + 1_000_000);
        assert!(two.estimated_seconds > one.estimated_seconds);
    }
}

#[test]
fn a_warped_wave_has_nothing_between_its_harmonics() {
    for rate in [22_050, 48_000, 96_000] {
        let o = Options {
            rate,
            ..Options::default()
        };
        for warp in WARPS {
            for (note, hz) in [("A1", 55.0), ("A4", 440.0), ("C7", 2093.0045)] {
                for amount in [0.4, 0.93] {
                    let p = json!({"bank": "digital", "position": 0.6, "warp": warp, "warp_amount": amount});
                    let x = render_with(&table(p, note), &o).left;
                    let x = &x[rate as usize / 10..][..(rate as usize * 5 / 4)];
                    let clear = off_harmonic(x, rate, hz);
                    assert!(clear > 70.0, "{warp} {amount} {note} {rate}: {clear:.1} dB");
                    let cents = off_pitch(x, rate, hz);
                    assert!(cents.abs() < 0.01, "{warp} {note} {rate}: {cents} cents");
                    let mean = x.iter().map(|x| f64::from(*x)).sum::<f64>() / x.len() as f64;
                    assert!(mean.abs() < 1e-3, "{warp} {amount} {note}: DC {mean}");
                }
            }
        }
    }
}

/// What each warp makes of a sine, at a place in the cycle.
fn bent(warp: &str, amount: f64, p: f64) -> f64 {
    let sine = |p: f64| (TAU * p).sin();
    match warp {
        "sync" => {
            let ratio = (4.0 * amount).exp2();
            let t = ((p - 1.0) * ratio / 0.25 + 1.0).max(0.0);
            let over = t * t * (3.0 - 2.0 * t);
            sine(p * ratio) * (1.0 - over) + sine((p - 1.0) * ratio) * over
        }
        "squeeze" => {
            let part = 1.0 - 0.95 * amount;
            if p < part {
                sine(p / part)
            } else {
                0.0
            }
        }
        "mirror" => {
            let turn = 1.0 - 0.5 * amount;
            if p < turn {
                sine(p / turn)
            } else {
                sine((1.0 - p) / (1.0 - turn))
            }
        }
        _ => {
            let x = sine(p) * (1.0 + 7.0 * amount);
            1.0 - ((x + 1.0).rem_euclid(4.0) - 2.0).abs()
        }
    }
}

#[test]
fn each_warp_bends_a_sine_as_it_says() {
    let level = |p: Value, hz: f64| {
        let x = render(&table(p, "A2")).left;
        at_hz(&x[4800..52_800], 48_000, hz)
    };
    let plain = level(json!({}), 110.0);
    for warp in WARPS {
        for amount in [0.3, 0.8] {
            for k in [1.0, 2.0, 3.0, 8.0] {
                let (mut re, mut im) = (0.0, 0.0);
                for i in 0..65_536 {
                    let p = f64::from(i) / 65_536.0;
                    let y = bent(warp, amount, p) / 32_768.0;
                    re += y * (TAU * k * p).cos();
                    im += y * (TAU * k * p).sin();
                }
                if warp == "fold" {
                    // It keeps the power of the sine.
                    let power =
                        (0..65_536).map(|i| bent(warp, amount, f64::from(i) / 65_536.0).powi(2));
                    let gain = (0.5 / (power.sum::<f64>() / 65_536.0)).sqrt();
                    (re, im) = (re * gain, im * gain);
                }
                let want = 20.0 * f64::hypot(re, im).max(1e-9).log10();
                let is = level(json!({"warp": warp, "warp_amount": amount}), 110.0 * k) - plain;
                assert!(
                    (is - want).abs() < 0.05 || want < -60.0 && is < -60.0,
                    "{warp} {amount}, harmonic {k}: {is:.2} dB, not {want:.2}"
                );
            }
        }
    }
}

#[test]
fn a_warp_does_not_change_with_the_pitch_or_the_rate() {
    // C2 and C#2 lie on the two sides of a change of the table's size.
    for warp in WARPS {
        for (position, amount) in [(0.5, 0.2), (0.5, 0.85), (0.75, 0.2), (0.75, 0.85)] {
            let harmonics = |note: &str, hz: f64, rate: u32| {
                let p = json!({"position": position, "warp": warp, "warp_amount": amount});
                let o = Options {
                    rate,
                    ..Options::default()
                };
                let x = render_with(&table(p, note), &o).left;
                let x = &x[rate as usize / 10..][..rate as usize];
                [1.0, 2.0, 3.0, 5.0, 8.0].map(|k| at_hz(x, rate, hz * k))
            };
            let want = harmonics("A2", 110.0, 48_000);
            for (note, hz, rate) in [
                ("C2", 65.406, 48_000),
                ("C#2", 69.296, 48_000),
                ("A3", 220.0, 48_000),
                ("A2", 110.0, 96_000),
            ] {
                let is = harmonics(note, hz, rate);
                for (a, b) in is.iter().zip(want) {
                    let near = (a - b).abs() < 0.15 || a.max(b) < -40.0;
                    assert!(
                        near,
                        "{warp} {position} {amount} {note} {rate}: {is:.2?}, {want:.2?}"
                    );
                }
            }
        }
    }
}

#[test]
fn a_fold_keeps_the_loudness_at_every_amount() {
    for position in [0.0, 0.5, 0.75, 1.0] {
        let at = |amount: f64| {
            let p = json!({"position": position, "warp": "fold", "warp_amount": amount});
            loudness(&render(&table(p, "C#2")))
        };
        let plain = at(0.0);
        for amount in [0.02, 0.07, 0.143, 0.2, 0.3, 0.43, 0.5, 0.7, 0.86, 1.0] {
            let more = at(amount) - plain;
            assert!(
                more.abs() < 3.0,
                "{position}, amount {amount}: {more:.1} LU"
            );
        }
    }
}

#[test]
fn copies_above_the_note_do_not_alias() {
    // A narrow pulse, whose highest partials are as loud as the lowest, at
    // pitches over a whole step of the tables.
    for k in 0..48 {
        let hz = 261.626 * (f64::from(k) / 48.0).exp2();
        let p = json!({"position": 0.5, "warp": "squeeze", "warp_amount": 1, "fixed_hz": hz,
            "unison": 2, "detune_cents": 100, "spread": 1});
        let mut v = table(p, "A4");
        v["instrument"]["oversample"] = json!(1);
        let o = Options {
            rate: 22_050,
            ..Options::default()
        };
        let x = render_with(&v, &o);
        // The upper copy is alone on the left.
        let upper = hz * (1.0f64 / 12.0).exp2();
        // Up to half the rate, where a partial just too high comes back.
        let first = (0.5 * 22_050.0 / upper) as usize + 1;
        for k in first..first + 3 {
            let back = 22_050.0 - upper * k as f64;
            let near = (back / upper - (back / upper).round()).abs() * upper;
            if near > 10.0 {
                let is = at_hz(&x.left[2205..30_000], 22_050, back);
                assert!(
                    is < -120.0,
                    "{hz:.0} Hz: partial {k} at {back:.0} Hz: {is:.1} dBFS"
                );
            }
        }
    }
}

#[test]
fn a_warp_of_0_is_the_plain_wave() {
    let plain = json!({"bank": "vowel", "position": 0.3, "unison": 3, "spread": 0.5});
    let want = render(&table(plain.clone(), "A3"));
    for warp in WARPS {
        let mut p = plain.clone();
        p["warp"] = json!(warp);
        let mut v = table(p, "A3");
        assert_eq!(render(&v).left, want.left, "{warp}");
        v["performance"]["automation"] = lane("osc.warp_amount", &[(0.0, 0.0), (2.0, 0.5)], 0.0);
        let x = render(&v);
        assert_eq!(x.left[..47_900], want.left[..47_900], "{warp}");
        assert_eq!(x.right[..47_900], want.right[..47_900], "{warp}");
        assert_ne!(x.left[48_100..], want.left[48_100..], "{warp}");
    }
}

#[test]
fn a_jump_of_a_warp_does_not_click() {
    for warp in WARPS {
        for (param, low, high) in [("warp_amount", 0.2, 0.7), ("position", 0.0, 1.0)] {
            let p = json!({"bank": "glass", "position": 0.5, "warp": warp, "warp_amount": 0.5});
            let settled = (0..=20).map(|k| {
                let mut p = p.clone();
                p[param] = json!(low + (high - low) * f64::from(k) / 20.0);
                steepest(&render(&table(p, "A2")).left[4800..14_400])
            });
            let most = settled.fold(0.0, f32::max);
            let jumps: Vec<(f64, f64)> = (0..12)
                .map(|k| (0.25 * f64::from(k), if k % 2 == 0 { low } else { high }))
                .collect();
            // Without smoothing a jump still takes a block of 32 frames.
            for (smooth_ms, times) in [(5.0, 1.5), (0.0, 3.5)] {
                let mut v = table(p.clone(), "A2");
                v["performance"]["automation"] = lane(&format!("osc.{param}"), &jumps, smooth_ms);
                let is = steepest(&render(&v).left[4800..72_000]) / most;
                assert!(is < times, "{warp} {param} in {smooth_ms} ms: {is:.2}");
            }
        }
    }
}

#[test]
fn a_part_of_a_moving_warp_is_the_same_as_in_the_whole() {
    for warp in WARPS {
        let p = json!({"bank": "vowel", "warp": warp, "warp_amount": 0.4, "unison": 3});
        let mut v = table(p, "A2");
        let nodes = v["instrument"]["voice_nodes"].as_array_mut().unwrap();
        nodes.push(json!({"id": "l", "type": "lfo", "params": {"rate_hz": 3}}));
        v["instrument"]["modulation"] = json!([
            {"from": "l", "to": "osc.warp_amount", "amount": 0.4},
            {"from": "l", "to": "osc.position", "amount": 0.5}
        ]);
        let whole = render(&v).left;
        let window = Some((1.5, 1.0));
        let part = render_with(
            &v,
            &Options {
                window,
                ..Options::default()
            },
        );
        assert_eq!(part.left[..], whole[36_000..60_000], "{warp}");
    }
}

#[test]
fn an_even_morph_keeps_the_loudness_and_every_partial() {
    for bank in autosynth::dsp::BANKS {
        for note in ["C1", "A3", "C7"] {
            let all = (0..=16).map(|k| {
                let p = json!({"bank": bank, "position": f64::from(k) / 16.0, "morph": "even"});
                loudness(&render(&table(p, note)))
            });
            let (lo, hi) = all.fold((f64::MAX, f64::MIN), |(a, b), x| (a.min(x), b.max(x)));
            assert!(hi - lo < 1.0, "{bank} {note}: {lo:.1} to {hi:.1} LUFS");
        }
        // Halfway between two frames no partial is under both.
        for frame in 0..4 {
            let at = |x: f64| {
                let p = json!({"bank": bank, "position": x / 4.0, "morph": "even"});
                let x = render(&table(p, "A3")).left;
                [1.0, 2.0, 3.0, 4.0, 5.0]
                    .map(|k| 10f64.powf(at_hz(&x[4800..52_800], 48_000, 220.0 * k) / 20.0))
            };
            let [a, b, half] = [0.0, 1.0, 0.5].map(|x| at(f64::from(frame) + x));
            for k in 0..5 {
                let least = f64::min(a[k], b[k]);
                assert!(
                    half[k] > 0.8 * least - 1e-6,
                    "{bank} {frame}: partial {} is {}, under {least}",
                    k + 1,
                    half[k]
                );
            }
        }
    }
}

#[test]
fn the_estimate_counts_every_cycle_drawn_anew() {
    let cost = |params: Value, to: &str, by: f64| {
        let mut v = table(params, "A1");
        let nodes = v["instrument"]["voice_nodes"].as_array_mut().unwrap();
        nodes.push(json!({"id": "l", "type": "lfo", "params": {"rate_hz": 15}}));
        v["instrument"]["modulation"] = json!([{"from": "l", "to": to, "amount": by}]);
        let p = Patch::from_json(&v).unwrap();
        let r = Registry::standard();
        let c = p.plan(&r).unwrap().cost(&Options::default()).unwrap();
        c.estimated_seconds
    };
    let warp = |by: f64, to: &str| cost(json!({"warp": "sync", "warp_amount": 0.5}), to, by);
    let plain = cost(json!({}), "osc.tune_st", 24.0);
    let still = warp(0.5, "osc.tune_st");
    let pitch = warp(24.0, "osc.tune_st");
    let amount = warp(0.5, "osc.warp_amount");
    assert!((still / plain - 1.0).abs() < 0.01, "{still} {plain}");
    assert!(pitch > 5.0 * plain, "{pitch} {plain}");
    assert!(amount > 3.0 * pitch, "{amount} {pitch}");
    // An even morph reckons all frames anew for each semitone.
    let even = |n: i32| {
        let frames: Vec<_> = (0..n).map(|k| json!({"tilt_db": -k % 24})).collect();
        let p = json!({"frames": frames, "morph": "even"});
        cost(p, "osc.tune_st", 12.0)
    };
    assert!(even(32) > 2.0 * even(2));
    // Bent, it runs at four times the rate; an input at a depth of 0 is free.
    let bent = |depth: f64, unison: usize| {
        let p = json!({"pm_depth": depth, "unison": unison});
        let v = driven(p, "pm", json!({}), "A1");
        let p = Patch::from_json(&v).unwrap();
        let r = Registry::standard();
        let c = p.plan(&r).unwrap().cost(&Options::default()).unwrap();
        c.estimated_seconds
    };
    assert!(bent(1.0, 1) > 2.0 * bent(0.0, 1));
    assert!(bent(1.0, 7) > 4.0 * bent(0.0, 7));
}

#[test]
fn the_estimate_counts_the_cycles_a_note_draws_as_it_starts() {
    let cost = |from: Option<&str>, notes: usize, length: f64| {
        let mut v = table(json!({"warp": "sync", "warp_amount": 0.5}), "A1");
        if let Some(from) = from {
            v["instrument"]["modulation"] =
                json!([{"from": from, "to": "osc.warp_amount", "amount": 0.2}]);
        }
        let all = (0..notes).map(|k| json!({"bar": 0, "beat": k as f64 * 4.0 / notes as f64, "length_beats": length, "note": "A1"}));
        v["performance"]["notes"] = all.collect();
        let p = Patch::from_json(&v).unwrap();
        let r = Registry::standard();
        let c = p.plan(&r).unwrap().cost(&Options::default()).unwrap();
        c.estimated_seconds
    };
    let extra =
        |notes, length| cost(Some("note.velocity"), notes, length) - cost(None, notes, length);
    let (one, many) = (extra(1, 0.1), extra(32, 0.1));
    assert!(one > 0.0 && (many / one - 32.0).abs() < 0.5, "{one} {many}");
    let long = extra(1, 3.5);
    assert!((long / one - 1.0).abs() < 0.1, "{long} {one}");
}

/// The level of each partial listed, under the loudest of them.
fn partials(x: &[f32], hz: f64, of: &[u32]) -> Vec<f64> {
    let level = |n: &u32| at_hz(&x[4800..52_800], 48_000, hz * f64::from(*n));
    let all: Vec<f64> = of.iter().map(level).collect();
    let top = all.iter().copied().fold(f64::MIN, f64::max);
    all.iter().map(|x| x - top).collect()
}

#[test]
fn a_frame_has_the_partials_it_lists() {
    let saw = |n: u32| -20.0 * f64::from(n).log10();
    let odd = |n: u32| if n % 2 == 1 { saw(n) } else { -200.0 };
    type Level<'a> = &'a dyn Fn(u32) -> f64;
    let square = json!([[0, 1], [0.5, 1], [0.5, -1], [1, -1]]);
    let cases: [(Value, Level); 6] = [
        (json!({"level_db": [0, -6, -96, -20]}), &|n| {
            [0.0, -6.0, -200.0, -20.0]
                .get(n as usize - 1)
                .copied()
                .unwrap_or(-200.0)
        }),
        (
            json!({"partial": [200, 7], "level_db": [0, -3]}),
            &|n| match n {
                200 => 0.0,
                7 => -3.0,
                _ => -200.0,
            },
        ),
        // -6.0206 dB an octave is 1 / n.
        (
            json!({"tilt_db": -6.020_6, "partial": [3, 5], "level_db": [-96, 6]}),
            &|n| match n {
                3 => -200.0,
                5 => saw(5) + 6.0,
                n => saw(n),
            },
        ),
        (json!({"points": square}), &odd),
        (json!({"points": square, "tilt_db": -6.020_6}), &|n| {
            2.0 * odd(n)
        }),
        // A triangle that starts and ends inside the cycle.
        (json!({"points": [[0.2, -1], [0.7, 1]]}), &|n| 2.0 * odd(n)),
    ];
    let of = [1, 2, 3, 4, 5, 7, 8, 9, 31, 200];
    for (frame, level) in cases {
        for morph in ["blend", "even"] {
            let x = render(&table(json!({"frames": [frame], "morph": morph}), "A1")).left;
            for (n, is) in of.iter().zip(partials(&x, 55.0, &of)) {
                let want = level(*n);
                assert!(
                    (is - want).abs() < 0.05 || want < -80.0 && is < -80.0,
                    "{frame} {morph}, partial {n}: {is:.2} dB, not {want:.2}"
                );
            }
        }
    }
}

#[test]
fn own_frames_alias_no_more_than_a_bank() {
    // As loud at the top as at the first partial, the worst for a table.
    let frames = json!([{"tilt_db": 0}, {"partial": [1, 2, 200, 512], "level_db": [0, 0, 0, 0]},
        {"points": [[0, 1], [0.3, 1], [0.3, -1], [0.6, 0.5], [0.6, -0.2]]}]);
    for warp in ["none", "sync", "squeeze", "mirror", "fold"] {
        for (note, hz) in [("A0", 27.5), ("A1", 55.0), ("A4", 440.0), ("C7", 2093.0045)] {
            for position in [0.0, 0.5, 0.8] {
                let p = json!({"frames": frames, "position": position, "warp": warp, "warp_amount": 0.4});
                let x = render(&table(p, note)).left;
                let clear = off_harmonic(&x[4800..64_800], 48_000, hz);
                assert!(clear > 70.0, "{warp} {note} at {position}: {clear:.1} dB");
            }
        }
    }
}

#[test]
fn frames_lie_where_they_say_and_are_as_loud_as_each_other() {
    let all = json!([
        {"position": 0.1, "level_db": [0, -6]},
        {"position": 0.3, "tilt_db": -3},
        {"position": 0.9, "points": [[0, 1], [0.1, 1], [0.1, -1], [1, -1]]},
        {"position": 1, "partial": [6, 7], "level_db": [-40, -40]},
    ]);
    let play = |frames: &Value, position: f64| {
        render(&table(
            json!({"frames": frames, "position": position}),
            "A3",
        ))
    };
    let bank = loudness(&render(&table(json!({"bank": "glass"}), "A3")));
    for (k, places) in [vec![0.0, 0.1], vec![0.3], vec![0.9], vec![1.0]]
        .iter()
        .enumerate()
    {
        let mut one = all[k].clone();
        one.as_object_mut().unwrap().remove("position");
        let alone = play(&json!([one]), 0.7);
        for place in places {
            let x = play(&all, *place);
            let off = x
                .left
                .iter()
                .zip(&alone.left)
                .fold(0.0, |a: f32, (x, y)| a.max((x - y).abs()));
            assert!(off < 1e-5, "frame {k} at {place}: {off}");
        }
        let off = loudness(&alone) - bank;
        assert!(off.abs() < 0.7, "frame {k}: {off:.2} LU");
    }
    // Halfway in what lies between two.
    let half = play(&all, 0.6).left;
    let of = [1, 2, 3, 40];
    let (a, b) = (play(&all, 0.3).left, play(&all, 0.9).left);
    assert!(half
        .iter()
        .zip(a.iter().zip(&b))
        .all(|(h, (a, b))| (h - 0.5 * (a + b)).abs() < 1e-5));
    assert_ne!(partials(&a, 220.0, &of), partials(&b, 220.0, &of));
}

#[test]
fn an_even_morph_does_not_raise_what_has_no_room_left() {
    let high = json!([{"tilt_db": -6}, {"partial": [12, 14, 16], "level_db": [0, -3, -6]}]);
    let peak = |frames: &Value, to: &str, warp: &str, morph: &str| {
        let p = json!({"frames": frames, "position": 0.5, "warp": warp, "warp_amount": 0.5, "morph": morph});
        let mut v = table(p, "C7");
        let nodes = v["instrument"]["voice_nodes"].as_array_mut().unwrap();
        nodes.push(json!({"id": "l", "type": "lfo", "params": {"rate_hz": 1}}));
        v["instrument"]["modulation"] = json!([{"from": "l", "to": "osc.position", "amount": 0.5}]);
        v["instrument"]["voice"] = json!({"mode": "mono", "legato": true});
        v["performance"]["notes"] = json!([
            {"bar": 0, "beat": 0, "length_beats": 2, "note": "C7"},
            {"bar": 0, "beat": 2, "length_beats": 1, "note": to}
        ]);
        render(&v).left.iter().fold(0.0, |a: f32, x| a.max(x.abs()))
    };
    // From a note with no partial left to one that has them all.
    let none = json!([{"partial": [40, 41, 42], "level_db": [0, 0, 0]}]);
    // To one between half the output rate and half the engine's.
    let over = json!([{"partial": [113], "level_db": [0]}]);
    for (frames, to, warps) in [
        (&high, "C3", &WARPS[..]),
        (&none, "C3", &["none"]),
        (&over, "B3", &["none"]),
    ] {
        for warp in warps {
            let (even, blend) = (
                peak(frames, to, warp, "even"),
                peak(frames, to, warp, "blend"),
            );
            assert!(
                even < 2.5 * blend,
                "{warp} {to}: {even:.2}, blend {blend:.2}"
            );
        }
    }
}

#[test]
fn grains_play_frames_where_they_lie() {
    let play = |frames: Value| {
        let mut v = table(
            json!({"frames": frames, "position": 0.1, "scatter": 0}),
            "A3",
        );
        v["instrument"]["voice_nodes"][0]["type"] = json!("grains");
        render(&v).left
    };
    let x = play(json!([
        {"position": 0, "level_db": [0, -6]},
        {"position": 0.1, "tilt_db": -3},
        {"position": 1, "partial": [6, 7], "level_db": [0, 0]}
    ]));
    let alone = play(json!([{"tilt_db": -3}]));
    let off = x.iter().zip(&alone).map(|(x, y)| (x - y).abs());
    assert!(off.fold(0.0, f32::max) < 1e-5);
    assert!(alone.iter().any(|x| x.abs() > 0.1));
}

#[test]
fn frames_are_held_once_for_all_voices() {
    let cost = |frames: Value, polyphony: u32| {
        let mut p = table(json!({"frames": frames}), "A3");
        p["instrument"]["voice"] = json!({"polyphony": polyphony});
        render(&p).report.cost.memory_bytes as f64
    };
    let full = json!(vec![json!({"tilt_db": -6}); 32]);
    let more = cost(full.clone(), 16) - cost(json!([]), 16);
    // What the tables take: 32 frames, 20 tables of 16384 samples of 4 bytes.
    let want = 32.0 * 20.0 * 16_384.0 * 4.0;
    assert!((want..1.1 * want).contains(&more), "{more}");
    assert!(cost(full.clone(), 1) > want);
}

/// A wavetable with `by` in its port.
fn driven(params: Value, port: &str, by: Value, note: &str) -> Value {
    let mut v = table(params, note);
    let nodes = v["instrument"]["voice_nodes"].as_array_mut().unwrap();
    nodes[0]["inputs"] = json!({port: "by"});
    nodes.push(json!({"id": "by", "type": "osc", "params": by}));
    v
}

#[test]
fn modulation_of_a_sine_is_that_of_an_osc() {
    // The sine of an osc is reckoned, not read from a table.
    for (port, param, depth) in [("pm", "pm_depth", 4.0), ("fm", "fm_depth", 2.0)] {
        for note in ["A1", "A4", "A6"] {
            let by = json!({"wave": "sine", "ratio": 2});
            let own = json!({"frames": [{"partial": [1], "level_db": [0]}], param: depth});
            let mut osc = driven(
                json!({"wave": "sine", param: depth}),
                port,
                by.clone(),
                note,
            );
            osc["instrument"]["voice_nodes"][0]["type"] = json!("osc");
            if port == "pm" {
                osc["instrument"]["voice_nodes"][0]["params"]["clean"] = json!(true);
            }
            let mut own = driven(own, port, by, note);
            // A wavetable takes more out of its input over hearing, and is later.
            for v in [&mut own, &mut osc] {
                v["instrument"]["oversample"] = json!(1);
            }
            let (own, osc) = (render(&own).left, render(&osc).left);
            // A frame has a loudness of its own.
            let times = 10f64.powf((rms_db(&own) - rms_db(&osc)) / 20.0) as f32;
            let off: Vec<f32> = own.iter().zip(&osc).map(|(a, b)| a - times * b).collect();
            let under = rms_db(&own) - rms_db(&off);
            assert!(under > 60.0, "{port} {note}: {under:.1} dB");
        }
    }
}

#[test]
fn modulated_tables_hardly_alias() {
    // Whole ratios: every partial that belongs is a multiple of the note.
    let frames =
        json!([{"tilt_db": -3}, {"partial": [1, 3, 30, 31, 200], "level_db": [0, -6, 0, 0, -6]}]);
    let sources = [json!({"frames": frames}), json!({"bank": "digital"})];
    // A saw leaves more than a sine, on high notes most.
    for (note, f0, saw) in [
        ("A2", 110.0, 80.0),
        ("A4", 440.0, 60.0),
        ("A6", 1760.0, 44.0),
    ] {
        for warp in ["none", "sync", "squeeze", "mirror", "fold"] {
            for (k, source) in sources.iter().enumerate() {
                for (wave, port, param, depth, ratio, least) in [
                    ("saw", "pm", "pm_depth", 1.0, 1, saw),
                    ("sine", "pm", "pm_depth", 1.1, 3, 65.0),
                    ("sine", "pm", "pm_depth", 12.0, 1, 65.0),
                    ("sine", "pm", "pm_depth", 4.0, 3, 65.0),
                    ("sine", "fm", "fm_depth", 6.0, 1, 65.0),
                    ("sine", "fm", "fm_depth", 6.0, 3, 65.0),
                ] {
                    let mut p = source.clone();
                    p["position"] = json!(0.5);
                    p["warp"] = json!(warp);
                    p["warp_amount"] = json!(0.5);
                    p[param] = json!(depth);
                    let v = driven(p, port, json!({"wave": wave, "ratio": ratio}), note);
                    let clear = off_harmonic(&render(&v).left[14_400..80_000], 48_000, f0);
                    assert!(
                        clear > least,
                        "{note} {warp} {k}, {wave} {port} {depth} at {ratio}: {clear:.1} dB"
                    );
                }
            }
        }
    }
}

#[test]
fn modulation_that_does_nothing_leaves_the_wave() {
    let p = json!({"bank": "vowel", "position": 0.3, "unison": 3, "spread": 0.5, "warp": "fold", "warp_amount": 0.4});
    let want = render(&table(p.clone(), "A3"));
    // At a depth of 0 it is the same path, bit for bit.
    let off = render(&driven(p.clone(), "pm", json!({}), "A3"));
    assert_eq!(off.left, want.left);
    // Next to nothing runs the other path, which sounds the same.
    let mut little = p;
    little["pm_depth"] = json!(1e-4);
    let is = render(&driven(little, "pm", json!({}), "A3"));
    let (is, want) = (loudness(&is), loudness(&want));
    assert!((is - want).abs() < 0.1, "{is:.2}, {want:.2} LUFS");
}

#[test]
fn an_even_morph_makes_no_steps_while_the_pitch_moves() {
    let sine = json!({"partial": [1], "level_db": [0]});
    let mut v = table(json!({"frames": [sine, sine], "morph": "even"}), "C3");
    let nodes = v["instrument"]["voice_nodes"].as_array_mut().unwrap();
    nodes.push(json!({"id": "l", "type": "lfo", "params": {"rate_hz": 5}}));
    v["instrument"]["modulation"] = json!([{"from": "l", "to": "osc.tune_st", "amount": 12}]);
    let x = render(&v).left;
    // 2000 Hz is over the sine and what the vibrato puts around it.
    let most = (2..20)
        .map(|k| at_hz(&x[9600..57_600], 48_000, 1000.0 * f64::from(k)))
        .fold(f64::MIN, f64::max);
    let clear = rms_db(&x[9600..57_600]) - most;
    assert!(clear > 100.0, "{clear:.1} dB");
}
