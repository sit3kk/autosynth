//! Patches as data: repeatable, order-free, round trips, presets, variants.
mod common;
use autosynth::measure::{difference, in_context, measure, Sound};
use autosynth::presets::PRESETS;
use autosynth::variant::{Explore, Patch};
use autosynth::{Options, Registry, Rendered};
use common::*;
use serde_json::{json, Value};

fn sound(o: &Rendered) -> Sound<'_> {
    Sound {
        rate: o.rate,
        left: &o.left,
        right: &o.right,
    }
}

/// The first two beats of a preset's example.
fn part() -> Options {
    Options {
        window: Some((0.0, 2.0)),
        ..Options::default()
    }
}

#[test]
fn every_preset_plays_leaves_headroom_and_has_macros_that_do_something() {
    let r = Registry::standard();
    std::thread::scope(|s| {
        for p in PRESETS {
            let r = &r;
            s.spawn(move || {
                let patch = p.patch().unwrap_or_else(|e| panic!("{}: {e}", p.id));
                let plan = patch.plan(r).unwrap_or_else(|e| panic!("{}: {e}", p.id));
                let o = plan.render(&Options::default()).unwrap();
                let peak = o.report.peak_before_guard_dbfs.unwrap();
                assert!((-9.0..-3.0).contains(&peak), "{}: {peak}", p.id);
                assert!(patch.instrument.macros.len() >= 3, "{}", p.id);
                let beats = f64::from(patch.performance.total_beats()).min(4.0);
                let w = Options {
                    window: Some((0.0, beats)),
                    ..Options::default()
                };
                for m in &patch.instrument.macros {
                    assert!(!m.help.is_empty(), "{} {}", p.id, m.name);
                    let mut still = patch.clone();
                    still.performance.automation.clear();
                    let ends: Vec<Rendered> = [0.0, 1.0]
                        .map(|x| {
                            let set = json!({format!("macro.{}", m.name): x});
                            let v = still.with(set.as_object().unwrap(), &[]).unwrap().0;
                            v.plan(r).unwrap().render(&w).unwrap()
                        })
                        .into();
                    let d = difference(&sound(&ends[0]), &sound(&ends[1])).unwrap_or(0.0);
                    // Width does not show in a difference of spectra.
                    let side = |o: &Rendered| measure(&sound(o)).stereo.side_db.unwrap_or(-60.0);
                    let wide = (side(&ends[0]) - side(&ends[1])).abs();
                    // Nor a vibrato, which moves the samples all the same.
                    let (a, b) = (&ends[0].left, &ends[1].left);
                    let moved: Vec<f32> = a.iter().zip(b).map(|(a, b)| a - b).collect();
                    let moved = rms_db(&moved) - rms_db(a).max(rms_db(b));
                    println!(
                        "{} {}: {d} dB, sides {wide:.1}, moved {moved:.1}",
                        p.id, m.name
                    );
                    assert!(
                        d > 0.7 || wide > 2.0 || moved > -12.0,
                        "{} {}",
                        p.id,
                        m.name
                    );
                }
            });
        }
    });
    assert!(PRESETS.len() >= 12);
}

#[test]
fn the_same_patch_gives_the_same_bytes_alone_or_in_a_crowd() {
    let r = Registry::standard();
    let patch = autosynth::presets::get("grain_texture")
        .unwrap()
        .patch()
        .unwrap();
    let once = patch.plan(&r).unwrap().render(&part()).unwrap();
    std::thread::scope(|s| {
        let all: Vec<_> = (0..4)
            .map(|_| {
                s.spawn(|| {
                    patch
                        .plan(&Registry::standard())
                        .unwrap()
                        .render(&part())
                        .unwrap()
                })
            })
            .collect();
        for t in all {
            let o = t.join().unwrap();
            assert!(o.left == once.left && o.right == once.right);
        }
    });
    let mut other = patch.clone();
    other.performance.seed = 7;
    assert!(other.plan(&r).unwrap().render(&part()).unwrap().left != once.left);
}

#[test]
fn the_order_of_nodes_routes_and_notes_changes_nothing() {
    let r = Registry::standard();
    for id in ["skin_percussion", "electric_piano"] {
        let a = autosynth::presets::get(id).unwrap().patch().unwrap();
        let mut b = a.clone();
        b.instrument.voice_nodes.reverse();
        b.instrument.shared_nodes.reverse();
        b.instrument.modulation.reverse();
        b.instrument.macros.reverse();
        b.performance.notes.reverse();
        let (a, b) = (
            a.plan(&r).unwrap().render(&part()).unwrap(),
            b.plan(&r).unwrap().render(&part()).unwrap(),
        );
        assert!(a.left == b.left && a.right == b.right, "{id}");
    }
}

#[test]
fn a_normalized_patch_is_the_same_patch() {
    let r = Registry::standard();
    for p in PRESETS {
        let a = p.patch().unwrap();
        let plan = a.plan(&r).unwrap();
        let (i, f) = plan.normalized();
        let text = serde_json::to_string(&json!({"instrument": i, "performance": f})).unwrap();
        let back: Value = serde_json::from_str(&text).unwrap();
        let b = Patch::from_json(&back).unwrap();
        let again = b.plan(&r).unwrap();
        assert_eq!(again.normalized(), (i, f), "{}", p.id);
        let w = Options {
            window: Some((0.0, 1.0)),
            ..Options::default()
        };
        let (x, y) = (plan.render(&w).unwrap(), again.render(&w).unwrap());
        assert!(x.left == y.left && x.right == y.right, "{}", p.id);
    }
}

#[test]
fn a_variant_changes_what_it_names_and_locks_hold() {
    let r = Registry::standard();
    let base = autosynth::presets::get("acid").unwrap().patch().unwrap();
    let set = json!({"macro.Squeal": 0.1, "env.decay_ms": 200, "notes[0].velocity": 0.5, "voice.glide_ms": 20, "bpm": 128});
    let (v, changes) = base.with(set.as_object().unwrap(), &[]).unwrap();
    assert_eq!(changes.len(), 5);
    assert_eq!(v.performance.bpm, 128.0);
    assert_eq!(v.instrument.voice.glide_ms, 20.0);
    assert_eq!(v.get("env.decay_ms"), json!(200));
    v.plan(&r).unwrap();
    let no = |set: Value, locks: &[&str], path: &str| {
        let locks: Vec<String> = locks.iter().map(|l| (*l).to_string()).collect();
        let e = base.with(set.as_object().unwrap(), &locks).unwrap_err();
        assert_eq!(e.issues[0].path, path, "{e}");
        println!("{e}");
    };
    no(
        json!({"notes[0].velocity": 0.5}),
        &["notes"],
        "notes[0].velocity",
    );
    no(json!({"env.decay_ms": 5}), &["envelopes"], "env.decay_ms");
    no(
        json!({"macro.Squeal": 0.5}),
        &["macro.Squeal"],
        "macro.Squeal",
    );
    no(
        json!({"filt.bass_keep": 0.5}),
        &["filt.*"],
        "filt.bass_keep",
    );
    no(json!({"notes[1].beat": 0.3}), &["rhythm"], "notes[1].beat");
    no(json!({"notes": []}), &["rhythm"], "notes");
    no(json!({"filt.cutoff_hz": 500}), &[], "filt.cutoff_hz");
    no(json!({"nothing.here": 500}), &[], "nothing.here");
    no(json!({"bpm": 100}), &["melody"], "locks");
    let set = json!({"notes[0].degree": 3});
    assert!(base
        .with(set.as_object().unwrap(), &["rhythm".into()])
        .is_ok());
}

#[test]
fn a_search_gives_sounds_that_differ_and_the_same_ones_again() {
    let r = Registry::standard();
    let mut base = autosynth::presets::get("pulse_bass")
        .unwrap()
        .patch()
        .unwrap();
    base.performance.automation.clear();
    let e = Explore {
        count: 4,
        vary: vec!["macro.*".into(), "a.wave".into(), "filt.resonance".into()],
        amount: 0.8,
        seed: 3,
    };
    let sets = base.explore(&r, &e, &["macro.Length".into()]).unwrap();
    assert_eq!(
        sets,
        base.explore(&r, &e, &["macro.Length".into()]).unwrap()
    );
    assert_eq!(sets.len(), 4);
    let outs: Vec<Rendered> = sets
        .iter()
        .map(|s| {
            assert!(!s.contains_key("macro.Length"));
            let v = base
                .with(s, &["notes".into(), "macro.Length".into()])
                .unwrap()
                .0;
            assert_eq!(v.performance.notes, base.performance.notes);
            v.plan(&r)
                .unwrap()
                .render(&Options {
                    window: Some((0.0, 4.0)),
                    ..Options::default()
                })
                .unwrap()
        })
        .collect();
    for i in 0..4 {
        for j in 0..i {
            let d = difference(&sound(&outs[i]), &sound(&outs[j])).unwrap();
            println!("{i} against {j}: {d} dB");
            assert!(d > 1.0, "{d}");
        }
    }
    assert!(base
        .explore(
            &r,
            &Explore {
                count: 9,
                ..e.clone()
            },
            &[]
        )
        .is_err());
    assert!(base
        .explore(
            &r,
            &Explore {
                vary: vec!["filt.cutoff_hz".into()],
                ..e
            },
            &[]
        )
        .is_err());
}

#[test]
fn measures_are_right_on_known_sounds_and_silent_on_silence() {
    let n = 48_000 * 2;
    // BS.1770: a 997 Hz sine at 0 dBFS on one side is -3.01 LUFS.
    let sine: Vec<f32> = (0..n)
        .map(|i| (std::f64::consts::TAU * 997.0 * i as f64 / 48_000.0).sin() as f32)
        .collect();
    let none = vec![0.0f32; n];
    let m = measure(&Sound {
        rate: 48_000,
        left: &sine,
        right: &none,
    });
    assert!((m.loudness_lufs.unwrap() + 3.0).abs() <= 0.1, "{m:?}");
    assert_eq!(m.stereo.correlation, None);
    let both = measure(&Sound {
        rate: 48_000,
        left: &sine,
        right: &sine,
    });
    assert_eq!(both.stereo.correlation, Some(1.0));
    assert!((both.crest_db.unwrap() - 3.0).abs() < 0.1);
    assert!((both.brightness_hz.unwrap() - 997.0).abs() < 5.0);
    let flip: Vec<f32> = sine.iter().map(|x| -x).collect();
    let anti = measure(&Sound {
        rate: 48_000,
        left: &sine,
        right: &flip,
    });
    assert!(anti.stereo.mono_loss_db.unwrap() > 60.0);
    let m = measure(&Sound {
        rate: 48_000,
        left: &none,
        right: &none,
    });
    assert_eq!(
        (m.loudness_lufs, m.peak_dbfs, m.brightness_hz),
        (None, None, None)
    );
    assert_eq!(m.attacks_per_second, 0.0);
    // A gated loudness forgets the silence.
    let half: Vec<f32> = sine.iter().chain(&none).copied().collect();
    let q = measure(&Sound {
        rate: 48_000,
        left: &half,
        right: &half,
    });
    assert!((q.loudness_lufs.unwrap() - both.loudness_lufs.unwrap()).abs() < 0.8);
}

#[test]
fn a_bass_that_ducks_is_measured_as_leaving_the_kick_its_room() {
    let kick = json!({"instrument": {"voice_nodes": [
        {"id": "o", "type": "osc", "params": {"wave": "sine"}},
        {"id": "p", "type": "adsr", "params": {"attack_ms": 0.1, "decay_ms": 60, "sustain": 0}},
        {"id": "e", "type": "adsr", "params": {"attack_ms": 0.5, "decay_ms": 220, "sustain": 0}},
        {"id": "a", "type": "amp", "inputs": {"in": "o", "gain": "e"}, "params": {"level_db": -8}}], "voice_out": "a",
        "modulation": [{"from": "p", "to": "o.tune_st", "amount": 24}]},
        "performance": {"bars": 2, "bpm": 130, "notes": (0..8).map(|b| json!({"bar": b / 4, "beat": b % 4, "length_beats": 0.5, "note": "G1"})).collect::<Vec<_>>()}});
    let host = render(&kick);
    let bass = |depth: f64| {
        let mut p = tone(
            json!({"wave": "sine"}),
            json!([{"bar": 0, "beat": 0, "length_beats": 8, "note": "A1"}]),
        );
        p["performance"]["bars"] = json!(2);
        p["performance"]["bpm"] = json!(130);
        p["performance"]["gain_db"] = json!(-12);
        p["instrument"]["shared_nodes"] = json!([{"id": "d", "type": "duck", "inputs": {"in": "voices"}, "params": {"depth_db": depth, "hold_ms": 90}}]);
        p["instrument"]["out"] = json!("d");
        in_context(&sound(&render(&p)), &sound(&host))
    };
    let (flat, room) = (bass(0.0), bass(18.0));
    println!("{flat:?}\n{room:?}");
    assert_eq!(flat.kicks, 8);
    assert!(flat.on_the_kick_db.unwrap().abs() < 1.0);
    assert!(room.on_the_kick_db.unwrap() < -3.0);
    assert!(room.low_clash < flat.low_clash);
}

#[test]
fn the_example_of_the_format_is_a_patch() {
    let text = autosynth::FORMAT.split("```json").nth(1).unwrap();
    let v: Value = serde_json::from_str(text.split("```").next().unwrap()).unwrap();
    let o = render(&v);
    assert!(rms_db(&o.left) > -40.0);
    // Its lists of names are those the code reads.
    for c in autosynth::patch::Curve::NAMES {
        assert!(autosynth::FORMAT.contains(&format!("`{c}`")), "{c}");
    }
}
