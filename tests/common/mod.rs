#![allow(dead_code)]
use autosynth::variant::Patch;
use autosynth::{Options, Registry, Rejected, Rendered};
use serde_json::{json, Value};

/// One osc through an adsr and an amp, playing one note.
pub fn tone(osc: Value, notes: Value) -> Value {
    json!({
        "instrument": {
            "voice_nodes": [
                {"id": "osc", "type": "osc", "params": osc},
                {"id": "env", "type": "adsr", "params": {"attack_ms": 5, "sustain": 1, "release_ms": 20}},
                {"id": "vca", "type": "amp", "inputs": {"in": "osc", "gain": "env"}, "params": {"level_db": -12}}
            ],
            "voice_out": "vca"
        },
        "performance": {"bars": 1, "bpm": 120, "key": {"root": "A", "mode": "minor"}, "notes": notes}
    })
}

pub fn a4() -> Value {
    json!([{"bar": 0, "beat": 0, "length_beats": 3.5, "note": "A4"}])
}

pub fn render(v: &Value) -> Rendered {
    render_with(v, &Options::default())
}

pub fn render_with(v: &Value, o: &Options) -> Rendered {
    try_render(v, o).unwrap_or_else(|e| panic!("{e}"))
}

pub fn try_render(v: &Value, o: &Options) -> Result<Rendered, Rejected> {
    Patch::from_json(v)?.plan(&Registry::standard())?.render(o)
}

pub fn rms_db(x: &[f32]) -> f64 {
    let p = x.iter().map(|x| f64::from(*x).powi(2)).sum::<f64>() / x.len().max(1) as f64;
    10.0 * p.max(1e-30).log10()
}

/// Power at one frequency, dB, under a Blackman-Harris window (its sides
/// lie 92 dB down).
pub fn at_hz(x: &[f32], rate: u32, hz: f64) -> f64 {
    let n = x.len() as f64;
    let (mut re, mut im, mut sum) = (0.0, 0.0, 0.0);
    for (i, x) in x.iter().enumerate() {
        let t = std::f64::consts::TAU * i as f64 / n;
        let w = 0.35875 - 0.48829 * t.cos() + 0.14128 * (2.0 * t).cos() - 0.01168 * (3.0 * t).cos();
        let p = std::f64::consts::TAU * hz * i as f64 / f64::from(rate);
        re += f64::from(*x) * w * p.cos();
        im += f64::from(*x) * w * p.sin();
        sum += w;
    }
    10.0 * (4.0 * (re * re + im * im) / (sum * sum)).max(1e-30).log10()
}

/// The strongest frequency near a guess, to a hundredth of a Hz.
pub fn pitch(x: &[f32], rate: u32, near: f64) -> f64 {
    let (mut lo, mut hi) = (near * 0.97, near * 1.03);
    for _ in 0..5 {
        let step = (hi - lo) / 20.0;
        let best = (0..=20)
            .map(|k| lo + step * f64::from(k))
            .max_by(|a, b| at_hz(x, rate, *a).total_cmp(&at_hz(x, rate, *b)))
            .unwrap();
        (lo, hi) = (best - step, best + step);
    }
    0.5 * (lo + hi)
}

pub fn cents(a: f64, b: f64) -> f64 {
    1200.0 * (a / b).log2()
}

/// The first sample over a level.
pub fn first_over(x: &[f32], level: f32) -> usize {
    x.iter().position(|x| x.abs() > level).unwrap_or(usize::MAX)
}
