//! One test for each defect that was found by measuring.

mod common;

use autosynth::measure::{measure, Sound};
use autosynth::presets::PRESETS;
use autosynth::{Options, Registry, Rendered};
use common::*;
use serde_json::{json, Value};

/// osc -> node -> amp in the voice, one long note.
fn through(osc: Value, node: Value) -> Value {
    let mut v = tone(osc, a4());
    let mut node = node;
    node["id"] = json!("x");
    node["inputs"] = json!({"in": "osc"});
    let i = &mut v["instrument"];
    i["voice_nodes"][2]["inputs"]["in"] = json!("x");
    i["voice_nodes"].as_array_mut().unwrap().insert(1, node);
    i["guard"] = json!("off");
    v
}

/// The same with a node after the voices.
fn shared(osc: Value, node: Value) -> Value {
    let mut v = tone(osc, a4());
    let mut node = node;
    node["id"] = json!("x");
    node["inputs"] = json!({"in": "voices"});
    v["instrument"]["shared_nodes"] = json!([node]);
    v["instrument"]["out"] = json!("x");
    v["instrument"]["guard"] = json!("off");
    v
}

fn lean(o: &Rendered) -> f64 {
    rms_db(&o.right) - rms_db(&o.left)
}

fn lufs(o: &Rendered) -> f64 {
    let m = measure(&Sound {
        rate: o.rate,
        left: &o.left,
        right: &o.right,
    });
    m.loudness_lufs.expect("a sound")
}

/// The last sample over -80 dBFS, in ms.
fn end_ms(o: &Rendered) -> f64 {
    let last = o.left.iter().rposition(|x| x.abs() > 1e-4).unwrap_or(0);
    last as f64 * 1000.0 / f64::from(o.rate)
}

#[test]
fn unison_leans_to_neither_side() {
    for n in 1..=9 {
        let osc = json!({"wave": "sine", "unison": n, "spread": 1, "detune_cents": 18});
        let mut v = tone(
            osc,
            json!([{"bar": 0, "beat": 0, "length_beats": 15.5, "note": "A4"}]),
        );
        v["performance"]["bars"] = json!(4);
        let d = lean(&render(&v));
        assert!(d.abs() < 0.1, "{n} copies: {d:+.2} dB to the right");
    }
}

#[test]
fn presets_lean_to_neither_side() {
    let modules = Registry::standard();
    for p in PRESETS {
        let plan = p.patch().unwrap().plan(&modules).unwrap();
        let d = lean(&plan.render(&Options::default()).unwrap());
        assert!(d.abs() < 0.5, "{}: {d:+.2} dB to the right", p.id);
    }
}

#[test]
fn every_step_of_resonance_is_heard() {
    let at = |q: f64| {
        let node = json!({"type": "filter", "params": {"cutoff_hz": 1000, "resonance": q}});
        let mut v = through(json!({"wave": "sine", "fixed_hz": 1000}), node);
        v["instrument"]["oversample"] = json!(1);
        let o = render(&v);
        rms_db(&o.left[24000..72000])
    };
    let mut last = at(0.0);
    for k in 1..=100 {
        let now = at(f64::from(k) * 0.01);
        assert!(
            now > last + 0.1,
            "resonance {k} %: {last:.2} to {now:.2} dB"
        );
        last = now;
    }
}

#[test]
fn an_early_release_lasts_as_long_as_it_says() {
    for (attack, decay) in [(1.0, 50.0), (10.0, 100.0), (40.0, 400.0)] {
        for release in [20.0, 300.0, 1000.0] {
            for part in [0.1, 0.4, 0.8, 1.5] {
                for sustain in [0.0, 0.001] {
                    let held = part * (attack + decay);
                    let mut v = tone(
                        json!({"wave": "sine", "fixed_hz": 2000}),
                        json!([{"bar": 0, "beat": 0, "length_beats": held / 500.0, "note": "A4"}]),
                    );
                    v["performance"]["bars"] = json!(2);
                    v["instrument"]["guard"] = json!("off");
                    v["instrument"]["voice_nodes"][1]["params"] = json!({"attack_ms": attack,
                        "decay_ms": decay, "sustain": sustain, "release_ms": release, "curve": 0});
                    v["instrument"]["voice_nodes"][2]["params"] =
                        json!({"level_db": 0, "velocity": 0});
                    if part > 1.0 && sustain > 0.0 {
                        continue;
                    }
                    let want = if part > 1.0 {
                        attack + decay
                    } else {
                        held + release
                    };
                    let end = end_ms(&render(&v));
                    assert!(
                        (end - want).abs() < 1.5,
                        "attack {attack} decay {decay} sustain {sustain} release {release}, held {held}: ends at {end:.1} ms, not {want:.1}"
                    );
                }
            }
        }
    }
}

#[test]
fn predelay_moves_every_side_alike() {
    for pan in [-1.0, 0.0, 1.0] {
        let first = |ms: f64| {
            let node = json!({"type": "reverb", "params": {"predelay_ms": ms, "mix": 1}});
            let mut v = shared(json!({"wave": "sine", "fixed_hz": 1000}), node);
            v["instrument"]["voice_nodes"][2]["params"]["pan"] = json!(pan);
            v["instrument"]["tail"] = json!("cut");
            let o = render(&v);
            [first_over(&o.left, 1e-4), first_over(&o.right, 1e-4)]
        };
        let (near, far) = (first(0.0), first(120.0));
        for side in 0..2 {
            let ms = (far[side] as f64 - near[side] as f64) / 48.0;
            assert!(
                (ms - 120.0).abs() < 1.0,
                "pan {pan} side {side}: {ms:.2} ms"
            );
        }
    }
}

#[test]
fn a_chorus_keeps_the_level_at_every_depth() {
    let level = |depth: f64, mix: f64| {
        let node =
            json!({"type": "chorus", "params": {"depth_ms": depth, "mix": mix, "rate_hz": 2}});
        let mut v = shared(json!({}), node);
        v["instrument"]["voice_nodes"][0] =
            json!({"id": "osc", "type": "noise", "params": {"color": "pink"}});
        let o = render(&v);
        rms_db(&o.left[4800..81600])
    };
    let dry = level(0.0, 0.0);
    for depth in [0.0, 0.05, 0.2, 0.5, 1.0, 3.0, 6.0, 15.0] {
        let d = level(depth, 1.0) - dry;
        assert!(d.abs() < 1.0, "depth {depth}: {d:+.2} dB");
    }
}

#[test]
fn a_biased_drive_is_silent_in_silence() {
    for shape in ["tanh", "uneven", "hard", "fold"] {
        for bias in [-1.0, 0.3, 1.0] {
            let node =
                json!({"type": "drive", "params": {"shape": shape, "bias": bias, "drive_db": 24}});
            let mut v = shared(json!({}), node);
            v["performance"]["notes"][0]["beat"] = json!(2);
            v["performance"]["notes"][0]["length_beats"] = json!(1);
            v["instrument"]["tail"] = json!("cut");
            let o = render(&v);
            let peak = o.left[..47000].iter().fold(0.0f32, |a, x| a.max(x.abs()));
            assert!(peak < 1e-5, "{shape} bias {bias}: {peak} in silence");
        }
    }
}

#[test]
fn a_move_through_a_wavetable_keeps_the_level() {
    for bank in autosynth::dsp::BANKS {
        let at = |position: f64| {
            let mut v = tone(
                json!({}),
                json!([{"bar": 0, "beat": 0, "length_beats": 3.5, "note": "A3"}]),
            );
            v["instrument"]["voice_nodes"][0] = json!({"id": "osc", "type": "wavetable",
                "params": {"bank": bank, "position": position}});
            lufs(&render(&v))
        };
        let all: Vec<f64> = (0..=16).map(|k| at(f64::from(k) / 16.0)).collect();
        let (lo, hi) = all
            .iter()
            .fold((f64::MAX, f64::MIN), |(a, b), x| (a.min(*x), b.max(*x)));
        assert!(hi - lo < 2.5, "{bank}: {lo:.1} to {hi:.1} LUFS");
    }
}

#[test]
fn a_resonant_filter_rings_on_after_what_struck_it() {
    let struck = |node: Value| {
        let mut v = tone(
            json!({}),
            json!([{"bar": 0, "beat": 0, "length_beats": 2, "note": "A4"}]),
        );
        let i = &mut v["instrument"];
        i["voice_nodes"][0] = json!({"id": "osc", "type": "noise"});
        i["voice_nodes"][1]["params"] =
            json!({"attack_ms": 0.1, "decay_ms": 2, "sustain": 0, "release_ms": 2});
        i["voice_nodes"][2]["params"] = json!({"level_db": 0});
        let mut node = node;
        node["id"] = json!("x");
        node["inputs"] = json!({"in": "vca"});
        i["voice_nodes"].as_array_mut().unwrap().push(node);
        i["voice_out"] = json!("x");
        i["guard"] = json!("off");
        i["tail"] = json!("cut");
        render(&v).left
    };
    // 1.3 s to -60 dB at this corner and resonance.
    let x = struck(json!({"type": "filter", "params": {"cutoff_hz": 100, "resonance": 1}}));
    let fall = rms_db(&x[4800..9600]) - rms_db(&x[28800..33600]);
    assert!(
        (fall - 23.2).abs() < 1.5,
        "falls {fall:.1} dB in half a second"
    );
    // It sings by itself, so the note is what ends it.
    let x = struck(json!({"type": "ladder", "params": {"cutoff_hz": 440, "resonance": 1}}));
    let (early, late) = (rms_db(&x[24000..28800]), rms_db(&x[40000..44800]));
    assert!(
        early > -40.0 && (early - late).abs() < 1.0,
        "{early:.1} then {late:.1} dB"
    );
    assert!(rms_db(&x[49000..]) < -100.0, "it goes on after the note");
}

#[test]
fn a_singing_ladder_after_the_amp_keeps_the_release() {
    for (sustain, held) in [(1.0, 250.0), (0.0, 40.0)] {
        for resonance in [0.95, 0.97, 1.0] {
            let mut v = tone(
                json!({}),
                json!([{"bar": 0, "beat": 0, "length_beats": held / 500.0, "note": "A3"}]),
            );
            let i = &mut v["instrument"];
            i["voice_nodes"][1]["params"] = json!({"attack_ms": 5, "decay_ms": 300,
                "sustain": sustain, "release_ms": 1000, "curve": 0});
            i["voice_nodes"]
                .as_array_mut()
                .unwrap()
                .push(json!({"id": "x", "type": "ladder", "inputs": {"in": "vca"},
                    "params": {"cutoff_hz": 800, "resonance": resonance}}));
            i["voice_out"] = json!("x");
            i["guard"] = json!("off");
            let o = render(&v);
            let end = end_ms(&o);
            assert!(
                (-30.0..60.0).contains(&(end - held - 1000.0)),
                "sustain {sustain}, resonance {resonance}: ends at {end:.0} ms"
            );
            assert!(o.report.notices.is_empty(), "{:?}", o.report.notices);
        }
    }
}

#[test]
fn a_filter_after_a_singing_ladder_rings_on() {
    let mut v = tone(
        json!({}),
        json!([{"bar": 0, "beat": 0, "length_beats": 1, "note": "A3"}]),
    );
    let i = &mut v["instrument"];
    // The envelope ends long before the note does.
    i["voice_nodes"][1]["params"] = json!({"attack_ms": 1, "decay_ms": 50, "sustain": 0});
    let nodes = i["voice_nodes"].as_array_mut().unwrap();
    nodes.push(json!({"id": "x", "type": "ladder", "inputs": {"in": "vca"},
        "params": {"cutoff_hz": 200, "resonance": 1}}));
    nodes.push(json!({"id": "y", "type": "filter", "inputs": {"in": "x"},
        "params": {"cutoff_hz": 200, "resonance": 0.95}}));
    i["voice_out"] = json!("y");
    i["guard"] = json!("off");
    let end = end_ms(&render(&v));

    assert!(end > 540.0, "ends at {end:.0} ms");
}

#[test]
fn a_tracked_filter_rings_as_long_as_its_note_asks() {
    for (note, hz) in [("A1", 55.0), ("A3", 220.0), ("A5", 880.0)] {
        let mut v = tone(
            json!({}),
            json!([{"bar": 0, "beat": 0, "length_beats": 0.1, "note": note}]),
        );
        let i = &mut v["instrument"];
        i["voice_nodes"][1]["params"] =
            json!({"attack_ms": 0.1, "decay_ms": 2, "sustain": 0, "release_ms": 2});
        i["voice_nodes"][2]["params"] = json!({"level_db": 0});
        i["voice_nodes"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id": "x", "type": "filter", "inputs": {"in": "vca"},
                "params": {"cutoff_hz": 261.63, "resonance": 0.9, "key_track": 1}}));
        i["voice_out"] = json!("x");
        i["guard"] = json!("off");
        i["tail"] = json!("cut");
        v["performance"]["bars"] = json!(2);
        let x = render(&v).left;
        let last = x.iter().rposition(|x| *x != 0.0).unwrap() as f64 / 48000.0;
        // k at 0.9 is 0.0335: 60 dB in 6.9078 / (k / 2 * tau * hz).
        let want = 6.9078 / (0.01677 * std::f64::consts::TAU * hz);
        assert!(
            (last - want).abs() < 0.03,
            "{note}: {last:.3} s, not {want:.3}"
        );
    }
}
