//! What the audit finds, and what it leaves alone.
mod common;
use autosynth::audit::{audit, audit_until, Audit, Kind, Level, Tuning};
use autosynth::registry::{Ends, Io, Module, ModuleDef, PortDef, Reach, Scope, Setup};
use autosynth::variant::Patch;
use autosynth::Registry;
use common::*;
use serde_json::{json, Value};
use std::process::Command;

/// A saw through an amp, two notes a fifth apart, and a macro that works.
fn plain() -> Value {
    let mut v = tone(
        json!({"wave": "saw"}),
        json!([
            {"bar": 0, "beat": 0, "length_beats": 1, "note": "A2"},
            {"bar": 0, "beat": 2, "length_beats": 1, "note": "E3"}
        ]),
    );
    v["instrument"]["voice_nodes"][1]["params"]["release_ms"] = json!(60);
    v["instrument"]["macros"] = json!([{"name": "Level", "default": 1, "maps": [{"to": "vca.level_db", "min": -22, "max": -16}]}]);
    v
}

fn hear(v: &Value) -> Audit {
    hear_with(v, &Registry::standard())
}

fn hear_with(v: &Value, r: &Registry) -> Audit {
    audit(&Patch::from_json(v).unwrap(), r).unwrap()
}

/// Asserts that it finds this one kind and nothing else.
fn finds(v: &Value, kind: Kind, level: Level, path: &str) {
    let a = hear(v);
    let f = a.findings.iter().find(|f| f.kind == kind && f.path == path);
    let f = f.unwrap_or_else(|| panic!("no {kind:?} at {path}: {a:?}"));
    assert_eq!(f.level, level, "{f:?}");
    assert!(a.findings.iter().all(|f| f.kind == kind), "{a:?}");
    assert_eq!(a.pass, Some(level == Level::Warning));
}

fn nodes(v: &mut Value) -> &mut Vec<Value> {
    v["instrument"]["voice_nodes"].as_array_mut().unwrap()
}

/// Puts another source beside the saw.
fn beside(v: &mut Value, osc: Value) {
    nodes(v).push(json!({"id": "more", "type": "osc", "params": osc}));
    v["instrument"]["voice_nodes"][2]["inputs"]["in"] = json!(["osc", "more"]);
}

/// Puts a module last in the voice.
fn nodes_after(v: &mut Value, kind: &str) {
    nodes(v).push(json!({"id": "x", "type": kind, "inputs": {"in": "vca"}}));
    v["instrument"]["voice_out"] = json!("x");
}

fn shared(v: &mut Value, kind: &str, params: Value) {
    v["instrument"]["shared_nodes"] =
        json!([{"id": "last", "type": kind, "inputs": {"in": "voices"}, "params": params}]);
    v["instrument"]["out"] = json!("last");
}

#[test]
fn a_plain_sound_has_no_findings_and_the_same_audit_each_time() {
    let a = hear(&plain());
    assert!(a.pass == Some(true) && a.findings.is_empty(), "{a:?}");
    assert_eq!(a.tuning, Tuning::InTune);
    assert_eq!(a, hear(&plain()));
}

#[test]
fn a_level_too_high_or_too_low_is_found() {
    let map = |lo: f64, hi: f64| {
        let mut v = plain();
        v["instrument"]["macros"][0]["maps"] =
            json!([{"to": "vca.level_db", "min": lo, "max": hi}]);
        v
    };
    let mut v = plain();
    v["instrument"]["macros"] = json!([]);
    v["instrument"]["voice_nodes"][2]["params"]["level_db"] = json!(-96);
    finds(&v, Kind::Silent, Level::Fault, "vca.level_db");
    finds(&map(-41.0, -40.0), Kind::Quiet, Level::Warning, "gain_db");
    finds(
        &map(-50.0, -16.0),
        Kind::Quiet,
        Level::Warning,
        "macro.Level",
    );
    finds(&map(-16.0, 6.0), Kind::Guard, Level::Fault, "gain_db");
    let mut v = map(-16.0, 6.0);
    v["performance"]["macros"] = json!({"Level": 0});
    finds(&v, Kind::Guard, Level::Fault, "macro.Level");
}

#[test]
fn a_pitch_off_the_note_is_found() {
    let mut v = plain();
    v["instrument"]["voice_nodes"][0]["params"]["fine_cents"] = json!(40);
    finds(&v, Kind::Pitch, Level::Fault, "osc.fine_cents");
    let mut v = plain();
    v["instrument"]["voice_nodes"][0]["params"]["tune_st"] = json!(3);
    finds(&v, Kind::Pitch, Level::Warning, "osc.tune_st");
    let mut v = plain();
    beside(
        &mut v,
        json!({"wave": "saw", "tune_st": 12, "fine_cents": 60}),
    );
    finds(&v, Kind::Pitch, Level::Warning, "more.fine_cents");
}

#[test]
fn a_sound_without_a_pitch_is_not_out_of_tune() {
    let no_pitch = |v: &Value| {
        let a = hear(v);
        assert_eq!(a.tuning, Tuning::NotTonal);
        assert!(a.findings.iter().all(|f| f.kind != Kind::Pitch), "{a:?}");
    };
    let mut v = plain();
    v["instrument"]["voice_nodes"][0] = json!({"id": "osc", "type": "noise"});
    no_pitch(&v);
    // The partials of a bar.
    v["instrument"]["voice_nodes"][0] =
        json!({"id": "osc", "type": "osc", "params": {"wave": "sine"}});
    beside(&mut v, json!({"wave": "sine", "ratio": 2.756}));
    nodes(&mut v)
        .push(json!({"id": "third", "type": "osc", "params": {"wave": "sine", "ratio": 5.404}}));
    v["instrument"]["voice_nodes"][2]["inputs"]["in"] = json!(["osc", "more", "third"]);
    no_pitch(&v);
    // A saw that is off has less of the sound than a partial of no note.
    let mut v = plain();
    v["instrument"]["voice_nodes"][0]["params"] = json!({"wave": "saw", "fine_cents": 40});
    beside(&mut v, json!({"wave": "sine", "ratio": 1.414}));
    no_pitch(&v);
    // Copies far apart are still in tune.
    let mut v = plain();
    v["instrument"]["voice_nodes"][0]["params"] =
        json!({"wave": "saw", "unison": 7, "detune_cents": 20});
    let a = hear(&v);
    assert!(a.findings.iter().all(|f| f.kind != Kind::Pitch), "{a:?}");
}

#[test]
fn a_pitch_that_dies_away_is_judged() {
    for (cents, tuning) in [(0, Tuning::InTune), (40, Tuning::OutOfTune)] {
        let mut v = plain();
        v["instrument"]["voice_nodes"][0]["params"]["fine_cents"] = json!(cents);
        v["instrument"]["voice_nodes"][1]["params"] = json!({"decay_ms": 300, "sustain": 0});
        // Held far longer than it sounds.
        for n in v["performance"]["notes"].as_array_mut().unwrap() {
            n["length_beats"] = json!(2);
        }
        assert_eq!(hear(&v).tuning, tuning);
    }
}

/// One key again and again.
fn on_one_key(v: &mut Value, key: &str) {
    for n in v["performance"]["notes"].as_array_mut().unwrap() {
        n["note"] = json!(key);
    }
}

#[test]
fn a_pitch_that_does_not_follow_the_key_is_not_judged() {
    let judged = |v: &Value| {
        let a = hear(v);
        assert_ne!(a.tuning, Tuning::OutOfTune, "{a:?}");
        assert!(a.findings.iter().all(|f| f.kind != Kind::Pitch), "{a:?}");
    };
    for (key, hz) in [("C2", 48.0), ("C3", 190.0), ("C4", 540.0)] {
        let mut v = plain();
        v["instrument"]["voice_nodes"][0]["params"] = json!({"wave": "triangle", "fixed_hz": hz});
        on_one_key(&mut v, key);
        judged(&v);
    }
    // A vibrato that is slower than a note.
    let mut v = plain();
    nodes(&mut v).push(json!({"id": "slow", "type": "lfo", "params": {"rate_hz": 0.3}}));
    v["instrument"]["modulation"] = json!([{"from": "slow", "to": "osc.fine_cents", "amount": 25}]);
    judged(&v);
    // The sum and the difference of a ring.
    let mut v = plain();
    v["instrument"]["voice_nodes"][0]["params"] = json!({"wave": "sine"});
    nodes(&mut v)
        .push(json!({"id": "other", "type": "osc", "params": {"wave": "sine", "ratio": 1.41}}));
    nodes(&mut v)
        .push(json!({"id": "ring", "type": "ring", "inputs": {"in": "osc", "by": "other"}}));
    v["instrument"]["voice_nodes"][2]["inputs"]["in"] = json!("ring");
    judged(&v);
    // A bell, whose partials lie beside harmonics.
    let mut v = plain();
    v["instrument"]["voice_nodes"][0] = json!({"id": "osc", "type": "osc", "inputs": {"pm": "hit"},
        "params": {"wave": "sine", "pm_depth": 2}});
    nodes(&mut v)
        .push(json!({"id": "hit", "type": "osc", "params": {"wave": "sine", "ratio": 7.1}}));
    judged(&v);
    // Off on one key all the same.
    let mut v = plain();
    v["instrument"]["voice_nodes"][0]["params"]["fine_cents"] = json!(40);
    on_one_key(&mut v, "A2");
    finds(&v, Kind::Pitch, Level::Fault, "osc.fine_cents");
}

#[test]
fn what_both_rates_hold_is_compared() {
    for node in [
        json!({"id": "osc", "type": "noise"}),
        json!({"id": "osc", "type": "pluck"}),
        json!({"id": "osc", "type": "osc", "params": {"wave": "saw"}}),
    ] {
        let mut v = plain();
        v["instrument"]["voice_nodes"][0] = node;
        v["instrument"]["voice_nodes"][1]["params"] = json!({"decay_ms": 40, "sustain": 0});
        let a = hear(&v);
        assert!(a.findings.iter().all(|f| f.kind != Kind::Rate), "{a:?}");
    }
}

#[test]
fn a_note_that_is_lost_is_found() {
    let lost = |v: &Value, at: &str| {
        let a = hear(v);
        let quiet =
            |f: &&autosynth::audit::Finding| f.kind == Kind::Quiet && f.at.iter().any(|x| x == at);
        let f = a.findings.iter().find(quiet);
        assert_eq!(f.map(|f| f.level), Some(Level::Fault), "{a:?}");
    };
    // The higher, the quieter.
    let mut v = plain();
    v["instrument"]["macros"] = json!([]);
    v["performance"]["notes"][1]["note"] = json!("A4");
    v["instrument"]["modulation"] =
        json!([{"from": "note.key", "to": "vca.level_db", "amount": -30}]);
    lost(&v, "note A4");
    // Only what sounds in the first 0.3 s is heard.
    let mut v = plain();
    shared(&mut v, "amp", json!({}));
    let gate = json!({"id": "gate", "type": "points", "params": {"unit": "ms",
        "points": [{"at": 0, "value": 1}, {"at": 300, "value": 1}, {"at": 301, "value": 0}]}});
    v["instrument"]["shared_nodes"]
        .as_array_mut()
        .unwrap()
        .push(gate);
    v["instrument"]["shared_nodes"][0]["inputs"]["gain"] = json!("gate");
    lost(&v, "a repeated note");
}

#[test]
fn a_loud_chord_is_a_fault_where_the_example_has_chords() {
    let at = |level: f64, together: bool| {
        let mut v = plain();
        v["instrument"]["macros"] = json!([]);
        v["instrument"]["voice_nodes"][2]["params"]["level_db"] = json!(level);
        for n in v["performance"]["notes"].as_array_mut().unwrap() {
            n["velocity"] = json!(0.3);
            if together {
                n["beat"] = json!(0);
            }
        }
        let a = hear(&v);
        let mut f = a.findings.into_iter().filter(|f| f.kind == Kind::Guard);
        let first = f.next().expect("a bend");
        assert!(first.at[0].starts_with("a chord"), "{first:?}");
        (first.level, a.pass == Some(true))
    };
    assert_eq!(at(-8.0, true), (Level::Warning, true));
    assert_eq!(at(0.0, false), (Level::Warning, true));
    assert_eq!(at(0.0, true), (Level::Fault, false));
}

#[test]
fn clicks_at_both_ends_of_a_note_are_found() {
    let sine = |phase: f64, attack: f64, release: f64| {
        let mut v = plain();
        v["instrument"]["voice_nodes"][0]["params"] = json!({"wave": "sine", "phase": phase});
        v["instrument"]["voice_nodes"][1]["params"] =
            json!({"attack_ms": attack, "sustain": 1, "release_ms": release});
        v
    };
    finds(
        &sine(0.25, 0.1, 60.0),
        Kind::ClickStart,
        Level::Warning,
        "env.attack_ms",
    );
    finds(
        &sine(0.0, 5.0, 1.0),
        Kind::ClickEnd,
        Level::Fault,
        "env.release_ms",
    );
}

#[test]
fn a_burst_that_is_there_without_a_release_is_no_click() {
    let mut v = plain();
    v["instrument"]["voice_nodes"][0] =
        json!({"id": "osc", "type": "noise", "params": {"color": "dust", "density": 60}});
    v["instrument"]["voice_nodes"][1]["params"] = json!({"sustain": 1});
    for seed in 0..12 {
        v["performance"]["seed"] = json!(seed);
        let a = hear(&v);
        assert!(
            a.findings.iter().all(|f| f.kind != Kind::ClickEnd),
            "{seed} {a:?}"
        );
    }
}

#[test]
fn all_macros_together_are_judged() {
    // Each alone stays under the guard.
    let mut v = plain();
    v["instrument"]["voice_nodes"][2]["params"]["level_db"] = json!(-10);
    shared(&mut v, "amp", json!({}));
    v["instrument"]["macros"] = json!([
        {"name": "A", "default": 0, "maps": [{"to": "vca.level_db", "min": -20, "max": -10}]},
        {"name": "B", "default": 0, "maps": [{"to": "last.level_db", "min": 0, "max": 14}]}
    ]);
    finds(&v, Kind::Guard, Level::Fault, "macro.*");
}

#[test]
fn a_loss_in_mono_and_a_constant_part_are_found() {
    let mut v = plain();
    v["instrument"]["voice_nodes"][0]["params"] =
        json!({"wave": "saw", "unison": 2, "detune_cents": 10, "spread": 1});
    shared(&mut v, "width", json!({"width": 2}));
    let mut wider = v["instrument"]["shared_nodes"][0].clone();
    wider["id"] = json!("wider");
    wider["inputs"]["in"] = json!("last");
    v["instrument"]["shared_nodes"]
        .as_array_mut()
        .unwrap()
        .push(wider);
    v["instrument"]["out"] = json!("wider");
    v["instrument"]["macros"] = json!([]);
    v["instrument"]["voice_nodes"][2]["params"]["level_db"] = json!(-26);
    finds(&v, Kind::Mono, Level::Fault, "wider");
    let mut v = plain();
    // A sine that stands still at its top.
    beside(&mut v, json!({"wave": "sine", "ratio": 0, "phase": 0.25}));
    v["instrument"]["macros"] = json!([]);
    v["instrument"]["voice_nodes"][2]["params"]["level_db"] = json!(-22);
    finds(&v, Kind::Dc, Level::Fault, "vca");
}

#[test]
fn a_sound_that_does_not_end_is_found() {
    let mut v = plain();
    v["instrument"]["voice_nodes"][2]["inputs"] = json!({"in": "osc"});
    let a = hear(&v);
    assert!(
        a.findings
            .iter()
            .any(|f| f.kind == Kind::Endless && f.path == "vca"),
        "{a:?}"
    );
    let mut v = plain();
    let echo =
        json!({"time_ms": 700, "feedback": 0.95, "mix": 0.5, "lowcut_hz": 10, "highcut_hz": 20000});
    shared(&mut v, "delay", echo);
    finds(&v, Kind::Endless, Level::Fault, "last");
    let told = |v: &Value, at: &str| {
        let a = hear(v);
        let at = |f: &&autosynth::audit::Finding| f.kind == Kind::Endless && f.at[0] == at;
        let f = a.findings.iter().find(at);
        assert_eq!(f.map(|f| f.level), Some(Level::Warning), "{a:?}");
    };
    // 20 s of release.
    let mut v = plain();
    v["instrument"]["voice_nodes"][1]["params"]["release_ms"] = json!(20000);
    told(&v, "6 s after a note");
    // A ring that is cut after 30 s.
    v["instrument"]["voice_nodes"][0] =
        json!({"id": "osc", "type": "additive", "params": {"decay_s": 40}});
    v["instrument"]["voice_nodes"][2]["inputs"] = json!({"in": "osc"});
    told(&v, "any note");
}

#[test]
fn a_macro_that_does_nothing_is_found() {
    let mut v = plain();
    let m = json!({"name": "Idle", "default": 0.5, "maps": [{"to": "osc.width", "min": 0.1, "max": 0.9}]});
    v["instrument"]["macros"].as_array_mut().unwrap().push(m);
    finds(&v, Kind::DeadMacro, Level::Fault, "macro.Idle");
}

/// Passes its input on, at 22.05 kHz so many times as loud.
struct Odd(f64);

impl Module for Odd {
    fn run(&mut self, io: &mut Io) {
        for i in 0..io.n {
            io.out.l[i] = io.ports[0].l[i] * self.0;
        }
    }
}

fn odd(id: &'static str) -> ModuleDef {
    ModuleDef {
        id,
        group: "colour",
        scope: Scope::Voice,
        summary: "differs with the rate",
        inputs: vec![PortDef::audio("in", "the input").one_channel()],
        ends: Ends::After(|_| 0.0),
        cost: |_| 1.0,
        make: match id {
            "heavy" => |_: &Setup| Box::new(Odd(1.0)),
            "odd" => |s: &Setup| {
                Box::new(Odd(if s.rate < 3e4 * s.oversample {
                    2.0
                } else {
                    1.0
                }))
            },
            _ => |s: &Setup| {
                Box::new(Odd(if s.rate < 3e4 * s.oversample {
                    f64::NAN
                } else {
                    1.0
                }))
            },
        },
        ..ModuleDef::blank()
    }
}

#[test]
fn another_level_or_a_failure_at_another_rate_is_found() {
    let mut r = Registry::standard();
    r.register(odd("odd")).unwrap();
    r.register(odd("broken")).unwrap();
    for (id, kind) in [("odd", Kind::Rate), ("broken", Kind::Error)] {
        let mut v = plain();
        nodes_after(&mut v, id);
        let a = hear_with(&v, &r);
        assert_eq!(a.pass, Some(kind == Kind::Rate));
        assert_eq!(a.findings.len(), 1, "{a:?}");
        assert_eq!(
            (a.findings[0].kind, a.findings[0].path.as_str()),
            (kind, "x")
        );
    }
}

#[test]
fn a_patch_too_heavy_for_all_probes_says_what_it_left_out() {
    let heavy = |cost: fn(&Reach) -> f64| {
        let mut r = Registry::standard();
        let id = "heavy";
        r.register(ModuleDef { cost, ..odd(id) }).unwrap();
        let mut v = plain();
        nodes_after(&mut v, id);
        let idle = json!({"name": "Idle", "default": 0.5, "maps": [{"to": "osc.width", "min": 0.1, "max": 0.9}]});
        v["instrument"]["macros"].as_array_mut().unwrap().push(idle);
        audit(&Patch::from_json(&v).unwrap(), &r)
    };
    assert!(heavy(|_| 1.0).unwrap().skipped.is_empty());
    let a = heavy(|_| 12_000.0).unwrap();
    assert!(
        a.skipped.iter().any(|s| s == "the example with Idle at 1"),
        "{a:?}"
    );
    // It is not known whether the macro does nothing.
    assert!(a.pass.is_none() && a.findings.is_empty(), "{a:?}");
    assert_eq!(a.tuning, Tuning::InTune);
    let a = heavy(|_| 70_000.0).unwrap();
    assert!(a.skipped[0].starts_with("the example after "), "{a:?}");
    assert_eq!((a.pass, a.tuning), (None, Tuning::NotJudged), "{a:?}");
    let e = heavy(|_| 20_000_000.0).unwrap_err();
    assert_eq!(e.issues[0].path, "instrument");
}

#[test]
fn it_stops_when_told_and_refuses_what_check_refuses() {
    let r = Registry::standard();
    let p = Patch::from_json(&plain()).unwrap();
    assert_eq!(audit_until(&p, &r, &|| true).unwrap(), None);
    let mut v = plain();
    v["instrument"]["voice_nodes"][0]["params"]["fine_cents"] = json!(400);
    let e = audit(&Patch::from_json(&v).unwrap(), &r).unwrap_err();
    assert_eq!(
        e.issues[0].path,
        "instrument.voice_nodes[0].params.fine_cents"
    );
}

#[test]
fn the_command_fails_on_a_fault_only() {
    let run = |v: &Value, name: &str| {
        let f = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
        std::fs::write(&f, v.to_string()).unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_autosynth"))
            .arg("audit")
            .arg(&f)
            .output()
            .unwrap();
        let told: Value = serde_json::from_slice(&out.stdout).unwrap();
        let fault = told["pass"] == false;
        assert_eq!(out.status.code(), Some(if fault { 2 } else { 0 }));
        told
    };
    assert_eq!(run(&plain(), "audit-good.json")["pass"], true);
    let mut v = plain();
    v["instrument"]["voice_nodes"][0]["params"] = json!({"wave": "sine"});
    v["instrument"]["voice_nodes"][1]["params"]["release_ms"] = json!(1);
    let told = run(&v, "audit-bad.json");
    assert_eq!(told["pass"], false);
    let f = &told["findings"][0];
    assert_eq!(
        (&f["kind"], &f["level"]),
        (&json!("click_end"), &json!("fault"))
    );
    assert!(f["value"].as_f64() > f["limit"].as_f64() && f["hint"].is_string());
}

#[test]
fn the_file_of_a_preset_is_refused_with_what_to_give() {
    let out = Command::new(env!("CARGO_BIN_EXE_autosynth"))
        .args([
            "audit",
            concat!(env!("CARGO_MANIFEST_DIR"), "/presets/bass/acid.json"),
        ])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let told = String::from_utf8(out.stderr).unwrap();
    assert!(told.contains("the name of the preset"), "{told}");
}

#[test]
fn a_string_sounds_one_note_at_a_time() {
    // Loud enough for one note, and over the guard for two.
    let on = |string: &dyn Fn(usize) -> Option<u32>, slide: bool, beats: &dyn Fn(usize) -> f64| {
        let mut v = plain();
        v["instrument"]["voice_nodes"][1]["params"]["release_ms"] = json!(600);
        v["instrument"]["voice_nodes"][2]["params"]["level_db"] = json!(-3);
        v["instrument"]["macros"] = json!([]);
        v["performance"]["bars"] = json!(4);
        let keys = ["E2", "G2", "A2", "B2", "D3", "E3", "G3", "A3"];
        let notes = keys.iter().enumerate().map(|(k, key)| {
            json!({"bar": k / 4, "beat": k % 4, "length_beats": beats(k), "note": key,
                "string": string(k), "slide": slide && k > 1})
        });
        v["performance"]["notes"] = notes.collect();
        hear(&v)
    };
    let a = on(&|_| Some(1), false, &|_| 8.0);
    assert!(a.pass == Some(true) && a.findings.is_empty(), "{a:?}");
    let bent = |a: &Audit| {
        let at_once = |at: &String| at == "the notes of the example at once";
        let mut guard = a.findings.iter().filter(|f| f.kind == Kind::Guard);
        guard.any(|f| f.at.iter().any(at_once))
    };
    assert!(bent(&on(&|k| Some(k as u32 + 1), false, &|_| 8.0)));
    // The first is on no string, and over before the next.
    let free = |k| if k == 0 { 0.5 } else { 8.0 };
    assert!(!bent(&on(&|k| (k > 0).then_some(1), false, &free)));
    assert!(bent(&on(&|_| None, false, &free)));
    // Short notes on two strings sound together only when slides hold them.
    let two = |slide| bent(&on(&|k| Some(k as u32 % 2 + 1), slide, &|_| 0.2));
    assert_eq!((two(false), two(true)), (false, true));
}

/// The way that the hint names first clears the fault and leaves the sound
/// louder than a `gain_db` that is low enough to clear it.
#[test]
fn a_limiter_clears_a_bent_peak_and_stays_louder_than_a_lower_gain() {
    let loudness = |v: &Value| {
        let r = Registry::standard();
        let x = Patch::from_json(v).unwrap().plan(&r).unwrap();
        let x = x.render(&Default::default()).unwrap();
        let s = autosynth::measure::Sound {
            rate: x.rate,
            left: &x.left,
            right: &x.right,
        };
        autosynth::measure::measure(&s).loudness_lufs.unwrap()
    };
    let bent = |v: &Value| {
        let found = hear(v).findings;
        found.into_iter().find(|f| f.kind == Kind::Guard)
    };
    let mut v = plain();
    v["instrument"]["macros"][0]["maps"][0]["max"] = json!(4);
    let hint = bent(&v).unwrap().hint;
    for word in ["limiter", "loud", "gain_db", "quiet"] {
        assert!(hint.contains(word), "{word}: {hint}");
    }
    let mut limited = v.clone();
    limited["instrument"]["shared_nodes"] = json!([{"id": "lim", "type": "limiter",
        "inputs": {"in": "voices"}, "params": {"ceiling_db": -1}}]);
    limited["instrument"]["out"] = json!("lim");
    limited["instrument"]["guard"] = json!("off");
    assert_eq!(bent(&limited), None);
    let mut lowered = v.clone();
    let clear = (1..30).find(|db| {
        lowered["performance"]["gain_db"] = json!(-db);
        bent(&lowered).is_none()
    });
    assert!(clear.is_some());
    let (limited, lowered) = (loudness(&limited), loudness(&lowered));
    assert!(limited > lowered + 3.0, "{limited} {lowered}");
}

#[test]
fn what_would_hold_too_much_is_refused_and_no_fault() {
    let mut v = plain();
    let nodes = (0..9).map(|k| {
        let from = match k {
            0 => "voices".into(),
            _ => format!("r{}", k - 1),
        };
        json!({"id": format!("r{k}"), "type": "room", "inputs": {"in": from}, "params": {
            "width_m": 50, "depth_m": 50, "height_m": 20,
            "absorb_low": 0.02, "absorb_mid": 0.02, "absorb_high": 0.02}})
    });
    v["instrument"]["shared_nodes"] = nodes.collect();
    v["instrument"]["out"] = json!("r8");
    v["instrument"]["oversample"] = json!(4);
    let r = Registry::standard();
    let p = Patch::from_json(&v).unwrap();
    let checked = p.plan(&r).unwrap().cost(&Default::default()).unwrap_err();
    assert!(checked.to_string().contains("would hold"), "{checked}");
    assert_eq!(audit(&p, &r).unwrap_err().to_string(), checked.to_string());

    // Two notes hold 200 MB, the eight of a probe too much.
    let mut r = Registry::standard();
    let id = "heavy";
    let memory = |_: &Reach| 100e6;
    r.register(ModuleDef { memory, ..odd(id) }).unwrap();
    let mut v = plain();
    nodes_after(&mut v, id);
    let a = hear_with(&v, &r);
    assert_eq!(a.skipped, ["a repeated note"], "{a:?}");
    assert!(a.pass.is_none() && a.findings.is_empty(), "{a:?}");
}

#[test]
fn a_click_of_the_source_is_not_put_on_the_envelope() {
    let mut v = plain();
    v["instrument"]["macros"] = json!([]);
    v["instrument"]["voice_nodes"][0] =
        json!({"id": "osc", "type": "pluck", "params": {"release_s": 0.02}});
    v["instrument"]["voice_nodes"][2]["params"]["level_db"] = json!(-4);
    v["performance"]["notes"] = json!([{"bar": 0, "beat": 0, "length_beats": 1, "note": "E1"}]);
    let click = |v: &Value| {
        let a = hear(v);
        let f = a.findings.into_iter().find(|f| f.kind == Kind::ClickEnd);
        f.map(|f| f.path)
    };
    assert_eq!(click(&v).as_deref(), Some("osc.release_s"));
    v["instrument"]["voice_nodes"][0]["params"]["release_s"] = json!(2);
    assert_eq!(click(&v), None);
    // Here it is the envelope, with a string beside.
    v["instrument"]["voice_nodes"][1]["params"]["release_ms"] = json!(1);
    beside(&mut v, json!({"wave": "sine"}));
    v["instrument"]["voice_nodes"][2]["inputs"]["in"] =
        json!([{"from": "osc", "gain_db": -30}, "more"]);
    assert_eq!(click(&v).as_deref(), Some("env.release_ms"));
}
