mod common;
use autosynth::measure::{measure, Sound};
use autosynth::Options;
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

/// The steepest step between two samples.
fn steepest(x: &[f32]) -> f32 {
    x.windows(2).fold(0.0, |a, w| a.max((w[1] - w[0]).abs()))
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
                let o = render(&table(p, note));
                let m = measure(&Sound {
                    rate: o.rate,
                    left: &o.left,
                    right: &o.right,
                });
                m.loudness_lufs.expect("a sound")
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
