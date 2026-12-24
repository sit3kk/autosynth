//! What the audit finds, and what it leaves alone.
mod common;
use autosynth::audit::{audit, audit_until, Audit, Kind, Level, Tuning};
use autosynth::registry::{Ends, Io, Module, ModuleDef, PortDef, Scope, Setup};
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
    assert_eq!(a.pass, level == Level::Warning);
}

fn nodes(v: &mut Value) -> &mut Vec<Value> {
    v["instrument"]["voice_nodes"].as_array_mut().unwrap()
}

/// Puts another source beside the saw.
fn beside(v: &mut Value, osc: Value) {
    nodes(v).push(json!({"id": "more", "type": "osc", "params": osc}));
    v["instrument"]["voice_nodes"][2]["inputs"]["in"] = json!(["osc", "more"]);
}

fn shared(v: &mut Value, kind: &str, params: Value) {
    v["instrument"]["shared_nodes"] =
        json!([{"id": "last", "type": kind, "inputs": {"in": "voices"}, "params": params}]);
    v["instrument"]["out"] = json!("last");
}

#[test]
fn a_plain_sound_has_no_findings_and_the_same_audit_each_time() {
    let a = hear(&plain());
    assert!(a.pass && a.findings.is_empty(), "{a:?}");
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
    // Copies far apart are still in tune.
    let mut v = plain();
    v["instrument"]["voice_nodes"][0]["params"] =
        json!({"wave": "saw", "unison": 7, "detune_cents": 20});
    let a = hear(&v);
    assert!(a.findings.iter().all(|f| f.kind != Kind::Pitch), "{a:?}");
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
        nodes(&mut v).push(json!({"id": "x", "type": id, "inputs": {"in": "vca"}}));
        v["instrument"]["voice_out"] = json!("x");
        let a = hear_with(&v, &r);
        assert!(!a.pass);
        assert_eq!(a.findings.len(), 1, "{a:?}");
        assert_eq!(
            (a.findings[0].kind, a.findings[0].path.as_str()),
            (kind, "x")
        );
    }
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
        assert_eq!(told["pass"], out.status.success());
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
