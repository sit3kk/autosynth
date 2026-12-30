//! A wrong patch is refused before any audio, by path, with what is allowed.
mod common;
use autosynth::variant::Patch;
use autosynth::{Options, Registry};
use common::*;
use serde_json::{json, Value};

fn refused(v: &Value) -> Vec<(String, String)> {
    let r = Registry::standard();
    let e = Patch::from_json(v)
        .and_then(|p| p.plan(&r).map(|_| ()))
        .expect_err("it is wrong");
    println!("{e}");
    e.issues
        .into_iter()
        .map(|i| {
            (
                i.path,
                format!("{} | {}", i.problem, i.allowed.unwrap_or_default()),
            )
        })
        .collect()
}

/// The base with one change; the path refused and a word of the message.
fn wrong(change: impl Fn(&mut Value), path: &str, word: &str) {
    let mut p = tone(json!({}), a4());
    change(&mut p);
    let got = refused(&p);
    assert!(
        got.iter().any(|(p, m)| p == path && m.contains(word)),
        "wanted `{word}` at {path}, got {got:?}"
    );
}

#[test]
fn audio_moves_a_cutoff_of_a_voice_and_nothing_else() {
    let route = |p: &mut Value, from: &str, to: &str, via: Option<&str>| {
        let i = &mut p["instrument"];
        let nodes = i["voice_nodes"].as_array_mut().unwrap();
        nodes.push(json!({"id": "f", "type": "svf", "inputs": {"in": "osc"}}));
        nodes.push(json!({"id": "wide", "type": "noise", "params": {"stereo": true}}));
        i["shared_nodes"] = json!([{"id": "s", "type": "svf", "inputs": {"in": "voices"}}]);
        i["out"] = json!("s");
        i["modulation"] = json!([
            {"from": "env", "to": "f.cutoff_hz", "amount": 1},
            {"from": from, "to": to, "amount": 1}
        ]);
        if let Some(v) = via {
            i["modulation"][1]["via"] = json!(v);
        }
    };
    let from = "instrument.modulation[1].from";
    for (source, to, word) in [
        ("osc", "f.resonance", "cutoff_hz of svf"),
        ("osc", "s.cutoff_hz", "in a voice"),
        ("s", "f.cutoff_hz", "runs after the voices"),
        ("wide", "f.cutoff_hz", "to_mono"),
        ("ocs", "f.cutoff_hz", "osc"),
    ] {
        wrong(|p| route(p, source, to, None), from, word);
    }
    wrong(
        |p| route(p, "osc", "f.cutoff_hz", Some("osc")),
        "instrument.modulation[1].via",
        "not a control signal",
    );
    let mut p = tone(json!({}), a4());
    route(&mut p, "f", "f.cutoff_hz", None);
    assert!(refused(&p)[0].1.contains("form a loop"));
    let mut p = tone(json!({}), a4());
    route(&mut p, "osc", "f.cutoff_hz", Some("env"));
    try_render(&p, &Options::default()).unwrap();
}

#[test]
fn every_kind_of_mistake_names_its_place() {
    let v = |i: usize| format!("instrument.voice_nodes[{i}]");
    wrong(
        |p| p["instrument"]["voice_nodes"][0]["type"] = json!("oscilator"),
        &format!("{}.type", v(0)),
        "osc",
    );
    wrong(
        |p| p["instrument"]["voice_nodes"][0]["params"]["wav"] = json!("saw"),
        &format!("{}.params.wav", v(0)),
        "wave",
    );
    wrong(
        |p| p["instrument"]["voice_nodes"][0]["params"]["wave"] = json!("square"),
        &format!("{}.params.wave", v(0)),
        "pulse",
    );
    wrong(
        |p| p["instrument"]["voice_nodes"][0]["params"]["unison"] = json!(12),
        &format!("{}.params.unison", v(0)),
        "1 to 9",
    );
    wrong(
        |p| p["instrument"]["voice_nodes"][0]["params"]["unison"] = json!("two"),
        &format!("{}.params.unison", v(0)),
        "number",
    );
    wrong(
        |p| p["instrument"]["voice_nodes"][2]["inputs"]["in"] = json!("oscc"),
        &format!("{}.inputs.in", v(2)),
        "osc",
    );
    wrong(
        |p| p["instrument"]["voice_nodes"][2]["inputs"]["in"] = json!("env"),
        &format!("{}.inputs.in", v(2)),
        "audio",
    );
    wrong(
        |p| p["instrument"]["voice_nodes"][2]["inputs"]["gain"] = json!("osc"),
        &format!("{}.inputs.gain", v(2)),
        "control",
    );
    wrong(
        |p| p["instrument"]["voice_nodes"][2]["inputs"]["out"] = json!("osc"),
        &format!("{}.inputs.out", v(2)),
        "gain",
    );
    wrong(
        |p| {
            p["instrument"]["voice_nodes"][2]["inputs"]
                .as_object_mut()
                .unwrap()
                .remove("in");
        },
        &format!("{}.inputs.in", v(2)),
        "",
    );
    wrong(
        |p| p["instrument"]["voice_nodes"][1]["id"] = json!("osc"),
        &format!("{}.id", v(1)),
        "",
    );
    wrong(
        |p| p["instrument"]["voice_out"] = json!("nothing"),
        "instrument.voice_out",
        "vca",
    );
    wrong(
        |p| p["instrument"]["voice_out"] = json!("env"),
        "instrument.voice_out",
        "audio",
    );
    wrong(
        |p| p["instrument"]["out"] = json!("room"),
        "instrument.out",
        "voices",
    );
    wrong(
        |p| p["instrument"]["oversample"] = json!(3),
        "instrument.oversample",
        "4",
    );
    wrong(
        |p| p["instrument"]["format"] = json!(2),
        "instrument.format",
        "1",
    );
    wrong(|p| p["format"] = json!(1), "format", "unknown field");
    wrong(|p| p["gain_db"] = json!(-6), "gain_db", "unknown field");
    wrong(
        |p| p["instrument"]["colour"] = json!(2),
        "instrument.colour",
        "unknown field",
    );
    wrong(
        |p| {
            p["instrument"]["modulation"] = json!([{"from": "osc", "to": "osc.width", "amount": 1}])
        },
        "instrument.modulation[0].from",
        "control",
    );
    wrong(
        |p| {
            p["instrument"]["modulation"] = json!([{"from": "env", "to": "osc.widht", "amount": 1}])
        },
        "instrument.modulation[0].to",
        "width",
    );
    wrong(
        |p| {
            p["instrument"]["modulation"] = json!([{"from": "env", "to": "osc.phase", "amount": 1}])
        },
        "instrument.modulation[0].to",
        "",
    );
    wrong(
        |p| {
            p["instrument"]["macros"] = json!([{"name": "B", "default": 0, "maps": [{"to": "osc.width", "min": 0, "max": 2}]}])
        },
        "instrument.macros[0].maps[0].min",
        "0.98",
    );
    wrong(
        |p| p["performance"]["bpm"] = json!(20),
        "performance.bpm",
        "40 to 300",
    );
    wrong(
        |p| p["performance"]["bpm"] = Value::Null,
        "performance.bpm",
        "number",
    );
    wrong(
        |p| p["performance"]["bars"] = json!(65),
        "performance.bars",
        "64",
    );
    wrong(
        |p| p["performance"]["macros"] = json!({"Brightness": 1}),
        "performance.macros.Brightness",
        "",
    );
    wrong(
        |p| p["performance"]["notes"][0]["note"] = json!("H4"),
        "performance.notes[0].note",
        "",
    );
    wrong(
        |p| p["performance"]["notes"][0]["length_beats"] = json!(9),
        "performance.notes[0].length_beats",
        "at most 4",
    );
    wrong(
        |p| p["performance"]["notes"][0]["velocity"] = json!(0),
        "performance.notes[0].velocity",
        "1",
    );
    wrong(
        |p| p["performance"]["notes"][0]["degree"] = json!(1),
        "performance.notes[0].note",
        "not both",
    );
    wrong(
        |p| {
            p["performance"]["automation"] =
                json!([{"target": "osc.widht", "points": [{"beat": 0, "value": 0.5}]}])
        },
        "performance.automation[0].target",
        "width",
    );
    wrong(
        |p| {
            p["performance"]["automation"] =
                json!([{"target": "osc.width", "points": [{"beat": 0, "value": 5}]}])
        },
        "performance.automation[0].points[0].value",
        "0.98",
    );
    wrong(
        |p| p["performance"]["automation"] = json!([{"target": "osc.width", "points": [{"beat": 2, "value": 0.5}, {"beat": 1, "value": 0.5}]}]),
        "performance.automation[0].points[1].beat",
        "",
    );
}

#[test]
fn a_wrong_partial_names_its_place() {
    let with = |partials: Value| {
        move |p: &mut Value| {
            p["instrument"]["voice_nodes"][0] =
                json!({"id": "osc", "type": "additive", "params": {"partials": partials}});
        }
    };
    let at = "instrument.voice_nodes[0].params.partials";
    for (partials, path, word) in [
        (
            json!([{"ratio": 1}, {"ratio": 0}]),
            "[1].ratio",
            "0.01 to 256",
        ),
        (
            json!([{"ratio": 1, "level_db": 3}]),
            "[0].level_db",
            "-96 to 0",
        ),
        (
            json!([{"ratio": 1, "attack_ms": -1}]),
            "[0].attack_ms",
            "0 to 10000",
        ),
        (
            json!([{"ratio": 1, "decay_s": 0}]),
            "[0].decay_s",
            "0.01 to 100",
        ),
        (
            json!([{"ratio": 1, "slow_s": 200, "slow_db": -20}]),
            "[0].slow_s",
            "0.01 to 100",
        ),
        (
            json!([{"ratio": 1, "slow_s": 2, "slow_db": 1}]),
            "[0].slow_db",
            "-96 to 0",
        ),
        (json!([{"ratio": 1, "slow_s": 2}]), "[0].slow_db", "both"),
        (json!([{"ratio": 1, "slow_db": -9}]), "[0].slow_s", "both"),
        (json!([{"level_db": -3}]), "[0].ratio", "missing"),
        (json!([{"ratio": 1, "level": -3}]), "[0].level", "level_db"),
        (json!(vec![json!({"ratio": 1}); 129]), "", "up to 128"),
        (json!("saw"), "", "saw"),
    ] {
        wrong(with(partials), &format!("{at}{path}"), word);
    }
    let tables = |tables: Value| {
        move |p: &mut Value| {
            p["instrument"]["voice_nodes"][0] =
                json!({"id": "osc", "type": "additive", "params": {"tables": tables}});
        }
    };
    let at = "instrument.voice_nodes[0].params.tables";
    let one = |v: Value| {
        let mut t = json!({"key": "C4", "level_db": [0, -6]});
        for (k, v) in v.as_object().unwrap() {
            t[k] = v.clone();
        }
        json!([{"key": "C2", "level_db": [0]}, t])
    };
    let both = |v: Value| {
        let mut t = json!({"key": "C4", "level_db": [0, -6]});
        for (k, v) in v.as_object().unwrap() {
            t[k] = v.clone();
        }
        json!([t])
    };
    for (list, path, word) in [
        (
            one(json!({"level_db": [0, 3]})),
            "[1].level_db[1]",
            "-96 to 0",
        ),
        (one(json!({"level_db": []})), "[1].level_db", "1 to 128"),
        (
            one(json!({"level_db": vec![0; 129]})),
            "[1].level_db",
            "1 to 128",
        ),
        (one(json!({"velocity": 1.5})), "[1].velocity", "0 to 1"),
        (one(json!({"key": "H4"})), "[1].key", "H4"),
        (one(json!({"key": "C2"})), "[1].key", "one table"),
        (one(json!({"ratio": [1, 2]})), "[1].ratio", "in every table"),
        (one(json!({"loud": 1})), "[1].loud", "level_db"),
        (json!([{"level_db": [0]}]), "[0].key", "missing"),
        (json!([{"key": "C4"}]), "[0].level_db", "missing"),
        (both(json!({"ratio": [1]})), "[0].ratio", "as many as"),
        (
            both(json!({"ratio": [1, 300]})),
            "[0].ratio[1]",
            "0.01 to 256",
        ),
        (
            both(json!({"attack_ms": [5, 20000]})),
            "[0].attack_ms[1]",
            "0 to 10000",
        ),
        (
            one(json!({"attack_ms": [5, 5]})),
            "[1].attack_ms",
            "in every table",
        ),
        (
            both(json!({"decay_s": [1, 0]})),
            "[0].decay_s[1]",
            "0.01 to 100",
        ),
        (
            both(json!({"decay_s": [1, null]})),
            "[0].decay_s[1]",
            "number",
        ),
        (both(json!({"slow_s": [1, 2]})), "[0].slow_db", "both"),
        (both(json!({"slow_db": [-9, -9]})), "[0].slow_s", "both"),
        (
            json!(vec![json!({"key": "C4", "level_db": [0]}); 129]),
            "",
            "up to 128",
        ),
    ] {
        wrong(tables(list), &format!("{at}{path}"), word);
    }
    let count = |p: &mut Value| {
        p["instrument"]["voice_nodes"][0] =
            json!({"id": "osc", "type": "additive", "params": {"count": 129}});
    };
    wrong(count, "instrument.voice_nodes[0].params.count", "1 to 128");
}

#[test]
fn a_wrong_frame_names_its_place() {
    let at = "instrument.voice_nodes[0].params.frames";
    let line = json!([[0, 0], [1, 1]]);
    for (frames, path, word) in [
        (json!([{}]), "[0]", "`tilt_db`, or `points`"),
        (json!([{"level_db": [-96, -96]}]), "[0]", "sounds"),
        (
            json!([{"level_db": [0, 49]}]),
            "[0].level_db[1]",
            "-96 to 48",
        ),
        (
            json!([{"level_db": vec![0; 257]}]),
            "[0].level_db",
            "up to 256",
        ),
        (
            json!([{"partial": [2], "level_db": [0, 0]}]),
            "[0].partial",
            "as many as",
        ),
        (
            json!([{"partial": [2, 2], "level_db": [0, 0]}]),
            "[0].partial[1]",
            "twice",
        ),
        (
            json!([{"partial": [1, 513], "level_db": [0, 0]}]),
            "[0].partial[1]",
            "1 to 512",
        ),
        (
            json!([{"partial": [0.5], "level_db": [0]}]),
            "[0].partial[0]",
            "",
        ),
        (
            json!([{"tilt_db": -6}, {"tilt_db": 1}]),
            "[1].tilt_db",
            "-24 to 0",
        ),
        (
            json!([{"points": [[0, 0], [1.1, 1]]}]),
            "[0].points[1][0]",
            "0 to 1",
        ),
        (
            json!([{"points": [[0, 0], [1, 2]]}]),
            "[0].points[1][1]",
            "-1 to 1",
        ),
        (
            json!([{"points": [[0.5, 0], [0.2, 1]]}]),
            "[0].points[1][0]",
            "order",
        ),
        (
            json!([{"points": [[0, 0], [0.5, 1, 2]]}]),
            "[0].points[1]",
            "",
        ),
        (
            json!([{"points": [[0, 0.5], [1, 0.5]]}]),
            "[0].points",
            "flat",
        ),
        // Up and back at one place.
        (
            json!([{"points": [[0, 0], [0.5, 0], [0.5, 1], [0.5, 0]]}]),
            "[0].points",
            "flat",
        ),
        (
            json!([{"points": vec![json!([0, 0]); 257]}]),
            "[0].points",
            "up to 256",
        ),
        (
            json!([{"points": line, "position": 0}, {"points": line}]),
            "[1].position",
            "in every frame",
        ),
        (
            json!([{"points": line, "position": 0.4}, {"points": line, "position": 0.4}]),
            "[1].position",
            "not above",
        ),
        (json!([{"level": [0]}]), "[0].level", "level_db"),
        (json!(vec![json!({"tilt_db": -6}); 33]), "", "up to 32"),
        (json!("saw"), "", "saw"),
    ] {
        for kind in ["wavetable", "grains"] {
            let node = json!({"id": "osc", "type": kind, "params": {"frames": frames}});
            wrong(
                |p| p["instrument"]["voice_nodes"][0] = node.clone(),
                &format!("{at}{path}"),
                word,
            );
        }
    }
}

#[test]
fn a_wrong_bus_names_its_place() {
    let bus = |name: &str, node: Value| {
        let name = name.to_string();
        move |p: &mut Value| p["instrument"]["voice_buses"] = json!({name.clone(): node.clone()})
    };
    let at = |name: &str| format!("instrument.voice_buses.{name}");
    wrong(bus("sub", json!("nothing")), &at("sub"), "osc, vca");
    wrong(bus("sub", json!("env")), &at("sub"), "audio");
    wrong(bus("sub", json!(3)), &at("sub"), "string");
    wrong(bus("Sub", json!("vca")), &at("Sub"), "lower-case");
    wrong(bus("a.b", json!("vca")), &at("a.b"), "cannot name a bus");
    wrong(
        |p| {
            p["instrument"]["voice_buses"] =
                json!({"a": "osc", "b": "osc", "c": "osc", "d": "osc", "e": "osc"})
        },
        "instrument.voice_buses",
        "at most 4",
    );
    let shared = |from: &str| {
        let from = from.to_string();
        move |p: &mut Value| {
            p["instrument"]["voice_buses"] = json!({"strike": "osc"});
            p["instrument"]["shared_nodes"] =
                json!([{"id": "room", "type": "reverb", "inputs": {"in": from.clone()}}]);
            p["instrument"]["out"] = json!("room");
        }
    };
    let input = "instrument.shared_nodes[0].inputs.in";
    wrong(shared("voices.strik"), input, "did you mean voices.strike?");
    wrong(shared("voices."), input, "voices.strike");
    wrong(shared("strike"), input, "voices.strike");
    // A name that is refused itself is not offered.
    for bad in ["", "Strike"] {
        let mut p = tone(json!({}), a4());
        shared("voices.strik")(&mut p);
        p["instrument"]["voice_buses"] = json!({bad: "osc", "sub": "osc"});
        let got = refused(&p);
        let (_, said) = got.iter().find(|(p, _)| p == input).unwrap();
        assert!(!said.contains("did you mean"), "{said}");
        assert!(said.ends_with("voices, voices.sub"), "{said}");
    }
    wrong(shared("osc"), input, "voice_buses");
    wrong(
        |p| {
            p["instrument"]["voice_buses"] = json!({"strike": "osc"});
            p["instrument"]["voice_nodes"][2]["inputs"]["in"] = json!("voices.strike");
        },
        "instrument.voice_nodes[2].inputs.in",
        "only the shared graph",
    );
    wrong(
        |p| {
            p["instrument"]["voice_buses"] = json!({"strike": "osc"});
            p["instrument"]["out"] = json!("voices.strike");
        },
        "instrument.out",
        "shared node",
    );
}

#[test]
fn a_ring_of_nodes_is_named() {
    let mut p = tone(json!({}), a4());
    p["instrument"]["voice_nodes"][0]["inputs"] = json!({"pm": "vca"});
    let got = refused(&p);
    assert!(
        got.iter()
            .any(|(_, m)| m.contains("osc") && m.contains("vca")),
        "{got:?}"
    );
}

#[test]
fn several_mistakes_come_in_one_answer() {
    let mut p = tone(json!({"wave": "square", "unison": 12}), a4());
    p["performance"]["bpm"] = json!(1000);
    assert_eq!(refused(&p).len(), 3);
}

#[test]
fn a_patch_past_the_limits_is_refused_before_it_costs_anything() {
    // Too many nodes.
    let mut p = tone(json!({}), a4());
    for k in 0..40 {
        p["instrument"]["voice_nodes"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id": format!("n{k}"), "type": "noise"}));
    }
    assert!(refused(&p)[0].0.starts_with("instrument.voice_nodes"));
    // A legal graph that is too much work: 32 voices of 9 copies through 20
    // oscillators, two minutes long.
    let mut nodes = vec![json!({"id": "env", "type": "adsr", "params": {"release_ms": 20000}})];
    let mut from = Vec::new();
    for k in 0..8 {
        nodes.push(json!({"id": format!("n{k}"), "type": "osc", "params": {"unison": 9}}));
        from.push(json!(format!("n{k}")));
    }
    nodes.push(json!({"id": "vca", "type": "amp", "inputs": {"in": from, "gain": "env"}}));
    let notes: Vec<_> = (0..1000)
        .map(|k| json!({"bar": k / 16, "beat": f64::from(k % 16) * 0.25, "length_beats": 0.25, "note": "A3"}))
        .collect();
    let p = json!({"instrument": {"voice": {"polyphony": 32}, "voice_nodes": nodes, "voice_out": "vca", "oversample": 4},
        "performance": {"bars": 63, "bpm": 170, "notes": notes}});
    let e = try_render(&p, &Options::default()).expect_err("too much");
    println!("{e}");
}

#[test]
fn far_too_many_nodes_are_not_connected() {
    let mut p = tone(json!({}), a4());
    let node = |k| json!({"id": format!("s{k}"), "type": "svf", "inputs": {"in": "nowhere"}});
    p["instrument"]["shared_nodes"] = (0..2000).map(node).collect();
    let got = refused(&p);
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(got[0].0, "instrument.shared_nodes");
    // With one too many, the other faults are told as well.
    p["instrument"]["shared_nodes"] = (0..17).map(node).collect();
    let got = refused(&p);
    assert_eq!(got[0].0, "instrument.shared_nodes");
    assert!(got[1].0.ends_with("inputs.in"), "{got:?}");
}

#[test]
fn hostile_json_is_refused_and_never_panics() {
    let r = Registry::standard();
    let mut base = tone(json!({}), a4());
    base["instrument"]["voice_buses"] = json!({"dry": "osc"});
    base["instrument"]["shared_nodes"] =
        json!([{"id": "sum", "type": "amp", "inputs": {"in": ["voices", "voices.dry"]}}]);
    base["instrument"]["out"] = json!("sum");
    // Every value of the patch replaced by each of these in turn.
    let odd = [
        json!(null),
        json!(-1),
        json!(1e308),
        json!(""),
        json!("a".repeat(5000)),
        json!([]),
        json!({}),
        json!([[[[]]]]),
        json!(true),
        json!("../../etc/passwd"),
        json!(4294967296u64),
        json!("C2147483647"),
        json!("Bb-2147483648"),
    ];
    fn paths(v: &Value, at: String, out: &mut Vec<String>) {
        match v {
            Value::Object(o) => o
                .iter()
                .for_each(|(k, v)| paths(v, format!("{at}/{k}"), out)),
            Value::Array(a) => a
                .iter()
                .enumerate()
                .for_each(|(k, v)| paths(v, format!("{at}/{k}"), out)),
            _ => {}
        }
        out.push(at);
    }
    let mut all = Vec::new();
    paths(&base, String::new(), &mut all);
    let mut refused = 0;
    for p in &all {
        for o in &odd {
            let mut v = base.clone();
            *v.pointer_mut(p).unwrap() = o.clone();
            if let Ok(p) = Patch::from_json(&v) {
                match p.plan(&r) {
                    Ok(plan) => {
                        let _ = plan.cost(&Options::default());
                    }
                    Err(_) => refused += 1,
                }
            } else {
                refused += 1;
            }
        }
    }
    println!("{refused} of {} refused", all.len() * odd.len());
    assert!(refused > all.len() * odd.len() / 2);
}

#[test]
fn a_wrong_string_or_bend_names_its_place() {
    let note = |field: &str, v: Value| {
        let field = field.to_string();
        move |p: &mut Value| p["performance"]["notes"][0][&field] = v.clone()
    };
    let at = |field: &str| format!("performance.notes[0].{field}");
    wrong(note("slide", json!(true)), &at("slide"), "a string");
    wrong(note("string", json!(0)), &at("string"), "1 to 32");
    wrong(note("string", json!(33)), &at("string"), "1 to 32");
    wrong(
        |p| {
            p["instrument"]["voice"] = json!({"mode": "mono"});
            p["performance"]["notes"][0]["string"] = json!(1);
        },
        &at("string"),
        "one string",
    );
    wrong(
        |p| {
            let mut n = p["performance"]["notes"][0].clone();
            n["string"] = json!(2);
            p["performance"]["notes"] = json!([n, n]);
        },
        "performance.notes[1].string",
        "another note",
    );
    let bend = |points: Value| note("bend", points);
    wrong(
        bend(json!([{"beat": 0, "value": 25}])),
        "performance.notes[0].bend[0].value",
        "24",
    );
    wrong(
        bend(json!([{"beat": 0.5, "value": 1}, {"beat": 0.2, "value": 0}])),
        "performance.notes[0].bend[1].beat",
        "",
    );
    wrong(
        |p| {
            p["performance"]["notes"][0]["note"] = json!("C0");
            p["performance"]["notes"][0]["bend"] = json!([{"beat": 0, "value": -12}]);
        },
        &at("bend"),
        "16 to 8000 Hz",
    );
}
