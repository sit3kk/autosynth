//! The limiter, and the delay of its look-ahead taken out of the file.
mod common;
use autosynth::registry::{Io, Module, ModuleDef, PortDef, Scope};
use autosynth::variant::Patch;
use autosynth::{Options, Registry};
use common::*;
use serde_json::{json, Value};
use std::collections::VecDeque;

/// A tone after the voices through `nodes`; the last is heard. Its peak is
/// `level_db` over full scale.
fn after(osc: Value, note: &str, level_db: f64, nodes: Value) -> Value {
    let mut p = tone(
        osc,
        json!([{"bar": 0, "beat": 0, "length_beats": 3.5, "note": note}]),
    );
    let i = &mut p["instrument"];
    i["guard"] = json!("off");
    i["voice_nodes"][2]["params"]["level_db"] = json!(level_db);
    i["out"] = nodes.as_array().unwrap().last().unwrap()["id"].clone();
    i["shared_nodes"] = nodes;
    p
}

fn limiter(input: Value, params: Value) -> Value {
    json!({"id": "lim", "type": "limiter", "inputs": {"in": input}, "params": params})
}

fn peak(x: &[f32]) -> f64 {
    x.iter().fold(0.0, |a, x| a.max(f64::from(x.abs())))
}

fn db(x: f64) -> f64 {
    20.0 * x.log10()
}

/// The peak of the curve through the samples, at 16 points a sample.
fn true_peak(x: &[f32]) -> f64 {
    const N: usize = 1 << 15;
    let mut top = peak(x);
    for from in (0..x.len()).step_by(N / 2) {
        let mut re = vec![0.0; 16 * N];
        let mut im = vec![0.0; 16 * N];
        for (i, x) in x[from..x.len().min(from + N)].iter().enumerate() {
            let edge = i.min(N - i) as f64 / (N / 8) as f64;
            let w = 0.5 - 0.5 * (std::f64::consts::PI * edge.min(1.0)).cos();
            re[i] = f64::from(*x) * w;
        }
        let mut spectrum = (re[..N].to_vec(), im[..N].to_vec());
        autosynth::dsp::fft(&mut spectrum.0, &mut spectrum.1, false);
        re.fill(0.0);
        for k in 0..N {
            let to = if k < N / 2 { k } else { k + 15 * N };
            (re[to], im[to]) = (spectrum.0[k] / N as f64, spectrum.1[k] / N as f64);
        }
        autosynth::dsp::fft(&mut re, &mut im, true);
        top = re.iter().fold(top, |a, x| a.max(x.abs()));
    }
    top
}

fn apart(a: &[f32], b: &[f32]) -> f32 {
    assert_eq!(a.len(), b.len());
    a.iter()
        .zip(b)
        .fold(0.0, |m, (a, b)| f32::max(m, (a - b).abs()))
}

#[test]
fn the_ceiling_holds_at_every_oversample_and_rate() {
    let wide = json!({"wave": "saw", "unison": 7, "detune_cents": 20, "spread": 1});
    let (mut tones, mut noise) = (f64::MIN, f64::MIN);
    for (osc, note) in [
        (json!({"wave": "sine"}), "B1"),
        (wide, "A3"),
        (json!({"wave": "pulse", "width": 0.1}), "E6"),
        (json!({"wave": "pulse"}), "A7"),
        (json!({"noise": true}), "A3"),
    ] {
        for over in [1, 2, 4] {
            for rate in [22_050, 48_000] {
                for ahead in [3, 10] {
                    let params = json!({"gain_db": 18, "ceiling_db": -1, "release_ms": 5, "lookahead_ms": ahead});
                    let mut p = after(
                        osc.clone(),
                        note,
                        0.0,
                        json!([limiter(json!("voices"), params)]),
                    );
                    let white = osc["noise"] == true;
                    if white {
                        p["instrument"]["voice_nodes"][0] = json!({"id": "osc", "type": "noise"});
                    }
                    p["instrument"]["oversample"] = json!(over);
                    p["performance"]["bpm"] = json!(240);
                    let options = Options {
                        rate,
                        ..Options::default()
                    };
                    let o = render_with(&p, &options);
                    let top = db(peak(&o.left).max(peak(&o.right))) + 1.0;
                    let what = format!("{osc} {note}, {over} times {rate}, {ahead} ms");
                    assert!(top <= 0.0, "{what}: {top:+.4} dB");
                    // Noise without oversampling peaks between the samples.
                    assert!(top > -0.05 || white && over == 1, "{what}: {top:+.4} dB");
                    let curve = db(true_peak(&o.left)) + 1.0;
                    let most = if white { &mut noise } else { &mut tones };
                    *most = most.max(curve);
                }
            }
        }
    }
    println!("between the samples: tones {tones:+.3} dB, noise {noise:+.3} dB");
    assert!(tones < 0.35 && noise < 1.2, "{tones} {noise}");
}

#[test]
fn a_low_sine_stays_clean() {
    for (hz, release, ahead, most) in [
        (60.0, 200, 3, 0.3),
        (60.0, 200, 5, 0.05),
        (60.0, 100, 5, 0.1),
        (40.0, 100, 5, 0.5),
        (30.0, 100, 5, 1.2),
        (30.0, 100, 10, 0.4),
        (30.0, 400, 5, 0.4),
    ] {
        let params = json!({"ceiling_db": -6, "release_ms": release, "lookahead_ms": ahead});
        let osc = json!({"wave": "sine", "fixed_hz": hz});
        let mut p = after(osc, "A2", 0.0, json!([limiter(json!("voices"), params)]));
        p["performance"]["bars"] = json!(2);
        p["performance"]["notes"][0]["length_beats"] = json!(8);
        let x = &render(&p).left[96_000..144_000];
        let power = |k: u32| 10f64.powf(at_hz(x, 48_000, hz * f64::from(k)) / 10.0);
        let thd = 100.0 * ((2..200).map(power).sum::<f64>() / power(1)).sqrt();
        let what = format!("{hz} Hz, release {release} ms, {ahead} ms ahead: {thd:.3} %");
        println!("{what}");
        assert!((db(peak(x)) + 6.0).abs() < 0.05);
        assert!(thd < most, "{what}");
    }
}

#[test]
fn both_sides_are_turned_down_together() {
    let osc = json!({"wave": "saw", "unison": 5, "spread": 1, "detune_cents": 15});
    let sound = |gain: f64| {
        let params = json!({"gain_db": gain, "ceiling_db": 0});
        let mut p = after(
            osc.clone(),
            "A3",
            -24.0,
            json!([limiter(json!("voices"), params)]),
        );
        // The filter down to the output rate hears a gain that moves.
        p["instrument"]["oversample"] = json!(1);
        render(&p)
    };
    let (free, held) = (sound(0.0), sound(36.0));
    let mut most = 0.0f64;
    for i in 0..free.left.len() {
        let [l, r, a, b] =
            [free.left[i], free.right[i], held.left[i], held.right[i]].map(f64::from);
        most = most.max((a * r - b * l).abs());
    }
    assert!(peak(&held.left) > 4.0 * peak(&free.left));
    assert!(most < 1e-6, "{most}");
}

/// The loudest there is over 3 kHz, in dBFS, once the filter has settled.
fn highs(x: &[f32]) -> f64 {
    let (mut s, mut y) = ([0.0; 4], 0.0f64);
    let a = 1.0 - (-std::f64::consts::TAU * 3000.0 / 48_000.0).exp();
    for (i, x) in x.iter().enumerate() {
        let mut v = f64::from(*x);
        for s in &mut s {
            *s += (v - *s) * a;
            v -= *s;
        }
        if i > 1000 {
            y = y.max(v.abs());
        }
    }
    db(y.max(1e-12))
}

#[test]
fn a_jump_of_the_level_does_not_click() {
    // A sine of 100 Hz that jumps up 18 dB where it crosses zero.
    let jump = |ceiling: f64| {
        let mut p = after(
            json!({"wave": "sine", "fixed_hz": 100}),
            "A2",
            0.0,
            json!([
                {"id": "step", "type": "amp", "inputs": {"in": "voices"}, "params": {"level_db": -18}},
                limiter(json!("step"), json!({"ceiling_db": ceiling, "release_ms": 5}))
            ]),
        );
        p["performance"]["automation"] = json!([{"target": "step.level_db", "smooth_ms": 0,
            "points": [{"beat": 0, "value": -18, "curve": "hold"}, {"beat": 1, "value": 0, "curve": "hold"},
                {"beat": 2, "value": -18}]}]);
        render(&p).left
    };
    let (free, held) = (jump(0.0), jump(-12.0));
    let part = 20_000..60_000;
    let (before, now) = (highs(&free[part.clone()]), highs(&held[part.clone()]));
    println!("over 3 kHz: {before:.1} dBFS without, {now:.1} with");
    assert!((db(peak(&held[part])) + 12.0).abs() < 0.05);
    assert!(now < before - 10.0, "{now} against {before}");
}

#[test]
fn the_gain_has_no_corners() {
    let sound = |ceiling: f64| {
        let mut p = after(
            json!({"wave": "pulse", "fixed_hz": 100}),
            "A2",
            0.0,
            json!([
                {"id": "step", "type": "amp", "inputs": {"in": "voices"}},
                limiter(json!("step"), json!({"ceiling_db": ceiling}))
            ]),
        );
        p["instrument"]["oversample"] = json!(1);
        p["performance"]["gain_db"] = json!(-24);
        p["performance"]["automation"] = json!([{"target": "step.level_db", "smooth_ms": 0,
            "points": [{"beat": 0, "value": -18, "curve": "hold"}, {"beat": 1, "value": 0}]}]);
        render(&p).left
    };
    let (with, without) = (sound(-15.0), sound(0.0));
    let gain: Vec<f64> = (12_000..30_000)
        .map(|i| f64::from(with[i]) / f64::from(without[i]))
        .collect();
    let low = 0.02 * peak(&without);
    let bend = (1..gain.len() - 1)
        .filter(|i| (0..3).all(|k| f64::from(without[12_000 + i + k - 1].abs()) > low))
        .map(|i| (gain[i - 1] - 2.0 * gain[i] + gain[i + 1]).abs())
        .fold(0.0, f64::max);
    assert!(bend < 2e-4, "{bend}");
}

#[test]
fn the_sound_starts_on_time_beside_and_after_a_limiter() {
    // One that has nothing to do, in every place, against none.
    let idle = |id: &str, input: Value| {
        let mut n = limiter(input, json!({"ceiling_db": 0, "lookahead_ms": 7}));
        n["id"] = json!(id);
        n
    };
    let duck = |input: Value| json!({"id": "duck", "type": "duck", "inputs": {"in": input}, "params": {"depth_db": 24}});
    let echo = |input: Value| json!({"id": "echo", "type": "chorus", "inputs": {"in": input}});
    let sum = |id: &str, input: Value| json!({"id": id, "type": "amp", "inputs": {"in": input}, "params": {"level_db": -6}});
    let voices = json!("voices");
    for looped in [false, true] {
        for over in [1, 2] {
            let sound = |nodes: Value| {
                let mut p = after(json!({"wave": "saw"}), "A3", -18.0, nodes);
                p["instrument"]["oversample"] = json!(over);
                p["performance"]["loop"] = json!(looped);
                p["performance"]["automation"] = json!([{"target": "out.level_db", "smooth_ms": 0,
                    "points": [{"beat": 0, "value": -6, "curve": "hold"}, {"beat": 1.3, "value": -30, "curve": "hold"}, {"beat": 2.1, "value": -6}]}]);
                render(&p)
            };
            let same = |what: &str, with: Value, without: Value| {
                let (a, b) = (sound(with), sound(without));
                let off = apart(&a.left, &b.left).max(apart(&a.right, &b.right));
                assert!(peak(&b.left) > 0.02);
                assert!(
                    off < 1e-6,
                    "{what}, loop {looped}, oversample {over}: {off}"
                );
            };
            same(
                "alone",
                json!([idle("a", voices.clone()), sum("out", json!("a"))]),
                json!([sum("out", voices.clone())]),
            );
            same(
                "before a duck and an lfo",
                json!([
                    idle("a", voices.clone()),
                    duck(json!("a")),
                    echo(json!("duck")),
                    sum("out", json!("echo"))
                ]),
                json!([
                    duck(voices.clone()),
                    echo(json!("duck")),
                    sum("out", json!("echo"))
                ]),
            );
            same(
                "beside a dry path and a shorter one",
                json!([
                    idle("a", voices.clone()),
                    idle("b", json!("a")),
                    duck(voices.clone()),
                    sum("out", json!(["b", "a", "voices", "duck"]))
                ]),
                json!([
                    duck(voices.clone()),
                    sum("out", json!(["voices", "voices", "voices", "duck"]))
                ]),
            );
        }
    }
}

#[test]
fn a_part_with_a_limiter_is_the_same_part_of_the_whole() {
    for looped in [false, true] {
        for over in [1, 4] {
            for release in [30, 1000] {
                let params = json!({"gain_db": 12, "release_ms": release});
                let mut p = after(
                    json!({"wave": "saw", "unison": 3, "spread": 1}),
                    "A2",
                    0.0,
                    json!([limiter(json!("voices"), params), {"id": "out", "type": "amp",
                        "inputs": {"in": ["lim", {"from": "voices", "gain_db": -12}]}}]),
                );
                p["instrument"]["oversample"] = json!(over);
                p["performance"]["loop"] = json!(looped);
                p["performance"]["notes"] = json!([
                    {"bar": 0, "beat": 0, "length_beats": 0.5, "note": "A2"},
                    {"bar": 0, "beat": 2.5, "length_beats": 1, "note": "C3", "velocity": 0.3}
                ]);
                let whole = render(&p);
                // The last ends just before a note, which is seen coming.
                for (from, len) in [(0.0, 1.0), (1.0, 2.0), (2.0, 0.5)] {
                    let options = Options {
                        window: Some((from, len)),
                        ..Options::default()
                    };
                    let part = render_with(&p, &options);
                    let at = (from * 24_000.0) as usize;
                    let to = at + part.left.len();
                    let off = apart(&part.left, &whole.left[at..to])
                        .max(apart(&part.right, &whole.right[at..to]));
                    assert!(
                        off < 1e-6,
                        "loop {looped}, {over} times, {release} ms, from {from}: {off}"
                    );
                }
            }
        }
    }
}

/// A module without a sound of its own that is late by 86.4 frames at 88.2 kHz.
fn late() -> ModuleDef {
    struct Late(VecDeque<f64>);
    impl Module for Late {
        fn run(&mut self, io: &mut Io) {
            for i in 0..io.n {
                self.0.push_back(io.ports[0].l[i]);
                io.out.l[i] = self.0.pop_front().unwrap();
            }
        }
    }
    ModuleDef {
        id: "late",
        scope: Scope::Shared,
        inputs: vec![PortDef::audio("in", "")],
        latency: |_| 0.00098,
        make: |s| Box::new(Late(vec![0.0; s.latency].into())),
        ..ModuleDef::blank()
    }
}

#[test]
fn a_module_of_ones_own_that_is_late_is_made_up_for() {
    let mut r = Registry::standard();
    r.register(late()).unwrap();
    let sound = |nodes: Value| {
        let mut p = after(json!({"wave": "saw"}), "A3", -18.0, nodes);
        // A jump that is read every four frames.
        p["performance"]["automation"] = json!([{"target": "out.level_db", "smooth_ms": 0,
            "points": [{"beat": 0, "value": -6, "curve": "hold"}, {"beat": 1.3, "value": -40}]}]);
        let o = Options {
            rate: 44_100,
            ..Options::default()
        };
        let p = Patch::from_json(&p).unwrap();
        p.plan(&r).unwrap().render(&o).unwrap().left
    };
    let out = |input: Value| json!({"id": "out", "type": "amp", "inputs": {"in": input}});
    let x = json!({"id": "x", "type": "late", "inputs": {"in": "voices"}});
    let with = sound(json!([x, out(json!(["x", "voices"]))]));
    let without = sound(json!([out(json!(["voices", "voices"]))]));
    assert!(peak(&with) > 0.02);
    assert!(with == without, "{}", apart(&with, &without));
}

#[test]
fn a_part_long_after_a_peak_knows_its_release() {
    let params = json!({"gain_db": 12, "release_ms": 1000});
    let mut p = after(
        json!({"wave": "saw"}),
        "A2",
        0.0,
        json!([limiter(json!("voices"), params)]),
    );
    p["performance"]["bars"] = json!(4);
    p["performance"]["notes"] = json!([
        {"bar": 0, "beat": 0, "length_beats": 1, "note": "A2"},
        {"bar": 1, "beat": 0, "length_beats": 11, "note": "C3", "velocity": 0.1}
    ]);
    p["instrument"]["voice_nodes"][2]["params"]["level_db"] = json!(-40);
    p["instrument"]["modulation"] =
        json!([{"from": "note.velocity", "to": "vca.level_db", "amount": 40}]);
    let whole = render(&p).left;
    let options = Options {
        window: Some((10.0, 1.0)),
        ..Options::default()
    };
    let part = render_with(&p, &options).left;
    assert!(peak(&part) > 0.003);
    let off = apart(&part, &whole[240_000..240_000 + part.len()]);
    assert!(off < 1e-6, "{off}");
}

#[test]
fn the_gain_moves_as_smoothly_as_an_amp() {
    let sound = |node: Value, target: &str| {
        let mut p = after(json!({"wave": "saw"}), "A3", -30.0, json!([node]));
        p["performance"]["automation"] = json!([{"target": target,
            "points": [{"beat": 0, "value": 0}, {"beat": 1, "value": 12}, {"beat": 1.5, "value": 2}]}]);
        render(&p).left
    };
    let a = sound(
        limiter(json!("voices"), json!({"ceiling_db": 0})),
        "lim.gain_db",
    );
    let b = sound(
        json!({"id": "a", "type": "amp", "inputs": {"in": "voices"}}),
        "a.level_db",
    );
    assert!(peak(&b) > 0.05);
    assert!(apart(&a, &b) < 1e-6, "{}", apart(&a, &b));
}

#[test]
fn a_limiter_counts_in_the_cost() {
    for (spread, least) in [(0, 60.0), (1, 120.0)] {
        let osc = json!({"wave": "saw", "unison": 2, "spread": spread});
        let seconds = |nodes: Value| {
            let p = after(osc.clone(), "A3", 0.0, nodes);
            let c = render(&p).report.cost;
            (c.estimated_seconds, c.frames as f64)
        };
        let amp = |input: &str| json!({"id": "a", "type": "amp", "inputs": {"in": input}});
        let (with, frames) = seconds(json!([limiter(json!("voices"), json!({})), amp("lim")]));
        let (without, _) = seconds(json!([amp("voices")]));
        let over = 2.0;
        let each = (with - without) * 1e9 / (frames * over);
        assert!(each > least, "{each} ns a sample");
    }
}
