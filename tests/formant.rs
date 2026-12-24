//! The filter with a voice, against the published table.
mod common;
use autosynth::dsp::{fft, random_at};
use autosynth::registry::{Io, Module, ModuleDef, ParamDef, Signal};
use autosynth::variant::Patch;
use autosynth::{Options, Registry, Rendered};
use common::rms_db;
use serde_json::{json, Value};
use std::f64::consts::TAU;

const VOICES: [&str; 4] = ["bass", "tenor", "alto", "soprano"];

/// Centres of i e a o u in Hz, from the Csound manual, appendix D.
const CENTRES: [[[f64; 5]; 5]; 4] = [
    [
        [250.0, 1750.0, 2600.0, 3050.0, 3340.0],
        [400.0, 1620.0, 2400.0, 2800.0, 3100.0],
        [600.0, 1040.0, 2250.0, 2450.0, 2750.0],
        [400.0, 750.0, 2400.0, 2600.0, 2900.0],
        [350.0, 600.0, 2400.0, 2675.0, 2950.0],
    ],
    [
        [290.0, 1870.0, 2800.0, 3250.0, 3540.0],
        [400.0, 1700.0, 2600.0, 3200.0, 3580.0],
        [650.0, 1080.0, 2650.0, 2900.0, 3250.0],
        [400.0, 800.0, 2600.0, 2800.0, 3000.0],
        [350.0, 600.0, 2700.0, 2900.0, 3300.0],
    ],
    [
        [350.0, 1700.0, 2700.0, 3700.0, 4950.0],
        [400.0, 1600.0, 2700.0, 3300.0, 4950.0],
        [800.0, 1150.0, 2800.0, 3500.0, 4950.0],
        [450.0, 800.0, 2830.0, 3500.0, 4950.0],
        [325.0, 700.0, 2530.0, 3500.0, 4950.0],
    ],
    [
        [270.0, 2140.0, 2950.0, 3900.0, 4950.0],
        [350.0, 2000.0, 2800.0, 3600.0, 4950.0],
        [800.0, 1150.0, 2900.0, 3900.0, 4950.0],
        [450.0, 800.0, 2830.0, 3800.0, 4950.0],
        [325.0, 700.0, 2700.0, 3800.0, 4950.0],
    ],
];

/// Their levels in dB.
const LEVELS: [[[f64; 5]; 5]; 4] = [
    [
        [0.0, -30.0, -16.0, -22.0, -28.0],
        [0.0, -12.0, -9.0, -12.0, -18.0],
        [0.0, -7.0, -9.0, -9.0, -20.0],
        [0.0, -11.0, -21.0, -20.0, -40.0],
        [0.0, -20.0, -32.0, -28.0, -36.0],
    ],
    [
        [0.0, -15.0, -18.0, -20.0, -30.0],
        [0.0, -14.0, -12.0, -14.0, -20.0],
        [0.0, -6.0, -7.0, -8.0, -22.0],
        [0.0, -10.0, -12.0, -12.0, -26.0],
        [0.0, -20.0, -17.0, -14.0, -26.0],
    ],
    [
        [0.0, -20.0, -30.0, -36.0, -60.0],
        [0.0, -24.0, -30.0, -35.0, -60.0],
        [0.0, -4.0, -20.0, -36.0, -60.0],
        [0.0, -9.0, -16.0, -28.0, -55.0],
        [0.0, -12.0, -30.0, -40.0, -64.0],
    ],
    [
        [0.0, -12.0, -26.0, -26.0, -44.0],
        [0.0, -20.0, -15.0, -40.0, -56.0],
        [0.0, -6.0, -32.0, -20.0, -50.0],
        [0.0, -11.0, -22.0, -22.0, -50.0],
        [0.0, -16.0, -35.0, -40.0, -60.0],
    ],
];

/// A sine, white noise or one impulse; the right
/// side, if there is one, is half as loud and upside down.
fn source() -> ModuleDef {
    struct Source {
        kind: usize,
        rate: f64,
        random: u64,
        stereo: bool,
    }
    impl Module for Source {
        fn run(&mut self, io: &mut Io) {
            for i in 0..io.n {
                let t = io.frame + i as i64;
                let turn = (io.params[1].at(i) * t as f64 / self.rate).fract();
                let x = match self.kind {
                    0 => (TAU * turn).sin(),
                    1 => 2.0 * random_at(self.random, t) - 1.0,
                    _ => f64::from(u8::from(io.age == 0 && i == 0)),
                };
                io.out.l[i] = x * io.params[2].at(i);
                if self.stereo {
                    io.out.r[i] = -0.5 * io.out.l[i];
                }
            }
        }
    }
    ModuleDef {
        id: "source",
        params: vec![
            ParamDef::choice("kind", &["sine", "noise", "impulse"], "sine", ""),
            ParamDef::linear("hz", (1.0, 50_000.0), 110.0, "Hz", "").fixed(),
            ParamDef::linear("level", (0.0, 1e6), 1.0, "", ""),
            ParamDef::switch("stereo", false, ""),
        ],
        channels: |r| 1 + usize::from(r.switch("stereo")),
        make: |s| {
            Box::new(Source {
                kind: s.choice("kind"),
                rate: s.rate,
                random: s.song_random,
                stereo: s.switch("stereo"),
            })
        },
        ..ModuleDef::blank()
    }
}

/// The source for a second and a half, through a `formant` if there is one.
fn patch(source: Value, formant: Option<Value>) -> Value {
    let saw = source == "saw";
    let node = if saw {
        json!({"id": "src", "type": "osc", "params": {"wave": "saw"}})
    } else {
        json!({"id": "src", "type": "source", "params": source})
    };
    let mut p = json!({
        "instrument": {
            "voice_nodes": [node],
            "voice_out": "src", "guard": "off", "oversample": 1
        },
        "performance": {"bars": 1, "bpm": 120, "loop": false,
            "notes": [{"bar": 0, "beat": 0, "length_beats": 3, "note": "A2"}]}
    });
    if let Some(params) = formant {
        p["instrument"]["shared_nodes"] =
            json!([{"id": "f", "type": "formant", "inputs": {"in": "voices"}, "params": params}]);
        p["instrument"]["out"] = json!("f");
    }
    p
}

fn render(p: &Value, rate: u32) -> Rendered {
    let mut r = Registry::standard();
    r.register(source()).unwrap();
    let plan = Patch::from_json(p).unwrap().plan(&r);
    let plan = plan.unwrap_or_else(|e| panic!("{e}"));
    plan.render(&Options {
        rate,
        ..Options::default()
    })
    .unwrap_or_else(|e| panic!("{e}"))
}

fn sound(p: &Value) -> Vec<f32> {
    render(p, 48_000).left
}

fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0, |a, x| a.max(x.abs()))
}

const BINS: usize = 1 << 18;

/// The size of the response at each bin of `BINS`, up to half the rate.
fn response(params: Value, rate: u32) -> Vec<f64> {
    let x = render(&patch(json!({"kind": "impulse"}), Some(params)), rate).left;
    let mut re: Vec<f64> = x.iter().take(BINS).map(|x| f64::from(*x)).collect();
    re.resize(BINS, 0.0);
    let mut im = vec![0.0; BINS];
    fft(&mut re, &mut im, false);
    (0..BINS / 2).map(|k| re[k].hypot(im[k])).collect()
}

/// The peaks of the response in Hz.
fn peaks(params: Value, rate: u32) -> Vec<f64> {
    let p = response(params, rate);
    (1..p.len() - 1)
        .filter(|k| p[*k] > p[k - 1] && p[*k] >= p[k + 1])
        .map(|k| k as f64 * f64::from(rate) / BINS as f64)
        .collect()
}

#[test]
fn the_formants_are_those_of_the_table_at_every_rate() {
    for rate in [22_050, 44_100, 48_000, 96_000] {
        for (sharpness, shift) in [(0.5, 1.0), (1.0, 0.5), (1.0, 1.5)] {
            let mut worst = (0.0, String::new());
            for (voice, vowels) in VOICES.iter().zip(CENTRES) {
                for (v, centres) in vowels.iter().enumerate() {
                    let vowel = v as f64 / 4.0;
                    let found = peaks(
                        json!({"voice": voice, "vowel": vowel, "sharpness": sharpness, "shift": shift}),
                        rate,
                    );
                    for hz in centres {
                        let off = |p: &f64| (p / (hz * shift) - 1.0).abs();
                        let off = found.iter().map(off).fold(f64::INFINITY, f64::min);
                        if off > worst.0 {
                            worst = (off, format!("{hz} Hz of {voice} at {vowel}"));
                        }
                    }
                }
            }
            let (off, at) = worst;
            println!("{rate} Hz, sharpness {sharpness}, shift {shift}: {off:.4}, {at}");
            assert!(off < 0.02, "{rate} {sharpness} {shift}: {off} for {at}");
        }
    }
}

#[test]
fn a_saw_keeps_its_level_over_the_vowels() {
    // With each sharpness the most the level may span.
    for (sharpness, most) in [(0.0, 3.0), (0.25, 3.0), (0.5, 3.0), (1.0, 9.0)] {
        for voice in VOICES {
            let (mut low, mut high) = (f64::INFINITY, f64::NEG_INFINITY);
            for v in 0..=40 {
                let vowel = f64::from(v) / 40.0;
                let params = json!({"voice": voice, "vowel": vowel, "sharpness": sharpness});
                let x = sound(&patch(json!("saw"), Some(params)));
                let level = rms_db(&x[24_000..24_000 + 4800 * 9]);
                (low, high) = (low.min(level), high.max(level));
            }
            println!("{voice}, sharpness {sharpness}: {low:.2} to {high:.2} dB");
            assert!(high - low < most, "{voice} {sharpness}: {low} to {high}");
        }
    }
}

#[test]
fn a_morph_does_not_click() {
    // A sine under all formants: what is high up is a click.
    let rough = |x: &[f32]| {
        let bend: Vec<f32> = x
            .windows(5)
            .map(|w| w[0] - 4.0 * w[1] + 6.0 * w[2] - 4.0 * w[3] + w[4])
            .collect();
        peak(&bend) / 16.0
    };
    for (what, from, to) in [
        ("vowel", 0.0, 1.0),
        ("vowel", 1.0, 0.0),
        ("shift", 0.5, 2.0),
        ("sharpness", 0.0, 1.0),
        ("mix", 0.0, 1.0),
    ] {
        // The jump is smoothed over the 5 ms that automation has by default.
        for (ms, most) in [(0.0, 4e-4), (50.0, 5e-5), (500.0, 5e-6)] {
            let mut p = patch(json!({}), Some(json!({})));
            p["performance"]["automation"] = json!([{"target": format!("f.{what}"), "points": [
                {"beat": 0, "value": from},
                {"beat": 1, "value": from, "curve": if ms > 0.0 { "linear" } else { "hold" }},
                {"beat": 1.001 + 0.002 * ms, "value": to}
            ]}]);
            let x = sound(&p);
            let (before, morph, after) =
                (&x[12_000..23_000], &x[23_000..50_000], &x[55_000..70_000]);
            let (top, steady) = (peak(morph), peak(before).max(peak(after)));
            println!(
                "{what} to {to} in {ms} ms: {top:.3} of {steady:.3}, {:.1e}",
                rough(morph)
            );
            assert!(top < 1.02 * steady, "{what} {ms}: {top} {steady}");
            assert!(rough(morph) < most, "{what} {ms}: {}", rough(morph));
        }
    }
}

#[test]
fn it_stays_bounded_while_everything_jumps() {
    // Each parameter jumps over its whole range, every `hold` samples.
    fn jumps() -> ModuleDef {
        struct Jumps(u64, i64);
        impl Module for Jumps {
            fn run(&mut self, io: &mut Io) {
                for i in 0..io.n {
                    io.out.l[i] = 2.0 * random_at(self.0, (io.frame + i as i64) / self.1) - 1.0;
                }
            }
        }
        ModuleDef {
            id: "jumps",
            output: Signal::Control,
            params: vec![ParamDef::count("hold", (1.0, 1e4), 1.0, "")],
            make: |s| Box::new(Jumps(s.random, s.number("hold") as i64)),
            ..ModuleDef::blank()
        }
    }
    let mut r = Registry::standard();
    r.register(source()).unwrap();
    r.register(jumps()).unwrap();
    for rate in [22_050, 48_000] {
        for hold in [1, 4, 32, 300] {
            let mut p = patch(json!({"kind": "noise"}), None);
            let nodes = p["instrument"]["voice_nodes"].as_array_mut().unwrap();
            nodes.push(json!({"id": "f", "type": "formant", "inputs": {"in": "src"}}));
            let mut routes = vec![];
            for (to, amount) in [
                ("vowel", 0.5),
                ("shift", 2.0),
                ("sharpness", 0.5),
                ("mix", 1.0),
            ] {
                nodes.push(json!({"id": to, "type": "jumps", "params": {"hold": hold}}));
                routes.push(json!({"from": to, "to": format!("f.{to}"), "amount": amount}));
            }
            p["instrument"]["voice_out"] = json!("f");
            p["instrument"]["modulation"] = json!(routes);
            let o = Options {
                rate,
                ..Options::default()
            };
            let plan = Patch::from_json(&p).unwrap().plan(&r).unwrap();
            let top = peak(&plan.render(&o).unwrap().left);
            println!("{rate} Hz, every {hold}: {top:.2}");
            assert!(top.is_finite() && top < 20.0, "{rate} {hold}: {top}");
        }
    }
}

#[test]
fn silence_is_exactly_0() {
    let x = sound(&patch(json!({"level": 0}), Some(json!({}))));
    assert!(x.iter().all(|x| *x == 0.0));
    let x = sound(&patch(
        json!({"kind": "impulse"}),
        Some(json!({"sharpness": 0})),
    ));
    assert!(peak(&x) > 1e-3 && x[48_000..].iter().all(|x| *x == 0.0));
}

#[test]
fn a_mix_of_0_is_the_input_and_the_sides_are_apart() {
    let noise = json!({"kind": "noise", "stereo": true});
    let dry = render(&patch(noise.clone(), None), 48_000);
    let same = render(&patch(noise.clone(), Some(json!({"mix": 0}))), 48_000);
    assert!(dry.left == same.left && dry.right == same.right);
    let both = render(&patch(noise, Some(json!({}))), 48_000);
    let one = render(&patch(json!({"kind": "noise"}), Some(json!({}))), 48_000);
    assert!(one.left == both.left && one.left == one.right);
    assert!(both
        .left
        .iter()
        .zip(&both.right)
        .all(|(l, r)| (r + 0.5 * l).abs() < 1e-12));
    let work = |x: &Rendered| x.report.cost.estimated_seconds;
    assert!(work(&one) < work(&both));
}

/// One impulse in a voice, and the formants after it.
fn ringing(params: Value) -> Value {
    let mut p = patch(json!({"kind": "impulse"}), None);
    p["instrument"]["voice_nodes"] = json!([
        {"id": "src", "type": "source", "params": {"kind": "impulse"}},
        {"id": "env", "type": "adsr", "params": {"attack_ms": 0.1, "release_ms": 1}},
        {"id": "vca", "type": "amp", "inputs": {"in": "src", "gain": "env"}},
        {"id": "f", "type": "formant", "inputs": {"in": "vca"}, "params": params}
    ]);
    p["instrument"]["voice_out"] = json!("f");
    p["performance"]["notes"][0]["length_beats"] = json!(0.02);
    p
}

#[test]
fn it_rings_out_in_a_voice() {
    for (rate, shift) in [(48_000, 0.25), (22_050, 1.0), (22_050, 3.0), (22_050, 4.0)] {
        for voice in VOICES {
            for vowel in [0.0, 0.5, 1.0] {
                let params =
                    json!({"voice": voice, "vowel": vowel, "sharpness": 1, "shift": shift});
                let x = render(&ringing(params), rate).left;
                let last = x.iter().rposition(|x| *x != 0.0).unwrap();
                // The last 5 ms are a fade.
                let ms = rate as usize / 1000;
                let end = peak(&x[last - 10 * ms..last - 5 * ms]) / peak(&x);
                println!("{rate} Hz, shift {shift}, {voice} {vowel}: {last}, {end:.1e}");
                assert!(
                    last > 30 * ms && end < 0.002,
                    "{rate} {shift} {voice} {vowel}: {end}"
                );
            }
        }
    }
}

#[test]
fn a_macro_and_automation_set_the_vowel() {
    let still = |vowel: f64| sound(&patch(json!("saw"), Some(json!({"vowel": vowel}))));
    let mut p = patch(json!("saw"), Some(json!({})));
    p["instrument"]["macros"] = json!([{"name": "Mouth", "default": 0.25,
        "maps": [{"to": "f.vowel", "min": 1, "max": 0}]}]);
    assert!(sound(&p) == still(0.75));
    p["performance"]["automation"] =
        json!([{"target": "macro.Mouth", "points": [{"beat": 0, "value": 1}]}]);
    assert!(sound(&p) == still(0.0));
}

#[test]
fn the_formants_are_as_loud_as_in_the_table() {
    // Narrow, so that they overlap least. Those under -40 dB lie on the
    // slopes of the others.
    for (voice, (vowels, levels)) in VOICES.iter().zip(CENTRES.iter().zip(LEVELS)) {
        for (v, (centres, levels)) in vowels.iter().zip(levels).enumerate() {
            let vowel = v as f64 / 4.0;
            let p = response(
                json!({"voice": voice, "vowel": vowel, "sharpness": 1}),
                48_000,
            );
            // As a saw has it, whose partials fall as 1 / hz.
            let at = |hz: f64| {
                let bin = (hz * BINS as f64 / 48_000.0).round() as usize;
                20.0 * (p[bin] / hz).log10()
            };
            for (hz, level) in centres.iter().zip(levels).filter(|(_, l)| *l > -40.0) {
                let off = at(*hz) - at(centres[0]) - level;
                println!("{voice} {vowel}, {hz} Hz: {off:.2} dB off {level}");
                assert!(off.abs() < 2.0, "{voice} {vowel} {hz}: {off}");
            }
        }
    }
}

#[test]
fn a_formant_past_the_highest_corner_is_gone() {
    for voice in VOICES {
        let p = response(json!({"voice": voice, "vowel": 0, "shift": 4}), 22_050);
        let (under, over) = p.split_at((0.46 * BINS as f64) as usize);
        let top = |x: &[f64]| x.iter().fold(0.0, |a: f64, x| a.max(*x));
        let part = top(over) / top(under);
        println!("{voice}: {part:.4}");
        assert!(part < 0.05, "{voice}: {part}");
    }
}
