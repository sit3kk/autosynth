//! The three-band compressor, against models of its own.
mod common;
use autosynth::dsp::{fft, random_at};
use autosynth::registry::{Holds, Io, Module, ModuleDef, ParamDef, Scope};
use autosynth::variant::Patch;
use autosynth::{Options, Registry, Rendered};
use common::rms_db;
use serde_json::{json, Value};
use std::f64::consts::{PI, SQRT_2, TAU};

/// A sine, white noise or one impulse, with a level for each side.
fn source() -> ModuleDef {
    struct Source {
        kind: usize,
        rate: f64,
        random: u64,
    }
    impl Module for Source {
        fn run(&mut self, io: &mut Io) {
            for i in 0..io.n {
                let t = io.frame + i as i64;
                let x = match self.kind {
                    0 => (TAU * (io.params[1].at(i) * t as f64 / self.rate).fract()).sin(),
                    1 => 2.0 * random_at(self.random, t) - 1.0,
                    _ => f64::from(u8::from(io.age == 0 && i == 0)),
                };
                io.out.l[i] = x * io.params[2].at(i);
                io.out.r[i] = x * io.params[3].at(i);
            }
        }
    }
    ModuleDef {
        id: "source",
        scope: Scope::Voice,
        params: vec![
            ParamDef::choice("kind", &["sine", "noise", "impulse"], "sine", ""),
            ParamDef::linear("hz", (0.0, 50_000.0), 1000.0, "Hz", "").fixed(),
            ParamDef::linear("left", (0.0, 1e6), 1.0, "", ""),
            ParamDef::linear("right", (0.0, 1e6), 1.0, "", ""),
        ],
        channels: |_| 2,
        make: |s| {
            Box::new(Source {
                kind: s.choice("kind"),
                rate: s.rate,
                random: s.song_random,
            })
        },
        ..ModuleDef::blank()
    }
}

/// The source for a second and a half, through a `multiband` if there is one.
fn patch(source: Value, multiband: Option<Value>) -> Value {
    let mut p = json!({
        "instrument": {
            "voice_nodes": [{"id": "src", "type": "source", "params": source}],
            "voice_out": "src", "guard": "off", "oversample": 1
        },
        "performance": {"bars": 1, "bpm": 120, "loop": false,
            "notes": [{"bar": 0, "beat": 0, "length_beats": 3, "note": "A3"}]}
    });
    if let Some(params) = multiband {
        p["instrument"]["shared_nodes"] = json!([{"id": "mb", "type": "multiband", "inputs": {"in": "voices"}, "params": params}]);
        p["instrument"]["out"] = json!("mb");
    }
    p
}

fn render(p: &Value, o: &Options) -> Rendered {
    let mut r = Registry::standard();
    r.register(source()).unwrap();
    let p = Patch::from_json(p).unwrap();
    let plan = p.plan(&r).unwrap_or_else(|e| panic!("{e}"));
    plan.render(o).unwrap_or_else(|e| panic!("{e}"))
}

fn sound(p: &Value) -> Rendered {
    render(p, &Options::default())
}

fn db(x: f64) -> f64 {
    20.0 * x.log10()
}

fn level(db: f64) -> f64 {
    10f64.powf(db / 20.0)
}

fn peak(x: &[f32]) -> f64 {
    x.iter().fold(0.0, |a, x| a.max(f64::from(x.abs())))
}

fn apart(a: &Rendered, b: &Rendered) -> f64 {
    assert_eq!(a.left.len(), b.left.len());
    let sides = [(&a.left, &b.left), (&a.right, &b.right)];
    let each = sides.iter().flat_map(|(a, b)| a.iter().zip(*b));
    each.fold(0.0, |m, (a, b)| m.max(f64::from((a - b).abs())))
}

fn with(mut a: Value, b: Value) -> Value {
    for (k, v) in b.as_object().unwrap() {
        a[k] = v.clone();
    }
    a
}

/// Crossovers and a tone that lies in one band alone, over 70 dB down in the
/// others, and how long the band takes against `time_ms`.
const ALONE: [(&str, f64, f64, f64, f64); 3] = [
    ("low", 1000.0, 16_000.0, 50.0, 2.0),
    ("mid", 40.0, 16_000.0, 800.0, 1.0),
    ("high", 40.0, 1000.0, 9000.0, 0.5),
];

/// The gain at the peaks of a tone, as (sample, dB): against the same bands
/// at rest, so that the phase of the crossovers falls out.
fn gains(source: Value, cross: Value, params: Value, automation: Value) -> Vec<(usize, f64)> {
    let run = |params: Value| {
        let mut p = patch(source.clone(), Some(with(cross.clone(), params)));
        p["performance"]["automation"] = automation.clone();
        sound(&p).left
    };
    let (moved, still) = (run(params), run(json!({"up": 0, "down": 0})));
    (1..still.len() - 1)
        .filter(|i| {
            let [a, b, c] = [still[i - 1], still[*i], still[i + 1]].map(f32::abs);
            b > a && b >= c && b > 0.0
        })
        .map(|i| (i, db(f64::from(moved[i] / still[i]))))
        .collect()
}

#[test]
fn the_bands_add_up_flat_and_turn_the_phase_as_two_allpasses() {
    const N: usize = 1 << 16;
    let spectrum = |p: &Value, rate: u32| {
        let options = Options {
            rate,
            ..Options::default()
        };
        let x = render(p, &options).left;
        let mut re: Vec<f64> = x.iter().map(|x| f64::from(*x)).collect();
        re.resize(N, 0.0);
        let mut im = vec![0.0; N];
        fft(&mut re, &mut im, false);
        (re, im)
    };
    let (mut ripple, mut turned) = (0.0f64, 0.0f64);
    for rate in [22_050, 44_100, 48_000, 96_000] {
        for over in [1, 2, 4] {
            for (low, high) in [(120.0, 2500.0), (40.0, 16_000.0), (1000.0, 1000.0)] {
                let rest = json!({"up": 0, "down": 0, "low_hz": low, "high_hz": high});
                let [a, b] = [Some(rest), None].map(|m| {
                    let mut p = patch(json!({"kind": "impulse"}), m);
                    p["performance"]["notes"][0]["beat"] = json!(0.5);
                    p["performance"]["beats"] = json!(2);
                    p["performance"].as_object_mut().unwrap().remove("bars");
                    p["performance"]["notes"][0]["length_beats"] = json!(1);
                    p["instrument"]["oversample"] = json!(over);
                    spectrum(&p, rate)
                });
                let engine = f64::from(rate * over);
                let warp = |hz: f64| (PI * (hz / engine).min(0.49)).tan();
                let bin = f64::from(rate) / N as f64;
                for k in
                    (20.0 / bin) as usize..(20_000f64.min(0.45 * f64::from(rate)) / bin) as usize
                {
                    let d = b.0[k].powi(2) + b.1[k].powi(2);
                    let re = (a.0[k] * b.0[k] + a.1[k] * b.1[k]) / d;
                    let im = (a.1[k] * b.0[k] - a.0[k] * b.1[k]) / d;
                    ripple = ripple.max(db(re.hypot(im)).abs());
                    // An allpass (1 - √2 s + s²) / (1 + √2 s + s²) for each.
                    let phase: f64 = [low, high]
                        .map(|c| {
                            let w = warp(k as f64 * bin) / warp(c);
                            -2.0 * (SQRT_2 * w).atan2(1.0 - w * w)
                        })
                        .iter()
                        .sum();
                    let off = im.atan2(re) - phase;
                    turned = turned.max((off - (off / TAU).round() * TAU).abs());
                }
            }
        }
    }
    println!("ripple {ripple:.6} dB, phase off the model {turned:.6} rad");
    assert!(ripple < 0.01 && turned < 0.01, "{ripple} {turned}");
}

#[test]
fn an_amount_of_0_passes_the_input() {
    for right in [0.3, 1.0] {
        let src = json!({"kind": "noise", "left": 0.3, "right": right});
        let plain = sound(&patch(src.clone(), None));
        let loud = json!({"amount": 0, "up": 1, "down": 1, "low_db": 24, "high_db": -24});
        let same = sound(&patch(src.clone(), Some(loud.clone())));
        assert!(plain.left == same.left && plain.right == same.right);
        // Where it moves, 0 leaves the phase of the crossovers and no more.
        let mut p = patch(src.clone(), Some(loud));
        p["performance"]["automation"] = json!([{"target": "mb.amount", "smooth_ms": 0,
            "points": [{"beat": 0, "value": 0, "curve": "hold"}, {"beat": 2, "value": 1}]}]);
        let moving = sound(&p);
        let rest = sound(&patch(src, Some(json!({"up": 0, "down": 0}))));
        let cut = |r: &Rendered| r.left[..47_000].to_vec();
        let off = cut(&moving)
            .iter()
            .zip(cut(&rest))
            .fold(0.0, |m, (a, b)| f32::max(m, (a - b).abs()));
        assert!(off < 1e-7, "{off}");
        assert!(apart(&moving, &rest) > 0.01);
    }
}

#[test]
fn each_band_follows_its_curve() {
    // The level in, and the gain worked out by hand for a level of -24 dB.
    let half = json!({"up": 0.5, "down": 0.5});
    let raise = json!({"up": 1, "down": 0, "up_limit_db": 30});
    let press = json!({"up": 0, "down": 1});
    let mut worst = 0.0f64;
    for (band, low, high, hz, _) in ALONE {
        for (params, input, gain) in [
            (&half, 0.0, -12.0),
            (&half, -12.0, -6.0),
            (&half, -24.0, 0.0),
            (&half, -40.0, 8.0),
            (&half, -70.0, 18.0),
            (&raise, -6.0, 0.0),
            // In the knee: 3² / 12.
            (&raise, -24.0, 0.75),
            (&raise, -50.0, 26.0),
            (&raise, -58.0, 30.0),
            (&raise, -75.0, 15.0),
            (&raise, -95.0, 0.0),
            (&press, -4.0, -20.0),
            (&press, -24.0, -0.75),
            (&press, -40.0, 0.0),
        ] {
            let a = level(input);
            let all = gains(
                json!({"hz": hz, "left": a, "right": a}),
                json!({"low_hz": low, "high_hz": high, "time_ms": 200}),
                params.clone(),
                json!([]),
            );
            let late: Vec<f64> = (all.iter())
                .filter(|(i, _)| (60_000..70_000).contains(i))
                .map(|g| g.1)
                .collect();
            assert!(late.len() > 10);
            let mean = late.iter().sum::<f64>() / late.len() as f64;
            worst = worst.max((mean - gain).abs());
            assert!(
                (mean - gain).abs() < 0.3,
                "{band} at {input} dB, {params}: {mean:.2} dB, not {gain}"
            );
        }
    }
    println!("off the curve by at most {worst:.3} dB");
}

#[test]
fn the_level_of_a_band_moves_that_band_alone() {
    for (k, hz) in [(0, 15.0), (1, 550.0), (2, 12_000.0)] {
        for (n, id) in ["low_db", "mid_db", "high_db"].iter().enumerate() {
            let src = json!({"hz": hz, "left": 0.1, "right": 0.1});
            let mut params = json!({"up": 0, "down": 0});
            let rest = sound(&patch(src.clone(), Some(params.clone())));
            params[id] = json!(-12);
            let o = sound(&patch(src, Some(params)));
            let part = 24_000..60_000;
            let moved = rms_db(&o.left[part.clone()]) - rms_db(&rest.left[part]);
            let want = if k == n { -12.0 } else { 0.0 };
            assert!((moved - want).abs() < 0.2, "{id} at {hz} Hz: {moved:.2} dB");
        }
    }
}

#[test]
fn each_band_takes_hold_and_lets_go_in_its_time() {
    for time in [40.0, 100.0] {
        for (band, low, high, hz, pace) in ALONE {
            // From -44 to -10 dBFS and back; 14 dB over the level.
            let points = json!([{"beat": 0, "value": level(-44.0), "curve": "hold"},
                {"beat": 1, "value": level(-10.0), "curve": "hold"}, {"beat": 2, "value": level(-44.0)}]);
            let lane = |t: &str| json!({"target": t, "smooth_ms": 0, "points": points});
            let all = gains(
                json!({"hz": hz}),
                json!({"low_hz": low, "high_hz": high, "time_ms": time}),
                json!({"up": 0, "down": 1}),
                json!([lane("src.left"), lane("src.right")]),
            );
            let at = |ms: f64, from: usize| {
                let i = from as f64 + 48.0 * ms;
                let k = all.partition_point(|g| (g.0 as f64) < i).max(1);
                let ((a, x), (b, y)) = (all[k - 1], all[k]);
                x + (y - x) * (i - a as f64) / (b - a) as f64
            };
            // One pole down in a tenth of the time; then the peak falls
            // 8.686 dB in each time, and the pole follows it.
            let (fast, slow) = (0.1 * pace * time, pace * time);
            let cycle = 1000.0 / hz;
            for n in [1.0, 2.0] {
                let ms = n * fast;
                // The tone's first peak comes within half a cycle, and the
                // crossover rings a little when the tone jumps.
                let model = |ms: f64| -14.0 * (1.0 - (-ms.max(0.0) / fast).exp());
                let got = at(ms, 24_000);
                let (most, least) = (model(ms - 0.5 * cycle) + 0.6, model(ms) - 1.0);
                assert!(
                    (least..most).contains(&got),
                    "{band}, {time} ms: {got:.2} dB after {ms} ms, not {least:.2} to {most:.2}"
                );
            }
            for n in [0.5, 1.0] {
                let ms = n * slow;
                let model = -14.0 + 8.686 * (n - 0.1 * (1.0 - (-10.0 * n).exp()));
                let got = at(ms, 48_000);
                let lag = 8.686 * 0.5 * cycle / slow;
                assert!(
                    (model - lag - 0.3..model + 0.6).contains(&got),
                    "{band}, {time} ms: {got:.2} dB {ms} ms after, not {model:.2}"
                );
            }
        }
    }
}

#[test]
fn both_sides_move_together() {
    let run = |params: Value| {
        sound(&patch(
            json!({"kind": "noise", "left": 0.7, "right": 0.02}),
            Some(params),
        ))
    };
    let o = run(json!({"up": 1, "down": 1}));
    let sides = o.left.iter().zip(&o.right);
    let off = sides.fold(0.0, |m, (l, r)| f32::max(m, (l * 0.02 / 0.7 - r).abs()));
    assert!(peak(&o.right) > 1e-4 && off < 1e-7, "{off}");
    // The louder side leads, whichever it is.
    let swapped = sound(&patch(
        json!({"kind": "noise", "left": 0.02, "right": 0.7}),
        Some(json!({"up": 1, "down": 1})),
    ));
    assert!(o.left == swapped.right && o.right == swapped.left);
}

#[test]
fn silence_stays_silent_and_a_tail_dies() {
    let all = json!({"up": 1, "down": 1, "up_limit_db": 36, "level_db": 0});
    let mut p = patch(json!({"kind": "noise"}), Some(all.clone()));
    p["performance"]["notes"][0]["length_beats"] = json!(1);
    let o = sound(&p);
    assert!(peak(&o.left[..24_000]) > 0.1);
    let rest = peak(&o.left[36_000..]);
    assert!(rest < 1e-15, "{rest}");
    // A tail that falls 60 dB in a second, below what is raised.
    let mut p = patch(json!({"hz": 800}), Some(with(all, json!({"time_ms": 10}))));
    let fall: Vec<Value> = (0..=60)
        .map(|k| json!({"beat": f64::from(k) / 20.0, "value": level(-40.0 - f64::from(k))}))
        .collect();
    p["performance"]["automation"] =
        json!([{"target": "src.left", "points": fall}, {"target": "src.right", "points": fall}]);
    let x = sound(&p).left;
    let levels: Vec<f64> = (0..14)
        .map(|k| db(peak(&x[2400 + 4800 * k..][..4800])))
        .collect();
    println!("tail: {levels:.1?}");
    assert!(levels.windows(2).all(|l| l[1] < l[0] + 0.5), "{levels:?}");
    assert!(levels[13] < -90.0);
}

/// The loudest there is over 3 kHz, in dBFS, once the filter has settled.
fn highs(x: &[f32]) -> f64 {
    let (mut s, mut y) = ([0.0; 4], 0.0f64);
    let a = 1.0 - (-TAU * 3000.0 / 48_000.0).exp();
    for (i, x) in x.iter().enumerate() {
        let mut v = f64::from(*x);
        for s in &mut s {
            *s += (v - *s) * a;
            v -= *s;
        }
        if i > 2000 {
            y = y.max(v.abs());
        }
    }
    db(y.max(1e-12))
}

#[test]
fn a_jump_of_a_parameter_does_not_click() {
    let src = json!({"hz": 100, "left": 0.05, "right": 0.05});
    let jump = |p: &mut Value, target: &str, a: f64, b: f64| {
        p["performance"]["automation"] = json!([{"target": target,
            "points": [{"beat": 0, "value": a, "curve": "hold"}, {"beat": 1.013, "value": b, "curve": "hold"},
                {"beat": 2.021, "value": a}]}]);
        highs(&sound(p).left[..70_000])
    };
    // An amp that jumps as far as the level of a band, after bands at rest.
    let rest = json!({"up": 0, "down": 0});
    let mut p = patch(src.clone(), Some(rest.clone()));
    let node = json!({"id": "amp", "type": "amp", "inputs": {"in": "mb"}});
    let nodes = p["instrument"]["shared_nodes"].as_array_mut();
    nodes.unwrap().push(node);
    p["instrument"]["out"] = json!("amp");
    let amp = jump(&mut p, "amp.level_db", -24.0, 24.0);
    println!("amp: {amp:.1} dBFS over 3 kHz");
    let r = Registry::standard();
    let mut tried = 0;
    for d in &r.get("multiband").unwrap().params {
        let Holds::Number { min, max, .. } = d.holds else {
            panic!("{} is no number", d.id)
        };
        if d.moves == autosynth::registry::Moves::Fixed {
            continue;
        }
        tried += 1;
        let mut p = patch(
            src.clone(),
            Some(if ["low_db", "mid_db", "high_db"].contains(&d.id) {
                rest.clone()
            } else {
                // The tone lies at -26 dBFS: well over it, or well under.
                let level = if d.id == "down" { -50 } else { -8 };
                json!({"up": 1, "down": 1, "level_db": level})
            }),
        );
        let y = jump(&mut p, &format!("mb.{}", d.id), min, max);
        println!("{}: {y:.1}", d.id);
        assert!(y < amp + 1.0, "{}: {y:.1} against {amp:.1}", d.id);
    }
    assert_eq!(tried, 9);
}

#[test]
fn a_part_is_the_same_part_of_the_whole() {
    for looped in [false, true] {
        for over in [1, 4] {
            for time in [10, 500] {
                let params = json!({"up": 1, "down": 1, "up_limit_db": 36, "time_ms": time});
                let mut p = patch(json!({"kind": "noise"}), Some(params));
                p["instrument"]["oversample"] = json!(over);
                p["performance"]["loop"] = json!(looped);
                p["performance"]["bars"] = json!(2);
                p["performance"]["notes"][0]["length_beats"] = json!(8);
                // Loud, then so quiet that the peak is heard for long.
                let points =
                    json!([{"beat": 0, "value": 3, "curve": "hold"}, {"beat": 1, "value": 0.0001}]);
                p["performance"]["automation"] = json!([{"target": "src.left", "points": points}, {"target": "src.right", "points": points}]);
                let whole = sound(&p);
                for (from, len) in [(0.0, 1.0), (1.0, 2.0), (6.5, 1.0)] {
                    let part = render(
                        &p,
                        &Options {
                            window: Some((from, len)),
                            ..Options::default()
                        },
                    );
                    let at = (from * 24_000.0) as usize;
                    let to = at + part.left.len();
                    let off = (part.left.iter().zip(&whole.left[at..to]))
                        .chain(part.right.iter().zip(&whole.right[at..to]))
                        .fold(0.0, |m, (a, b)| f32::max(m, (a - b).abs()));
                    assert!(
                        off < 1e-6 && peak(&part.left) > 1e-5,
                        "loop {looped}, {over} times, {time} ms, from {from}: {off}"
                    );
                }
            }
        }
    }
}

#[test]
fn extreme_input_stays_finite() {
    let r = Registry::standard();
    let params = &r.get("multiband").unwrap().params;
    for rate in [22_050, 96_000] {
        for over in [1, 4] {
            for high in [false, true] {
                let mut all = json!({});
                for d in params {
                    let Holds::Number { min, max, .. } = d.holds else {
                        continue;
                    };
                    all[d.id] = json!(if high { max } else { min });
                }
                all["amount"] = json!(1);
                all["up"] = json!(1);
                all["down"] = json!(1);
                for kind in ["noise", "impulse", "sine"] {
                    let mut p = patch(json!({"kind": kind, "hz": 0.1}), Some(all.clone()));
                    p["instrument"]["oversample"] = json!(over);
                    // From silence to 120 dB over full scale and back.
                    let points = json!([{"beat": 0, "value": 1e6, "curve": "hold"}, {"beat": 0.5, "value": 0, "curve": "hold"},
                        {"beat": 1, "value": 1e6, "curve": "hold"}, {"beat": 2, "value": 1e-12}]);
                    p["performance"]["automation"] = json!([{"target": "src.left", "smooth_ms": 0, "points": points},
                        {"target": "src.right", "smooth_ms": 0, "points": points}]);
                    let options = Options {
                        rate,
                        ..Options::default()
                    };
                    let o = render(&p, &options);
                    let sides = o.left.iter().chain(&o.right);
                    assert!(
                        sides.clone().all(|x| x.is_finite()),
                        "{kind}, {over} times {rate}, high {high}"
                    );
                    assert!(peak(&o.left) > 0.1 && peak(&o.left) < 1e8);
                }
            }
        }
    }
}
