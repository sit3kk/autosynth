//! `sallen_key` and the `ota` circuit of `ladder`, against the analogue
//! circuits they stand for.
mod common;
use autosynth::registry::{Io, Module, ModuleDef, ParamDef, Scope};
use autosynth::variant::Patch;
use autosynth::{Options, Registry};
use common::{at_hz, cents, pitch, rms_db};
use serde_json::{json, Value};
use std::f64::consts::TAU;

/// A sine of 120 Hz, a small impulse after a tenth of a second, or the level
/// itself.
fn source() -> ModuleDef {
    struct Source(usize, usize, f64);
    impl Module for Source {
        fn run(&mut self, io: &mut Io) {
            for i in 0..io.n {
                let t = io.frame + i as i64;
                let x = match self.0 {
                    0 => (TAU * (120.0 * t as f64 / self.2).fract()).sin(),
                    1 => f64::from(u8::from(t == (0.1 * self.2) as i64)),
                    _ => 1.0,
                };
                io.out.l[i] = x * io.params[self.1].at(i);
            }
        }
    }
    ModuleDef {
        id: "source",
        scope: Scope::Voice,
        params: vec![
            ParamDef::choice("kind", &["sine", "impulse", "still"], "sine", ""),
            ParamDef::linear("level", (0.0, 1e200), 1.0, "", ""),
        ],
        make: |s| Box::new(Source(s.choice("kind"), s.param("level"), s.rate)),
        ..ModuleDef::blank()
    }
}

fn patch(kind: &str, level: f64, circuit: Kind, params: Value) -> Value {
    let (id, key, choice) = circuit.name();
    let mut node = json!({"id": "x", "type": id, "inputs": {"in": "src"}, "params": params});
    node["params"][key] = json!(choice);
    json!({
        "instrument": {
            "voice_nodes": [
                {"id": "src", "type": "source", "params": {"kind": kind, "level": level}}, node],
            "voice_out": "x", "guard": "off", "oversample": 1
        },
        "performance": {"bars": 1, "bpm": 120, "loop": false,
            "notes": [{"bar": 0, "beat": 0, "length_beats": 4, "note": "C4"}]}
    })
}

fn render(p: &Value, o: &Options) -> Vec<f32> {
    let mut r = Registry::standard();
    r.register(source()).unwrap();
    Patch::from_json(p)
        .and_then(|p| p.plan(&r)?.render(o))
        .unwrap_or_else(|e| panic!("{e}"))
        .left
}

fn at_rate(rate: u32) -> Options {
    Options {
        rate,
        ..Options::default()
    }
}

#[derive(Clone, Copy, Debug)]
enum Kind {
    Low,
    High,
    Ota,
}

const ALL: [Kind; 3] = [Kind::Low, Kind::High, Kind::Ota];

/// What a resonance of 1 feeds back, against what makes it sing.
const MOST: f64 = 1.0375;

fn bend(v: f64) -> f64 {
    v / (1.0 + v * v).sqrt()
}

impl Kind {
    fn name(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Kind::Low => ("sallen_key", "mode", "lowpass"),
            Kind::High => ("sallen_key", "mode", "highpass"),
            Kind::Ota => ("ladder", "circuit", "ota"),
        }
    }

    /// The gain at `f` Hz of the coupling that takes off the rest.
    fn coupled(self, f: f64) -> f64 {
        match self {
            Kind::Low => 1.0,
            _ => 1.0 / (1.0 + (8.0 / f).powi(2)).sqrt(),
        }
    }

    /// The power of the transfer function at `w` times the corner.
    fn power(self, w: f64, q: f64) -> f64 {
        match self {
            Kind::Ota => {
                // 1 / ((1 + jw)^4 + k)
                let (re, im) = (1.0 - w * w, 2.0 * w);
                let (re, im) = (re * re - im * im + 4.0 * MOST * q, 2.0 * re * im);
                1.0 / (re * re + im * im)
            }
            _ => {
                let damping = 7.0 / 3.0 * (1.0 - MOST * q);
                let under = (1.0 - w * w).powi(2) + (damping * w).powi(2);
                let over = match self {
                    Kind::High => w * w * (w * w + 16.0 / 9.0),
                    _ => 1.0,
                };
                over / under
            }
        }
    }

    /// How fast its voltages change, over the corner; `dx` is that of `x`.
    fn slope(self, y: [f64; 4], x: f64, dx: f64, q: f64) -> [f64; 4] {
        if let Kind::Ota = self {
            // The feedback bends at half the level of the stages.
            let from = x - 4.0 * MOST * q * 0.5 * bend(2.0 * y[3]);
            return [
                bend(from - y[0]),
                bend(y[0] - y[1]),
                bend(y[1] - y[2]),
                bend(y[2] - y[3]),
            ];
        }
        // The first capacitor stands on the amplifier's output.
        let (x, dx) = match self {
            Kind::High => (0.0, dx),
            _ => (x, 0.0),
        };
        let first = y[0] + 7.0 / 3.0 * MOST * q * bend(y[1]);
        [
            x - first - (first - y[1]) / 3.0,
            first - y[1] + dx,
            0.0,
            0.0,
        ]
    }

    fn out(self, y: [f64; 4]) -> f64 {
        match self {
            Kind::Ota => y[3],
            _ => bend(y[1]),
        }
    }
}

/// The partials of a sine of 120 Hz at `level` after the circuit: its
/// equations solved by fourth-order Runge-Kutta, `steps` to a period.
fn solved(kind: Kind, hz: f64, q: f64, level: f64, steps: usize) -> Vec<f64> {
    let h = TAU * hz / 120.0 / steps as f64;
    let turn = TAU / steps as f64;
    let mut y = [0.0; 4];
    let at = |y: [f64; 4], k: [f64; 4], by: f64| std::array::from_fn(|i| y[i] + by * k[i]);
    let settle = 60;
    let mut sums = vec![(0.0, 0.0); PARTIALS];
    for n in 0..(settle + 1) * steps {
        let f = |y, half: f64| {
            let (s, c) = (((n % steps) as f64 + half) * turn).sin_cos();
            kind.slope(y, level * s, level * c * 120.0 / hz, q)
        };
        if n >= settle * steps && n % (steps / 512) == 0 {
            let o = kind.out(y) / 256.0;
            for (p, (re, im)) in sums.iter_mut().enumerate() {
                let (s, c) = ((n % steps) as f64 * turn * (p + 1) as f64).sin_cos();
                *re += o * c;
                *im += o * s;
            }
        }
        let a = f(y, 0.0);
        let b = f(at(y, a, 0.5 * h), 0.5);
        let c = f(at(y, b, 0.5 * h), 0.5);
        let d = f(at(y, c, h), 1.0);
        y = std::array::from_fn(|i| y[i] + h / 6.0 * (a[i] + 2.0 * (b[i] + c[i]) + d[i]));
    }
    sums.iter().map(|(re, im)| re.hypot(*im)).collect()
}

/// Up to 10 kHz.
const PARTIALS: usize = 83;

fn apart(a: &[f64], b: &[f64]) -> f64 {
    let off: f64 = a.iter().zip(b).map(|(a, b)| (a - b).powi(2)).sum();
    let all: f64 = b.iter().map(|b| b * b).sum();
    10.0 * (off / all).log10()
}

#[test]
fn a_small_sound_meets_the_analogue_response() {
    for kind in ALL {
        let mut worst = (0.0f64, String::new());
        for rate in [22_050, 44_100, 48_000, 96_000] {
            for hz in [100.0, 1000.0, 5000.0] {
                for q in [0.0, 0.5, 0.9] {
                    let mut params = json!({"cutoff_hz": hz, "resonance": q});
                    if let Kind::Ota = kind {
                        params["bass_keep"] = json!(0);
                    }
                    let p = patch("impulse", 0.001, kind, params);
                    let x = render(&p, &at_rate(rate));
                    // `at_hz` gives the level of a sine as long as the render.
                    let one = 20.0 * (0.001 * 2.0 / x.len() as f64).log10();
                    for i in 0..60 {
                        let f = 50.0 * 1.0945f64.powi(i);
                        if f > 0.4 * f64::from(rate) || f > 10_000.0 {
                            continue;
                        }
                        let want =
                            10.0 * kind.power(f / hz, q).log10() + 20.0 * kind.coupled(f).log10();
                        if want < -80.0 {
                            continue;
                        }
                        let off = plain(&x, rate, f) - one - want;
                        if off.abs() > worst.0.abs() {
                            worst = (off, format!("{rate} {hz} {q} at {f:.0} Hz"));
                        }
                    }
                }
            }
        }
        println!("{kind:?}: {:.3} dB, {}", worst.0, worst.1);
        assert!(worst.0.abs() < 0.5, "{kind:?}: {worst:?}");
    }
}

/// The level of one frequency, without a window.
fn plain(x: &[f32], rate: u32, hz: f64) -> f64 {
    let (mut re, mut im) = (0.0, 0.0);
    for (i, x) in x.iter().enumerate() {
        let (s, c) = (TAU * hz * i as f64 / f64::from(rate)).sin_cos();
        re += f64::from(*x) * c;
        im += f64::from(*x) * s;
    }
    20.0 * (re.hypot(im) * 2.0 / x.len() as f64).log10()
}

#[test]
fn a_loud_sound_meets_the_solved_equations() {
    let mut worst = -200.0f64;
    let mut solver = -200.0f64;
    for kind in ALL {
        for hz in [200.0, 1000.0, 6000.0] {
            for q in [0.0, 0.5, 0.9] {
                for drive in [-12.0, 6.0, 24.0] {
                    let level = 10f64.powf(drive / 20.0);
                    let want = solved(kind, hz, q, level, 1 << 12);
                    if hz == 6000.0 {
                        solver = solver.max(apart(&solved(kind, hz, q, level, 1 << 11), &want));
                    }
                    let mut params = json!({"cutoff_hz": hz, "resonance": q});
                    if let Kind::Ota = kind {
                        params["bass_keep"] = json!(0);
                    }
                    let x = render(&patch("sine", level, kind, params), &Options::default());
                    let x = &x[48_000..72_000];
                    let got: Vec<f64> = (1..=PARTIALS)
                        .map(|p| 120.0 * p as f64)
                        .map(|f| 10f64.powf(plain(x, 48_000, f) / 20.0) / kind.coupled(f))
                        .collect();
                    let off = apart(&got, &want);
                    println!("{kind:?} {hz} Hz, resonance {q}, {drive} dB: {off:.1} dB");
                    worst = worst.max(off);
                }
            }
        }
    }
    println!("worst {worst:.1} dB, the solver with half the steps {solver:.1} dB");
    assert!(solver < -90.0, "{solver}");
    assert!(worst < -55.0, "{worst}");
}

#[test]
fn they_sing_in_tune_and_steadily() {
    for kind in ALL {
        for hz in [50.0, 200.0, 1000.0, 5000.0] {
            for (q, drive) in [(0.98, 0.0), (1.0, 24.0)] {
                let mut p = patch(
                    "impulse",
                    30.0,
                    kind,
                    json!({"cutoff_hz": hz, "resonance": q, "drive_db": drive}),
                );
                p["performance"]["bars"] = json!(6);
                p["performance"]["notes"][0]["length_beats"] = json!(24);
                let x = render(&p, &Options::default());
                let (a, b) = (&x[432_000..480_000], &x[480_000..528_000]);
                let off = cents(pitch(b, 48_000, hz), hz);
                let (level, drift) = (rms_db(b), rms_db(b) - rms_db(a));
                println!("{kind:?} {hz} {q} {drive}: {off:.2} cents, {level:.1} dB, {drift:.4}");
                assert!(off.abs() < 5.0, "{kind:?} {hz} {q}: {off}");
                assert!((-60.0..0.0).contains(&level), "{kind:?} {hz} {q}: {level}");
                assert!(drift.abs() < 0.1, "{kind:?} {hz} {q}: {drift}");
            }
        }
    }
}

#[test]
fn a_loud_low_note_pushes_the_resonance_away() {
    // A small tone at the corner beside a sine of 120 Hz.
    for (kind, least) in [(Kind::Low, 10.0), (Kind::Ota, 8.0)] {
        let peak = |level: f64| {
            let mut p = patch(
                "sine",
                level,
                kind,
                json!({"cutoff_hz": 1000, "resonance": 0.9}),
            );
            let nodes = p["instrument"]["voice_nodes"].as_array_mut().unwrap();
            nodes.insert(
                0,
                json!({"id": "o", "type": "osc", "params": {"wave": "sine"}}),
            );
            nodes.insert(1, json!({"id": "small", "type": "amp", "inputs": {"in": "o"}, "params": {"level_db": -50}}));
            nodes[3]["inputs"]["in"] = json!(["src", "small"]);
            nodes[3]["params"]["key_track"] = json!(1);
            nodes[3]["params"]["cutoff_hz"] = json!(261.63);
            p["performance"]["notes"][0]["note"] = json!("B5");
            at_hz(
                &render(&p, &Options::default())[24_000..72_000],
                48_000,
                987.77,
            )
        };
        let fall = peak(0.0) - peak(0.5);
        println!("{kind:?}: {fall:.1} dB");
        assert!(fall > least, "{kind:?}: {fall}");
    }
}

#[test]
fn a_jump_of_the_resonance_does_not_thump() {
    for kind in ALL {
        let params = json!({"cutoff_hz": 1000, "resonance": 0});
        let mut p = patch("sine", 0.5, kind, params);
        p["performance"]["automation"] = json!([{"target": "x.resonance", "smooth_ms": 0,
            "points": [{"beat": 0, "value": 0, "curve": "hold"}, {"beat": 2.0042, "value": 0.95}]}]);
        let x = render(&p, &Options::default());
        let peak =
            |from: usize, to: usize| x[from..to].iter().fold(0.0, |a: f32, x| a.max(x.abs()));
        let (jump, still) = (
            peak(48_000, 52_000),
            peak(40_000, 48_000).max(peak(72_000, 90_000)),
        );
        assert!(jump < 1.2 * still, "{kind:?}: {jump} against {still}");
    }
}

#[test]
fn it_rings_out_to_exact_silence_and_a_part_is_that_of_the_whole() {
    for kind in ALL {
        let params = json!({"cutoff_hz": 100, "resonance": 0.9, "drive_db": 12});
        let mut p = patch("sine", 1.0, kind, params);
        let nodes = p["instrument"]["voice_nodes"].as_array_mut().unwrap();
        nodes.insert(
            1,
            json!({"id": "env", "type": "adsr", "params": {"release_ms": 5}}),
        );
        nodes.insert(
            2,
            json!({"id": "a", "type": "amp", "inputs": {"in": "src", "gain": "env"}}),
        );
        nodes[3]["inputs"]["in"] = json!("a");
        p["performance"]["bars"] = json!(8);
        p["performance"]["notes"] =
            json!([0, 4, 6]
                .map(|bar| json!({"bar": bar, "beat": 0, "length_beats": 1, "note": "C4"})));
        let whole = render(&p, &Options::default());
        let window = Some((17.0, 10.0));
        let part = render(
            &p,
            &Options {
                window,
                ..Options::default()
            },
        );
        assert!(part[..] == whole[17 * 24_000..27 * 24_000], "{kind:?}");
        assert!(rms_db(&part) > -60.0, "{kind:?}");
        assert!(whole[96_000..384_000].iter().all(|x| *x == 0.0), "{kind:?}");
        let end = whole[..96_000].iter().rposition(|x| *x != 0.0).unwrap();
        let under = rms_db(&whole[end - 240..end]) - rms_db(&whole[..24_000]);
        assert!(under < -50.0, "{kind:?} is cut at {under:.1} dB");
    }
}

#[test]
fn a_saw_leaves_no_rest_behind() {
    for (kind, note) in [
        (Kind::High, "C4"),
        (Kind::Ota, "C4"),
        (Kind::Ota, "A1"),
        (Kind::High, "A1"),
    ] {
        let params = json!({"cutoff_hz": 500, "resonance": 0.5, "drive_db": 24});
        let mut p = patch("sine", 0.0, kind, params);
        p["instrument"]["voice_nodes"][0] = json!({"id": "src", "type": "osc"});
        p["performance"]["notes"][0]["note"] = json!(note);
        let x = render(&p, &Options::default());
        let x = &x[42_000..90_000];
        let mean = x.iter().map(|x| f64::from(*x)).sum::<f64>() / x.len() as f64;
        let rest = 20.0 * mean.abs().log10() - rms_db(x);
        println!("{kind:?} {note}: {rest:.1} dB");
        assert!(rest < -40.0, "{kind:?} {note}: {rest}");
    }
}

#[test]
fn a_tiny_movement_of_the_drive_makes_a_tiny_change() {
    for kind in ALL {
        for drive in [0.0, 33.0, 35.9] {
            let params = json!({"cutoff_hz": 100, "resonance": 0.8, "drive_db": drive});
            let mut p = patch("sine", 0.8, kind, params);
            let nodes = p["instrument"]["voice_nodes"].as_array_mut().unwrap();
            nodes.push(json!({"id": "l", "type": "lfo"}));
            let still = render(&p, &Options::default());
            p["instrument"]["modulation"] =
                json!([{"from": "l", "to": "x.drive_db", "amount": 0.01}]);
            let moved = render(&p, &Options::default());
            let apart: Vec<f32> = moved.iter().zip(&still).map(|(a, b)| a - b).collect();
            let apart = rms_db(&apart) - rms_db(&still);
            println!("{kind:?} {drive}: {apart:.1} dB");
            assert!(
                (-120.0..-50.0).contains(&apart),
                "{kind:?} {drive}: {apart}"
            );
        }
    }
}

#[test]
fn a_huge_sound_stays_finite() {
    for kind in ALL {
        for source in ["sine", "still"] {
            let params = json!({"cutoff_hz": 1000, "resonance": 0.9, "drive_db": 36});
            let x = render(&patch(source, 1e150, kind, params), &Options::default());
            assert!(x.iter().all(|x| x.is_finite()), "{kind:?} {source}");
            assert!(x.iter().any(|x| *x != 0.0), "{kind:?} {source}");
        }
    }
}

#[test]
fn a_high_note_driven_hard_into_the_ota_aliases_little() {
    let params = json!({"circuit": "ota", "cutoff_hz": 7000, "drive_db": 36});
    let mut p = patch("sine", 0.0, Kind::Ota, params);
    p["instrument"]["voice_nodes"][0] =
        json!({"id": "src", "type": "osc", "params": {"wave": "sine"}});
    p["performance"]["notes"][0]["note"] = json!("A8");
    let x = render(&p, &Options::default());
    let x = &x[24_000..72_000];
    // Odd partials of 7040 Hz, folded at 48 kHz.
    let alias = (3..100)
        .step_by(2)
        .map(|k| (k as f64 * 7040.0).rem_euclid(48_000.0))
        .map(|f| f.min(48_000.0 - f))
        .filter(|f| *f < 20_000.0)
        .map(|f| plain(x, 48_000, f))
        .fold(f64::MIN, f64::max);
    let alias = alias - plain(x, 48_000, 7040.0);
    println!("{alias:.1} dBc");
    assert!(alias < -75.0, "{alias}");
}
