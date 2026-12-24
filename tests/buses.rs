//! More than one output of a voice: `voice_buses`, read as `voices.<name>`.
mod common;
use autosynth::variant::Patch;
use autosynth::{Options, Registry, Rendered};
use common::*;
use serde_json::{json, Value};

/// A stereo body and a mono sub, each with an envelope of its own, on two
/// outputs that the shared `sum` adds up.
fn split(voice: Value, performance: Value) -> Value {
    json!({
        "instrument": {
            "voice": voice,
            "voice_nodes": [
                {"id": "saw", "type": "osc", "params": {"wave": "saw", "unison": 2, "detune_cents": 15, "spread": 1}},
                {"id": "sine", "type": "osc", "params": {"wave": "sine", "tune_st": -12}},
                {"id": "env", "type": "adsr", "params": {"attack_ms": 2, "sustain": 0.7, "release_ms": 30}},
                {"id": "slow", "type": "adsr", "params": {"attack_ms": 5, "sustain": 0.8, "release_ms": 400}},
                {"id": "body", "type": "amp", "inputs": {"in": "saw", "gain": "env"}, "params": {"level_db": -20}},
                {"id": "low", "type": "amp", "inputs": {"in": "sine", "gain": "slow"}, "params": {"level_db": -20}}
            ],
            "voice_out": "body",
            "voice_buses": {"sub": "low"},
            "shared_nodes": [{"id": "sum", "type": "amp", "inputs": {"in": ["voices", "voices.sub"]}}],
            "out": "sum",
            "guard": "off"
        },
        "performance": performance
    })
}

/// The same with the two added up in the voice.
fn joined(split: &Value) -> Value {
    let mut p = split.clone();
    let i = p["instrument"].as_object_mut().unwrap();
    i.remove("voice_buses");
    i["voice_nodes"].as_array_mut().unwrap().push(
        json!({"id": "both", "type": "amp", "inputs": {"in": ["body", "low"]}, "params": {"velocity": 0}}),
    );
    i["voice_out"] = json!("both");
    i["shared_nodes"][0]["inputs"]["in"] = json!("voices");
    p
}

fn line() -> Value {
    json!([
        {"bar": 0, "beat": 0, "length_beats": 1.5, "note": "A2"},
        {"bar": 0, "beat": 1, "length_beats": 1, "note": "C3", "velocity": 0.6},
        {"bar": 0, "beat": 2, "length_beats": 0.5, "note": "E3"},
        {"bar": 0, "beat": 3.25, "length_beats": 0.75, "note": "G3"}
    ])
}

fn plays(notes: Value) -> Value {
    json!({"bars": 1, "bpm": 120, "notes": notes})
}

/// The furthest two renders lie apart.
fn apart(a: &Rendered, b: &Rendered) -> f32 {
    assert_eq!(a.left.len(), b.left.len());
    let far = |a: &[f32], b: &[f32]| {
        a.iter()
            .zip(b)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0, f32::max)
    };
    far(&a.left, &b.left).max(far(&a.right, &b.right))
}

fn notices(v: &Value) -> Vec<String> {
    let r = Registry::standard();
    let plan = Patch::from_json(v).unwrap().plan(&r).unwrap();
    plan.notices().to_vec()
}

#[test]
fn a_bus_added_back_is_the_patch_with_one_output() {
    let endless = json!([
        {"bar": 0, "beat": 0, "length_beats": 2, "note": "A2", "slide": true},
        {"bar": 0, "beat": 2, "length_beats": 2, "note": "E3", "slide": true}
    ]);
    let one_shot = json!({"beats": 4, "bpm": 120, "notes": line()});
    let mut cases = vec![
        ("poly", split(json!({}), plays(line()))),
        ("stolen", split(json!({"polyphony": 1}), plays(line()))),
        ("one-shot", split(json!({}), one_shot)),
        (
            "legato",
            split(
                json!({"mode": "mono", "legato": true, "glide_ms": 60}),
                plays(line()),
            ),
        ),
        (
            "endless",
            split(json!({"mode": "mono", "glide_ms": 60}), plays(endless)),
        ),
    ];
    let mut cut = split(json!({}), plays(line()));
    cut["instrument"]["tail"] = json!("cut");
    cases.push(("cut", cut));
    // Nothing ends the sub: both are faded when the note is let go.
    let mut gated = split(json!({}), plays(line()));
    gated["instrument"]["voice_nodes"][5]["inputs"] = json!({"in": "sine"});
    cases.push(("gated", gated));
    for (name, p) in cases {
        let (a, b) = (render(&p), render(&joined(&p)));
        assert!(rms_db(&a.left) > -40.0, "{name}");
        assert!(apart(&a, &b) < 1e-6, "{name}: {}", apart(&a, &b));
        assert_eq!(a.report.cost.stolen_voices, b.report.cost.stolen_voices);
        assert_eq!(a.report.cost.stolen_voices > 0, name == "stolen", "{name}");
    }
}

#[test]
fn an_effect_on_one_bus_leaves_the_other_as_it_is() {
    let mut p = split(json!({}), plays(line()));
    // One envelope, so that a voice is as long whichever output is read.
    p["instrument"]["voice_nodes"][5]["inputs"]["gain"] = json!("env");
    p["instrument"]["shared_nodes"] = json!([
        {"id": "dirt", "type": "drive", "inputs": {"in": "voices"}, "params": {"drive_db": 24}},
        {"id": "room", "type": "reverb", "inputs": {"in": "dirt"}, "params": {"mix": 0.5}},
        {"id": "sum", "type": "amp", "inputs": {"in": ["room", "voices.sub"]}}
    ]);
    let both = render(&p);
    let only = |from: &str| {
        let mut p = p.clone();
        p["instrument"]["shared_nodes"][2]["inputs"]["in"] = json!(from);
        render(&p)
    };
    let (wet, mut sub) = (only("room"), only("voices.sub"));
    assert!(sub.report.mono && !wet.report.mono);
    // The sub alone is the sub of a patch that has nothing else.
    let mut dry = p.clone();
    dry["instrument"]
        .as_object_mut()
        .unwrap()
        .remove("voice_buses");
    dry["instrument"]["voice_out"] = json!("low");
    dry["instrument"]["shared_nodes"] = json!([]);
    dry["instrument"]["out"] = json!("voices");
    assert!(apart(&sub, &render(&dry)) < 1e-6);
    assert!(rms_db(&wet.left) > -40.0 && rms_db(&sub.left) > -40.0);
    for (o, x) in [(&mut sub.left, &wet.left), (&mut sub.right, &wet.right)] {
        o.iter_mut().zip(x).for_each(|(o, x)| *o += x);
    }
    assert!(apart(&both, &sub) < 1e-6, "{}", apart(&both, &sub));
}

#[test]
fn the_longest_tail_of_any_bus_is_kept() {
    let p = split(
        json!({}),
        json!({"beats": 4, "bpm": 120, "notes": [{"bar": 0, "beat": 0, "length_beats": 1, "note": "A3"}]}),
    );
    // Let go at 0.5 s, the sub sounds until 0.9 s, the body until 0.53 s.
    let sub_long = render(&p);
    let mut p = p;
    p["instrument"]["voice_out"] = json!("low");
    p["instrument"]["voice_buses"] = json!({"sub": "body"});
    let out_long = render(&p);
    for o in [&sub_long, &out_long] {
        assert!(rms_db(&o.left[36_000..38_000]) > -60.0);
        assert!(rms_db(&o.left[44_000..]) < -100.0);
        let step = |x: &[f32]| {
            x.windows(2)
                .map(|w| (w[1] - w[0]).abs())
                .fold(0.0, f32::max)
        };
        assert!(
            step(&o.left[27_000..]) < 0.003,
            "{}",
            step(&o.left[27_000..])
        );
    }
    assert!(!sub_long.report.mono);
    assert!(apart(&sub_long, &out_long) < 1e-6);
}

#[test]
fn a_part_with_buses_is_the_same_part_of_the_whole() {
    let mut p = split(json!({"polyphony": 2}), plays(line()));
    // Long enough for the part to be run up without the whole round.
    p["performance"]["bars"] = json!(4);
    p["instrument"]["shared_nodes"] = json!([
        {"id": "dirt", "type": "drive", "inputs": {"in": "voices"}},
        {"id": "sum", "type": "amp", "inputs": {"in": ["dirt", "voices.sub"]}}
    ]);
    let whole = render(&p);
    let window = Some((1.0, 2.0));
    let part = render_with(
        &p,
        &Options {
            window,
            ..Options::default()
        },
    );
    assert!(part.report.cost.memory_bytes < whole.report.cost.memory_bytes / 2);
    let same = Rendered {
        left: whole.left[24_000..72_000].to_vec(),
        right: whole.right[24_000..72_000].to_vec(),
        ..whole
    };
    assert!(rms_db(&part.right) > -40.0);
    assert!(apart(&part, &same) < 1e-6, "{}", apart(&part, &same));
}

#[test]
fn a_bus_that_nothing_reads_is_named_and_changes_nothing() {
    let mut p = split(json!({}), plays(line()));
    p["instrument"]["shared_nodes"][0]["inputs"]["in"] = json!("voices");
    let mut without = p.clone();
    without["instrument"]
        .as_object_mut()
        .unwrap()
        .remove("voice_buses");
    // An output that never ends would hold up the voice if it were read.
    p["instrument"]["voice_buses"] = json!({"sub": "sine"});
    let said = notices(&p);
    assert!(
        said.iter()
            .any(|n| n.starts_with("instrument.voice_buses.sub") && n.contains("voices.sub")),
        "{said:?}"
    );
    let (a, b) = (render(&p), render(&without));
    assert!(a.left == b.left && a.right == b.right);
    assert_eq!(a.report.cost, b.report.cost);
}

#[test]
fn a_voice_out_that_nothing_reads_does_not_hold_up_the_buses() {
    let once = json!({"beats": 4, "bpm": 120, "notes": [{"bar": 0, "beat": 0, "length_beats": 1, "note": "A3"}]});
    let mut p = split(json!({}), once);
    p["instrument"]["shared_nodes"][0]["inputs"]["in"] = json!("voices.sub");
    let ends = render(&p);
    // Nothing ends the sine, which would cut the sub short if it were read.
    p["instrument"]["voice_out"] = json!("sine");
    let endless = render(&p);
    assert!(rms_db(&ends.left[36_000..38_000]) > -60.0);
    assert!(ends.left == endless.left && ends.right == endless.right);
    assert_eq!(ends.report.cost, endless.report.cost);
    let said = endless.report.notices;
    assert!(!said.iter().any(|n| n.contains("ends a note")), "{said:?}");
}

#[test]
fn everything_on_buses_needs_no_word_and_an_endless_one_is_named() {
    let mut p = split(json!({}), plays(line()));
    p["instrument"]["voice_buses"] = json!({"body": "body", "sub": "low"});
    p["instrument"]["shared_nodes"][0]["inputs"]["in"] = json!(["voices.body", "voices.sub"]);
    assert_eq!(notices(&p), Vec::<String>::new());
    let plain = render(&split(json!({}), plays(line())));
    assert!(apart(&render(&p), &plain) < 1e-6);
    p["instrument"]["voice_buses"]["sub"] = json!("sine");
    let said = render(&p).report.notices;
    assert!(
        said.iter().any(|n| n.contains("ends a note in sine:")),
        "{said:?}"
    );
}

#[test]
fn the_order_of_the_nodes_does_not_matter_with_buses() {
    let p = split(json!({}), plays(line()));
    let mut q = p.clone();
    q["instrument"]["voice_nodes"]
        .as_array_mut()
        .unwrap()
        .reverse();
    let (a, b) = (render(&p), render(&q));
    assert!(a.left == b.left && a.right == b.right);
}

#[test]
fn a_bus_counts_in_the_cost() {
    let mut p = split(json!({}), plays(line()));
    // Both envelopes alike, so that a voice lasts as long on either output.
    p["instrument"]["voice_nodes"][2]["params"] =
        p["instrument"]["voice_nodes"][3]["params"].clone();
    let two = render(&p).report.cost;
    // A second name of the first output is no second one.
    p["instrument"]["voice_buses"]["sub"] = json!("body");
    let one = render(&p).report.cost;
    assert!(two.estimated_seconds > one.estimated_seconds);
    // At least 2 s at 96 kHz of two 32-bit samples.
    assert!(two.memory_bytes >= one.memory_bytes + 1_536_000);
}

#[test]
fn variants_and_locks_leave_the_buses_alone() {
    let r = Registry::standard();
    let base = Patch::from_json(&split(json!({}), plays(line()))).unwrap();
    let set = |v: Value, locks: &[&str]| {
        let locks: Vec<String> = locks.iter().map(|l| (*l).to_string()).collect();
        base.with(v.as_object().unwrap(), &locks)
    };
    let (v, _) = set(json!({"low.level_db": -10}), &["body.*"]).unwrap();
    assert_eq!(v.instrument.voice_buses, base.instrument.voice_buses);
    v.plan(&r).unwrap();
    let e = set(json!({"low.level_db": -10}), &["low.*"]).unwrap_err();
    assert_eq!(e.issues[0].path, "low.level_db");
    for path in ["voice_buses.sub", "voices.sub"] {
        let e = set(json!({path: "body"}), &[]).unwrap_err();
        assert_eq!(e.issues[0].path, path);
        assert!(set(json!({}), &[path]).is_err(), "{path}");
    }
    let (i, f) = base.plan(&r).unwrap().normalized();
    assert_eq!(i["voice_buses"], json!({"sub": "low"}));
    let again = render(&json!({"instrument": i, "performance": f}));
    assert!(again.left == render(&split(json!({}), plays(line()))).left);
}
