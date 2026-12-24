//! What the reverb does to a click, a sine and noise.
mod common;
use autosynth::dsp::{fft, random_at};
use autosynth::registry::{Ends, Io, Module, ModuleDef, ParamDef, Scope, Setup};
use autosynth::variant::Patch;
use autosynth::{Options, Registry, Rendered};
use common::*;
use serde_json::{json, Value};
use std::f64::consts::{PI, SQRT_2, TAU};

const RATE: f64 = 48_000.0;
/// The frame of the output with the click.
const CLICK: usize = 240;
const KINDS: [&str; 3] = ["hall", "room", "plate"];

/// A click after 5 ms, at an engine rate of 96 kHz, noise or a sine, on either side or both.
struct Test {
    kind: usize,
    hz: f64,
    end: f64,
    sides: [f64; 2],
}

impl Module for Test {
    fn run(&mut self, io: &mut Io) {
        for i in 0..io.n {
            let t = io.age + i as u64;
            let x = match self.kind {
                0 => f64::from(u8::from(t == 480)),
                _ if t as f64 >= self.end => 0.0,
                1 => 0.5 * random_at(7, t as i64),
                _ => 0.25 * (TAU * self.hz * t as f64).sin() * (t as f64 * 1e-3).min(1.0),
            };
            io.out.l[i] = x * self.sides[0];
            io.out.r[i] = x * self.sides[1];
        }
    }
}

fn test_signal() -> ModuleDef {
    ModuleDef {
        id: "test",
        scope: Scope::Voice,
        summary: "a test signal",
        params: vec![
            ParamDef::choice("kind", &["click", "noise", "sine"], "click", ""),
            ParamDef::linear("hz", (1.0, 20_000.0), 1000.0, "Hz", "").fixed(),
            ParamDef::linear("seconds", (0.0, 60.0), 1.0, "s", "").fixed(),
            ParamDef::choice("side", &["both", "left", "right"], "both", ""),
        ],
        channels: |_| 2,
        ends: Ends::At(|_, held| held),
        make: |s: &Setup| {
            let side = s.choice("side");
            Box::new(Test {
                kind: s.choice("kind"),
                hz: s.number("hz") / s.rate,
                end: s.number("seconds") * s.rate,
                sides: [f64::from(side != 2), f64::from(side != 1)],
            })
        },
        ..ModuleDef::blank()
    }
}

/// `params` over a wet reverb that hides nothing, one beat a second.
fn patch(signal: Value, params: Value, seconds: u32) -> Value {
    let mut all = json!({"mix": 1, "lowcut_hz": 10, "predelay_ms": 0});
    for (k, v) in params.as_object().unwrap() {
        all[k] = v.clone();
    }
    json!({
        "instrument": {
            "voice_nodes": [{"id": "t", "type": "test", "params": signal}],
            "voice_out": "t",
            "shared_nodes": [{"id": "room", "type": "reverb", "inputs": {"in": "voices"}, "params": all}],
            "out": "room",
            "guard": "off"
        },
        "performance": {"beats": seconds, "bpm": 60,
            "notes": [{"bar": 0, "beat": 0, "length_beats": f64::from(seconds) - 0.01, "note": "A4"}]}
    })
}

fn play(p: &Value, o: &Options) -> Rendered {
    let mut r = Registry::standard();
    r.register(test_signal()).unwrap();
    let p = Patch::from_json(p).unwrap_or_else(|e| panic!("{e}"));
    p.plan(&r).unwrap().render(o).unwrap()
}

fn wet(signal: Value, params: Value, seconds: u32) -> Rendered {
    play(&patch(signal, params, seconds), &Options::default())
}

/// Both sides of a click on the left and of one on the right.
fn clicks(params: &Value, seconds: u32) -> Vec<Vec<f32>> {
    ["left", "right"]
        .iter()
        .flat_map(|side| {
            let o = wet(json!({"side": side}), params.clone(), seconds);
            [&o.left, &o.right].map(|x| x[CLICK..].to_vec())
        })
        .collect()
}

/// The part of a sound between two frequencies, the edges a third of an
/// octave wide.
fn band(x: &[f32], lo: f64, hi: f64) -> Vec<f64> {
    let n = (2 * x.len()).next_power_of_two();
    let mut re: Vec<f64> = x.iter().map(|x| f64::from(*x)).collect();
    re.resize(n, 0.0);
    let mut im = vec![0.0; n];
    fft(&mut re, &mut im, false);
    for k in 0..n {
        let hz = k.min(n - k) as f64 * RATE / n as f64;
        let edge = |octaves: f64| (1.5 * octaves + 0.5).clamp(0.0, 1.0);
        let g = edge((hz / lo).log2()).min(edge((hi / hz).log2()));
        let g = (0.25 * TAU * g).sin().powi(2);
        re[k] *= g;
        im[k] *= g;
    }
    fft(&mut re, &mut im, true);
    re[..x.len()].iter().map(|x| x / n as f64).collect()
}

/// Faded in and out, so that the cut at either end is not heard as a click.
fn faded(x: &[f32]) -> Vec<f32> {
    let step = PI / x.len() as f64;
    (0..x.len())
        .map(|i| x[i] * (step * i as f64).sin().powi(2) as f32)
        .collect()
}

fn power(x: &[f64]) -> f64 {
    x.iter().map(|x| x * x).sum()
}

/// The time to fall 60 dB, from the slope between 5 and 35 dB down of the
/// energy that is still to come (Schroeder 1965).
fn decay(sounds: &[Vec<f32>], (lo, hi): (f64, f64)) -> f64 {
    let mut left = vec![0.0; sounds[0].len()];
    for x in sounds {
        for (left, x) in left.iter_mut().zip(band(x, lo, hi)) {
            *left += x * x;
        }
    }
    for i in (0..left.len() - 1).rev() {
        left[i] += left[i + 1];
    }
    let fall = |i: usize| 10.0 * (left[i] / left[0]).log10();
    let points: Vec<(f64, f64)> = (0..left.len())
        .step_by(16)
        .map(|i| (i as f64 / RATE, fall(i)))
        .skip_while(|p| p.1 > -5.0)
        .take_while(|p| p.1 > -35.0)
        .collect();
    let n = points.len() as f64;
    let (t, d) = points
        .iter()
        .fold((0.0, 0.0), |a, p| (a.0 + p.0 / n, a.1 + p.1 / n));
    let slope = points.iter().map(|p| (p.0 - t) * (p.1 - d)).sum::<f64>()
        / points.iter().map(|p| (p.0 - t).powi(2)).sum::<f64>();
    -60.0 / slope
}

fn decays_as_asked(kind: &str) {
    let bands = [(50.0, 160.0), (700.0, 1400.0), (7000.0, 14_000.0)];
    for (sizes, decay_s, treble, bass) in [
        // A short decay of so few lows is told from many rooms.
        (&[0.2, 0.35, 0.5, 0.7, 1.0, 1.4, 2.0][..], 0.3, 1.0, 1.0),
        (&[1.0], 1.8, 0.3, 1.0),
        (&[2.0], 5.0, 0.2, 1.6),
        (&[0.2], 10.0, 1.0, 1.0),
    ] {
        let seconds = (1.1 * decay_s * f64::max(bass, 1.0) + 1.0) as u32 + 1;
        let mut all = Vec::new();
        for size in sizes {
            all.extend(clicks(
                &json!({"character": kind, "size": size, "decay_s": decay_s,
                        "treble": treble, "bass": bass, "damping_hz": 4000}),
                seconds,
            ));
        }
        for (range, ratio) in bands.into_iter().zip([bass, 1.0, treble]) {
            let want = decay_s * ratio;
            let off = 100.0 * (decay(&all, range) / want - 1.0);
            println!("{kind} {sizes:?} {range:?} {want:.2} s: {off:+.1} %");
            assert!(
                off.abs() < 5.0,
                "{kind} {sizes:?} {range:?} {want:.2} s: {off:+.1} %"
            );
        }
    }
}

#[test]
fn each_band_decays_in_the_time_it_is_given() {
    std::thread::scope(|s| {
        for kind in KINDS {
            s.spawn(move || decays_as_asked(kind));
        }
    });
}

/// The share of samples outside the standard deviation of the 20 ms round
/// them, 1 for noise (Abel and Huang 2006).
fn density(x: &[f32], at: usize) -> f64 {
    let w = |k: usize| 0.5 - 0.5 * (TAU * k as f64 / 960.0).cos();
    let x: Vec<f64> = x[at - 480..=at + 480]
        .iter()
        .map(|x| f64::from(*x))
        .collect();
    let sum: f64 = (0..=960).map(w).sum();
    let mean = |f: &dyn Fn(f64) -> f64| (0..=960).map(|k| w(k) * f(x[k])).sum::<f64>() / sum;
    let deviation = mean(&|x| x * x).sqrt();
    mean(&|x| f64::from(u8::from(x.abs() > deviation))) / 0.317_310_5
}

#[test]
fn a_click_is_dense_within_60_ms() {
    for kind in KINDS {
        let all = clicks(&json!({"character": kind}), 2);
        for ms in (60..200).step_by(10) {
            let d = all.iter().map(|x| density(x, 48 * ms)).sum::<f64>() / all.len() as f64;
            assert!(d > 0.9, "{kind} at {ms} ms: {d:.2}");
        }
    }
}

/// Of the spectrum from 300 to 1200 Hz: the geometric over the plain mean, the
/// peak over the mean, and the strongest line over the 40 Hz round it, in dB.
fn colour(x: &[f64]) -> [f64; 3] {
    let n = x.len();
    let mut re: Vec<f64> = (0..n)
        .map(|k| x[k] * (0.5 - 0.5 * (TAU * k as f64 / n as f64).cos()))
        .collect();
    let mut im = vec![0.0; n];
    fft(&mut re, &mut im, false);
    let bin = |hz: f64| (hz * n as f64 / RATE) as usize;
    let p: Vec<f64> = (0..bin(1300.0))
        .map(|k| re[k] * re[k] + im[k] * im[k])
        .collect();
    let part = &p[bin(300.0)..bin(1200.0)];
    let mean = part.iter().sum::<f64>() / part.len() as f64;
    let logs = part.iter().map(|p| p.log10()).sum::<f64>() / part.len() as f64;
    let peak = part.iter().fold(0.0, |a: f64, p| a.max(*p));
    let round = bin(20.0);
    let line = (bin(300.0)..bin(1200.0))
        .map(|k| {
            let near = &p[k - round..=k + round];
            p[k] / (near.iter().sum::<f64>() / near.len() as f64)
        })
        .fold(0.0, f64::max);
    [
        10.0 * (logs - mean.log10()),
        10.0 * (peak / mean).log10(),
        10.0 * line.log10(),
    ]
}

#[test]
fn the_tail_is_noise_without_a_tone() {
    const LONG: usize = 1 << 16;
    let mean = |all: &[Vec<f64>]| {
        let mut m = [0.0; 3];
        for x in all {
            for (m, c) in m.iter_mut().zip(colour(x)) {
                *m += c / all.len() as f64;
            }
        }
        m
    };
    for kind in KINDS {
        for (decay_s, seconds) in [(1.8, 3), (8.0, 6)] {
            let p =
                json!({"character": kind, "decay_s": decay_s, "treble": 1, "damping_hz": 20_000});
            let from = (0.4 * decay_s * RATE) as usize;
            let tails: Vec<Vec<f64>> = clicks(&p, seconds)
                .iter()
                .map(|x| x[from..from + LONG].iter().map(|x| f64::from(*x)).collect())
                .collect();
            let noise: Vec<Vec<f64>> = (0..16)
                .map(|key| {
                    (0..LONG)
                        .map(|i| {
                            let u: f64 = (0..6).map(|j| random_at(key * 8 + j, i as i64)).sum();
                            u * 10f64.powf(-3.0 * i as f64 / (decay_s * RATE))
                        })
                        .collect()
                })
                .collect();
            let (tail, noise) = (mean(&tails), mean(&noise));
            let [flat, peak, line] = std::array::from_fn(|k| tail[k] - noise[k]);
            println!(
                "{kind} {decay_s} s: flatness {flat:+.2}, peak {peak:+.2}, line {line:+.2} dB"
            );
            assert!(
                flat.abs() < 1.0,
                "{kind} {decay_s} s: flatness {flat:+.2} dB"
            );
            assert!(peak < 2.0, "{kind} {decay_s} s: peak {peak:+.2} dB");
            assert!(line < 3.0, "{kind} {decay_s} s: a line {line:+.2} dB");
        }
    }
}

#[test]
fn the_sides_are_balanced_and_apart_and_survive_mono() {
    for kind in KINDS {
        for size in [0.3, 1.0, 2.0] {
            let p = json!({"character": kind, "size": size});
            let o = wet(json!({"kind": "noise", "seconds": 4}), p, 6);
            let lean = rms_db(&o.right) - rms_db(&o.left);
            let sum: Vec<f32> = o.left.iter().zip(&o.right).map(|(l, r)| l + r).collect();
            let both = 10.0
                * (10f64.powf(0.1 * rms_db(&o.left)) + 10f64.powf(0.1 * rms_db(&o.right))).log10();
            // Two sides that share nothing add up in power: 0 dB.
            let mono = rms_db(&sum) - both;
            println!("{kind} size {size}: {lean:+.2} dB to the right, mono {mono:+.2} dB");
            assert!(
                lean.abs() < 0.5,
                "{kind} size {size}: {lean:+.2} dB to the right"
            );
            assert!(mono.abs() < 0.5, "{kind} size {size}: mono {mono:+.2} dB");
        }
    }
}

#[test]
fn the_two_inputs_are_heard_apart() {
    let far = json!({"mix": 1});
    let all = clicks(&far, 2);
    let same = |a: &[f32], b: &[f32]| {
        let [a, b] = [a, b].map(|x| x.iter().map(|x| f64::from(*x)).collect::<Vec<_>>());
        let ab: f64 = a.iter().zip(&b).map(|(a, b)| a * b).sum();
        ab / (power(&a) * power(&b)).sqrt()
    };
    for (a, b) in [(0, 2), (1, 3), (0, 1), (2, 3)] {
        let c = same(&all[a], &all[b]);
        assert!(c.abs() < 0.15, "{a} and {b}: {c:.2}");
    }
}

#[test]
fn it_is_stable_and_comes_to_rest() {
    for rate in [22_050, 48_000, 96_000] {
        for kind in KINDS {
            for (size, decay_s, bass) in [
                (0.2, 12.0, 2.0),
                (2.0, 12.0, 2.0),
                (0.2, 0.1, 0.3),
                (2.0, 0.1, 0.3),
            ] {
                let p = json!({"character": kind, "size": size, "decay_s": decay_s, "bass": bass,
                    "treble": 1, "motion": 1, "damping_hz": 20_000});
                let p = patch(json!({"kind": "noise", "seconds": 1}), p, 8);
                let o = play(
                    &p,
                    &Options {
                        rate,
                        ..Options::default()
                    },
                );
                let second = |s: usize| rms_db(&o.left[s * rate as usize..(s + 1) * rate as usize]);
                let (early, late) = (second(1), second(6));
                let what = format!("{kind} size {size} decay {decay_s} at {rate}");
                assert!(
                    early < 20.0 && late < early,
                    "{what}: {early:.1} then {late:.1} dB"
                );
                if decay_s < 1.0 {
                    let rest = &o.left[4 * rate as usize..7 * rate as usize];
                    assert!(rest.iter().all(|x| *x == 0.0), "{what}: it never rests");
                }
            }
        }
    }
}

#[test]
fn a_parameter_that_jumps_neither_bursts_nor_clicks() {
    let tone = json!({"kind": "sine", "hz": 400, "seconds": 9});
    let steady = |p: Value| wet(tone.clone(), p, 8).left[48_000..336_000].to_vec();
    for (id, low, high) in [("damping_hz", 300.0, 20_000.0), ("lowcut_hz", 10.0, 2000.0)] {
        let points: Vec<Value> = (0..160)
            .map(|k| json!({"beat": f64::from(k) * 0.05, "value": if k % 2 == 0 { low } else { high }, "curve": "hold"}))
            .collect();
        let mut p = patch(tone.clone(), json!({"decay_s": 4}), 8);
        p["performance"]["automation"] =
            json!([{"target": format!("room.{id}"), "points": points}]);
        let x = play(&p, &Options::default()).left[48_000..336_000].to_vec();
        let peak = |x: &[f32]| x.iter().fold(0.0, |a: f32, x| a.max(x.abs()));
        let still = [low, high].map(|v| peak(&steady(json!({"decay_s": 4, id: v}))));
        assert!(
            peak(&x) < 1.2 * still[0].max(still[1]),
            "{id}: {} against {still:?}",
            peak(&x)
        );
        let x = faded(&x);
        let whole: Vec<f64> = x.iter().map(|x| f64::from(*x)).collect();
        let above = 10.0 * (power(&band(&x, 4000.0, 20_000.0)) / power(&whole)).log10();
        println!("{id}: {above:.1} dB over 4 kHz");
        assert!(above < -75.0, "{id}: {above:.1} dB over 4 kHz");
    }
}

#[test]
fn motion_keeps_a_held_sine_in_tune() {
    for kind in KINDS {
        for hz in [220.0, 1000.0, 4000.0] {
            let o = wet(
                json!({"kind": "sine", "hz": hz, "seconds": 6}),
                json!({"character": kind, "decay_s": 0.8}),
                6,
            );
            let c = cents(pitch(&o.left[96_000..240_000], 48_000, hz), hz);
            println!("{kind} {hz} Hz: {c:+.1} cents");
            assert!(c.abs() < 5.0, "{kind} {hz} Hz: {c:+.1} cents");
            // What the motion adds lies close by: no clicks.
            let x = faded(&o.left[96_000..240_000]);
            let all: Vec<f64> = x.iter().map(|x| f64::from(*x)).collect();
            let near = band(&x, 0.6 * hz, 1.6 * hz);
            let rest: Vec<f64> = all.iter().zip(&near).map(|(a, b)| a - b).collect();
            let rest = 10.0 * (power(&rest) / power(&all)).log10();
            println!("  {rest:.1} dB elsewhere");
            assert!(rest < -80.0, "{kind} {hz} Hz: {rest:.1} dB elsewhere");
        }
    }
}

#[test]
fn a_part_of_the_reverb_is_the_same_as_in_the_whole() {
    for (decay_s, bass, round) in [
        (0.5, 1.0, true),
        (3.0, 1.0, true),
        (6.0, 2.0, true),
        (6.0, 2.0, false),
    ] {
        for kind in KINDS {
            let mut p = patch(
                // The bass rings longest, so it is what a short run-up would lose.
                if bass > 1.0 {
                    json!({"kind": "sine", "hz": 80, "seconds": 1})
                } else {
                    json!({"kind": "noise", "seconds": 1})
                },
                json!({"character": kind, "decay_s": decay_s, "bass": bass, "treble": 1, "motion": 1}),
                4,
            );
            p["performance"]["notes"][0]["beat"] = json!(2);
            p["performance"]["notes"][0]["length_beats"] = json!(1.5);
            p["performance"]["loop"] = json!(round);
            let whole = play(&p, &Options::default());
            let peak = whole.left.iter().fold(0.0, |a: f32, x| a.max(x.abs()));
            let window = Some((3.0, 1.0));
            let part = play(
                &p,
                &Options {
                    window,
                    ..Options::default()
                },
            );
            let off = part
                .left
                .iter()
                .zip(&whole.left[144_000..])
                .chain(part.right.iter().zip(&whole.right[144_000..]))
                .fold(0.0, |a: f32, (x, y)| a.max((x - y).abs()));
            println!("{kind} {decay_s} s: {off:e} under {peak}");
            assert!(off < 2e-3 * peak, "{kind} {decay_s} s: {off} under {peak}");
            // What rings past the end of a loop is in its start.
            let before = rms_db(&whole.left[..400]);
            assert_eq!(
                before > -60.0,
                round && decay_s > 1.0,
                "{kind} {decay_s} s: {before:.1} dB at the start"
            );
        }
    }
}

#[test]
fn the_seed_moves_the_tail_and_nothing_else() {
    let at = |seed: u32, motion: f64| {
        let mut p = patch(json!({}), json!({"motion": motion}), 2);
        p["performance"]["seed"] = json!(seed);
        play(&p, &Options::default()).left
    };
    assert!(at(1, 0.5) == at(1, 0.5) && at(1, 0.5) != at(2, 0.5));
    assert!(at(1, 0.0) == at(2, 0.0));
}

#[test]
fn each_character_is_a_room_of_its_own() {
    let all = KINDS.map(|kind| clicks(&json!({"character": kind}), 2).concat());
    for (a, b) in [(0, 1), (0, 2), (1, 2)] {
        let [x, y] = [a, b].map(|k| band(&all[k], 20.0, 20_000.0));
        let xy: f64 = x.iter().zip(&y).map(|(x, y)| x * y).sum();
        let c = xy / (power(&x) * power(&y)).sqrt();
        println!("{} and {}: {c:.2}", KINDS[a], KINDS[b]);
        assert!(c.abs() < 0.3, "{} and {}: {c:.2}", KINDS[a], KINDS[b]);
    }
}

#[test]
fn a_hall_and_a_room_begin_with_reflections_of_their_own() {
    for (kind, least) in [("hall", 0.0), ("room", 4.5)] {
        let all = clicks(&json!({"character": kind}), 2);
        let level = |from: usize, to: usize| {
            let part = all.iter().flat_map(|x| &x[48 * from..48 * to]);
            let sum: f64 = part.map(|x| f64::from(*x).powi(2)).sum();
            10.0 * (sum / (to - from) as f64).log10()
        };
        let first = level(0, 8) - level(60, 120);
        println!("{kind}: {first:+.1} dB over the tail");
        assert!(first > least, "{kind}: {first:+.1} dB over the tail");
    }
}

#[test]
fn the_low_cut_takes_the_lows_out_of_the_room_alone() {
    let at = |lowcut: f64| {
        let o = wet(
            json!({"kind": "noise", "seconds": 2}),
            json!({"lowcut_hz": lowcut}),
            2,
        );
        [(50.0, 100.0), (4000.0, 8000.0)]
            .map(|(lo, hi)| 10.0 * power(&band(&o.left, lo, hi)).log10())
    };
    let ([low, high], [low_cut, high_cut]) = (at(10.0), at(1000.0));
    println!("{:.1} {:.1}", low - low_cut, high - high_cut);
    assert!(low - low_cut > 18.0, "lows fall by {:.1} dB", low - low_cut);
    assert!(
        (high - high_cut).abs() < 0.5,
        "highs fall by {:.1} dB",
        high - high_cut
    );
}

#[test]
fn a_smaller_room_is_louder_and_the_bass_begins_at_250_hz() {
    let sizes = [0.2, 1.0, 2.0];
    // The energy of both sides against that of the click, as measured.
    let levels = [
        [-3.0, -11.2, -14.2],
        [-1.1, -8.1, -10.9],
        [-2.4, -10.0, -13.1],
    ];
    for (kind, levels) in KINDS.into_iter().zip(levels) {
        for (size, want) in sizes.into_iter().zip(levels) {
            let p = json!({"character": kind, "size": size, "decay_s": 1, "treble": 1, "bass": 2});
            let all = clicks(&p, 3);
            let sum: f64 = all.iter().flatten().map(|x| f64::from(*x).powi(2)).sum();
            let level = 10.0 * (sum / 2.0).log10();
            // Halfway between the decays of 2 s below and 1 s above.
            let corner = decay(&all, (177.0, 354.0));
            println!("{kind} size {size}: {level:.1} dB, {corner:.2} s at 250 Hz");
            assert!(
                (level - want).abs() < 1.0,
                "{kind} size {size}: {level:.1} dB"
            );
            assert!(
                (corner / SQRT_2 - 1.0).abs() < 0.08,
                "{kind} size {size}: {corner:.2} s at 250 Hz"
            );
        }
    }
}

#[test]
fn the_mix_keeps_the_power() {
    let at = |mix: f64| wet(json!({}), json!({"mix": mix}), 1).left;
    let (dry, wet) = (at(0.0), at(1.0));
    for mix in [0.25, 0.5] {
        let (w, d) = (mix * PI / 2.0).sin_cos();
        let off = (at(mix).iter().zip(dry.iter().zip(&wet)))
            .map(|(x, (a, b))| (f64::from(*x) - d * f64::from(*a) - w * f64::from(*b)).abs())
            .fold(0.0, f64::max);
        assert!(off < 1e-6, "mix {mix}: {off:e}");
    }
}
