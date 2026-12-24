//! The phaser, against the analogue chain it stands for.
mod common;
use autosynth::dsp::random_at;
use autosynth::registry::{Io, Module, ModuleDef, ParamDef, Scope};
use autosynth::variant::Patch;
use autosynth::{Options, Registry, Rendered};
use common::{at_hz, first_over, rms_db};
use serde_json::{json, Value};
use std::f64::consts::{PI, TAU};

/// An impulse, a sine at 1 kHz or white noise.
fn source() -> ModuleDef {
    struct Source(usize, f64);
    impl Module for Source {
        fn run(&mut self, io: &mut Io) {
            for i in 0..io.n {
                let t = io.frame + i as i64;
                io.out.l[i] = match self.0 {
                    0 => f64::from(u8::from(t == 0)),
                    1 => (TAU * (1000.0 * t as f64 / self.1).fract()).sin(),
                    _ => random_at(7, t),
                };
            }
        }
    }
    ModuleDef {
        id: "source",
        scope: Scope::Voice,
        params: vec![ParamDef::choice(
            "kind",
            &["impulse", "sine", "noise"],
            "impulse",
            "",
        )],
        make: |s| Box::new(Source(s.choice("kind"), s.rate)),
        ..ModuleDef::blank()
    }
}

/// The source for two seconds, through a phaser.
fn patch(kind: &str, phaser: Value) -> Value {
    json!({
        "instrument": {
            "voice_nodes": [{"id": "src", "type": "source", "params": {"kind": kind}}],
            "voice_out": "src",
            "shared_nodes": [{"id": "ph", "type": "phaser", "inputs": {"in": "voices"}, "params": phaser}],
            "out": "ph", "guard": "off", "oversample": 1
        },
        "performance": {"bars": 2, "bpm": 120, "loop": false,
            "notes": [{"bar": 0, "beat": 0, "length_beats": 4, "note": "A4"}]}
    })
}

fn render(p: &Value, o: &Options) -> Rendered {
    let mut r = Registry::standard();
    r.register(source()).unwrap();
    Patch::from_json(p)
        .and_then(|p| p.plan(&r)?.render(o))
        .unwrap_or_else(|e| panic!("{e}"))
}

fn at_rate(rate: u32) -> Options {
    Options {
        rate,
        ..Options::default()
    }
}

/// The level of an impulse response at one frequency.
fn gain(x: &[f32], rate: u32, hz: f64) -> f64 {
    let (mut re, mut im) = (0.0, 0.0);
    for (i, x) in x.iter().enumerate() {
        let (s, c) = (TAU * hz * i as f64 / f64::from(rate)).sin_cos();
        re += f64::from(*x) * c;
        im += f64::from(*x) * s;
    }
    re.hypot(im)
}

/// The chain of `n` analogue all-passes with feedback `f`, half dry and half
/// wet, as loud as its input at its peaks.
fn chain(n: usize, center: f64, f: f64, hz: f64) -> f64 {
    let turn = -2.0 * n as f64 * (hz / center).atan();
    let (s, c) = turn.sin_cos();
    0.5 * (1.0 - f) * (1.0 + c).hypot(s) / (1.0 - f * c).hypot(f * s)
}

#[test]
fn its_notches_are_those_of_the_analogue_chain() {
    let (mut worst, mut off) = (0.0f64, 0.0f64);
    for rate in [22_050, 44_100, 48_000, 96_000] {
        for (stages, center) in [
            (4, 300.0),
            (4, 3000.0),
            (8, 1500.0),
            (12, 1000.0),
            (12, 9000.0),
        ] {
            for feedback in [0.0, 0.8] {
                let p = patch(
                    "impulse",
                    json!({"stages": stages.to_string(), "center_hz": center, "rate_hz": 0, "feedback": feedback}),
                );
                let x = render(&p, &at_rate(rate)).left;
                let x = &x[..(rate / 4) as usize];
                for k in 0..stages / 2 {
                    let hz = center * (PI * (2 * k + 1) as f64 / (2 * stages) as f64).tan();
                    if hz > 8000.0 {
                        continue;
                    }
                    let near = (-10..=10).map(|i| hz * (1.0 + 0.0005 * f64::from(i)));
                    let found = near
                        .min_by(|a, b| gain(x, rate, *a).total_cmp(&gain(x, rate, *b)))
                        .unwrap();
                    worst = worst.max((found / hz - 1.0).abs());
                    let deep = 20.0 * gain(x, rate, hz).log10();
                    assert!(
                        deep < -50.0,
                        "{rate} {stages} {center}: {hz:.0} Hz at {deep:.1} dB"
                    );
                }
                for i in 0..80 {
                    let hz = 50.0 * 1.066f64.powi(i);
                    let apart = gain(x, rate, hz) - chain(stages, center, feedback, hz);
                    if rate >= 44_100 && hz < 8000.0 {
                        off = off.max(apart.abs());
                    }
                }
            }
        }
    }
    println!(
        "notches off by up to {:.3} %, the curve by {off:.4}",
        100.0 * worst
    );
    assert!(worst < 0.001, "{worst}");
    assert!(off < 0.12, "{off}");
}

#[test]
fn it_holds_while_everything_jumps() {
    for stages in ["4", "12"] {
        let mut p = patch("noise", json!({"stages": stages, "feedback": 0.95}));
        let lanes = [
            ("rate_hz", 0.0, 10.0),
            ("center_hz", 20.0, 20_000.0),
            ("depth_oct", 0.0, 4.0),
            ("feedback", 0.0, 0.95),
            ("mix", 0.0, 1.0),
        ];
        let lanes = lanes.iter().enumerate().map(|(k, (id, lo, hi))| {
            let points: Vec<Value> = (0..200)
                .map(|i| {
                    let up = random_at(k as u64, i) > 0.0;
                    json!({"beat": 0.02 * i as f64, "value": if up { hi } else { lo }, "curve": "hold"})
                })
                .collect();
            json!({"target": format!("ph.{id}"), "points": points, "smooth_ms": 0})
        });
        p["performance"]["automation"] = lanes.collect();
        let x = render(&p, &at_rate(48_000)).left;
        let peak = x.iter().fold(0.0f32, |a, x| a.max(x.abs()));
        println!("{stages}: peak {peak}");
        assert!(peak.is_finite() && peak < 4.0, "{stages}: {peak}");
    }
}

/// Without feedback the sweep itself reaches no further than 2 kHz.
#[test]
fn the_fastest_sweep_leaves_no_steps() {
    for stages in ["4", "12"] {
        let p = patch(
            "sine",
            json!({"stages": stages, "rate_hz": 10, "depth_oct": 4, "center_hz": 1000, "feedback": 0}),
        );
        let x = render(&p, &at_rate(48_000)).left;
        let far = (100..1150)
            .map(|k| at_hz(&x[24_000..33_600], 48_000, 20.0 * f64::from(k)))
            .fold(-300.0, f64::max);
        println!("{stages}: {far:.1} dB");
        assert!(far < -100.0, "{stages}: {far}");
    }
}

#[test]
fn a_part_hears_the_sweep_where_the_whole_does() {
    for moves in [false, true] {
        for looped in [false, true] {
            let mut p = patch(
                "noise",
                json!({"stages": "12", "rate_hz": 1.3, "center_hz": 200, "feedback": 0.9, "spread": 0.25}),
            );
            p["performance"]["loop"] = json!(looped);
            p["performance"]["notes"][0]["length_beats"] = json!(8);
            if moves {
                p["performance"]["automation"] = json!([{"target": "ph.rate_hz",
                    "points": [{"beat": 0, "value": 0}, {"beat": 8, "value": 6}]}]);
            }
            let whole = render(&p, &at_rate(48_000));
            let part = render(
                &p,
                &Options {
                    window: Some((2.3, 4.0)),
                    ..at_rate(48_000)
                },
            );
            let from = 55_200;
            for (w, x) in [(&whole.left, &part.left), (&whole.right, &part.right)] {
                let pairs = w[from..].iter().zip(x);
                let apart = pairs.map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
                println!("{moves} {looped}: {apart}");
                assert!(apart < 1e-6, "{moves} {looped}: {apart}");
            }
        }
    }
}

#[test]
fn without_mix_nothing_changes() {
    let p = patch("noise", json!({"mix": 0, "feedback": 0.9, "rate_hz": 5}));
    let mut dry = p.clone();
    dry["instrument"]["out"] = json!("voices");
    dry["instrument"]["shared_nodes"] = json!([]);
    let (a, b) = (render(&p, &at_rate(48_000)), render(&dry, &at_rate(48_000)));
    let n = b.left.len().min(a.left.len());
    assert_eq!(a.left[..n], b.left[..n]);
    assert!(a.left[n..].iter().all(|x| *x == 0.0));
}

#[test]
fn it_rings_out_and_comes_to_rest() {
    let mut p = patch(
        "impulse",
        json!({"stages": "12", "center_hz": 200, "rate_hz": 0, "feedback": 0.95}),
    );
    let x = render(&p, &at_rate(48_000)).left;
    // The last second holds nothing that can be heard, the first does.
    let quiet = rms_db(&x[x.len() - 480..]) - rms_db(&x[..4800]);
    println!("{} samples, the end {quiet:.1} dB under the start", x.len());
    assert!(quiet < -60.0, "{quiet}");
    // Fast poles only: silence is reached within the render.
    p["instrument"]["shared_nodes"][0]["params"] =
        json!({"stages": "4", "center_hz": 2000, "rate_hz": 0, "feedback": 0.5});
    let x = render(&p, &at_rate(48_000)).left;
    assert!(x[48_000..].iter().all(|x| *x == 0.0));
}

#[test]
fn it_rings_as_long_in_a_voice_as_after_it() {
    let mut p = patch("noise", json!({}));
    let node = |input: &str| {
        json!({"id": "ph", "type": "phaser", "inputs": {"in": input},
        "params": {"stages": "12", "center_hz": 100, "rate_hz": 0, "feedback": 0.9}})
    };
    p["performance"]["notes"][0]["length_beats"] = json!(0.5);
    p["instrument"]["voice_nodes"] = json!([
        {"id": "src", "type": "source", "params": {"kind": "noise"}},
        {"id": "env", "type": "adsr", "params": {"release_ms": 5}},
        {"id": "vca", "type": "amp", "inputs": {"in": "src", "gain": "env"}}
    ]);
    p["instrument"]["voice_out"] = json!("vca");
    let mut inside = p.clone();
    p["instrument"]["shared_nodes"] = json!([node("voices")]);
    let nodes = inside["instrument"]["voice_nodes"].as_array_mut().unwrap();
    nodes.push(node("vca"));
    inside["instrument"]["voice_out"] = json!("ph");
    inside["instrument"]["shared_nodes"] = json!([]);
    inside["instrument"]["out"] = json!("voices");
    let (a, b) = (
        render(&p, &at_rate(48_000)),
        render(&inside, &at_rate(48_000)),
    );
    let loud = rms_db(&a.left[..12_000]);
    // Until it is 60 dB down; the end of the note itself is left out.
    let parts = a.left[14_400..]
        .chunks(4800)
        .zip(b.left[14_400..].chunks(4800));
    let parts = parts.map(|(a, b)| (rms_db(a), rms_db(b)));
    let ring: Vec<(f64, f64)> = parts.take_while(|(a, _)| *a > loud - 60.0).collect();
    println!("{} parts, the last {:?}", ring.len(), ring.last());
    assert!(ring.len() > 5 && ring.iter().all(|(a, b)| (a - b).abs() < 0.5));
}

#[test]
fn at_a_rate_of_nothing_both_sides_stand_at_the_centre() {
    let x = render(
        &patch("noise", json!({"rate_hz": 0, "spread": 0.25})),
        &at_rate(48_000),
    );
    assert!(x.left == x.right);
}

#[test]
fn an_envelope_moves_the_centre_in_a_voice() {
    let p = json!({
        "instrument": {
            "voice_nodes": [
                {"id": "src", "type": "source", "params": {"kind": "sine"}},
                {"id": "env", "type": "points", "params": {"unit": "ms", "points": [
                    {"at": 0, "value": 0, "curve": "hold"}, {"at": 500, "value": 1}]}},
                {"id": "ph", "type": "phaser", "inputs": {"in": "src"},
                    "params": {"rate_hz": 0, "center_hz": 1000.0, "feedback": 0}}
            ],
            "voice_out": "ph", "guard": "off",
            "modulation": [{"from": "env", "to": "ph.center_hz", "amount": 1.271_553_3}]
        },
        "performance": {"beats": 2, "bpm": 120,
            "notes": [{"bar": 0, "beat": 0, "length_beats": 2, "note": "A4"}]}
    });
    let x = render(&p, &at_rate(48_000)).left;
    let (peak, notch) = (rms_db(&x[12_000..23_000]), rms_db(&x[30_000..46_000]));
    println!("{peak:.2} dB, then {notch:.1} dB");
    // At the centre the four stages turn it once round; at 2.41 times it, half.
    assert!((peak + 3.01).abs() < 0.1 && notch < -60.0, "{peak} {notch}");
    assert!(first_over(&x, 0.5) < 100);
}
