use autosynth::{presets, variant::Patch, Options, Registry};
use autosynth_web::{rendered, MOST_MEMORY, MOST_TEXT, MOST_WORK};
use serde_json::{json, Value};

fn preset(id: &str) -> Value {
    let v = presets::get(id).unwrap().value();
    json!({"instrument": v["instrument"], "performance": v["example"]})
}

fn refusal(request: &[u8]) -> String {
    match rendered(request) {
        Ok((about, _)) => panic!("not refused: {about}"),
        Err(e) => e.to_string(),
    }
}

#[test]
fn every_preset_is_within_the_limits_of_the_page() {
    let r = Registry::standard();
    let o = Options {
        most_work: MOST_WORK,
        ..Options::default()
    };
    for p in presets::PRESETS {
        let cost = p.patch().unwrap().plan(&r).unwrap().cost(&o);
        let cost = cost.unwrap_or_else(|e| panic!("{}: {e}", p.id));
        assert!(cost.memory_bytes <= MOST_MEMORY, "{}: {cost:?}", p.id);
    }
}

#[test]
fn every_preset_has_a_kind_in_the_list_of_the_page() {
    let groups = include_str!("../page/groups.js");
    for p in presets::PRESETS {
        let n = groups.matches(&format!("\"{}\"", p.id)).count();
        assert_eq!(n, 1, "{}", p.id);
    }
}

#[test]
fn every_layer_of_the_track_is_within_them_too() {
    let track: Value = serde_json::from_str(include_str!("../page/track.json")).unwrap();
    let r = Registry::standard();
    let o = Options {
        most_work: MOST_WORK,
        ..Options::default()
    };
    let mut lengths = Vec::new();
    for layer in track.as_array().unwrap() {
        let patch = Patch::from_json(&layer["patch"]).unwrap();
        let cost = patch.plan(&r).unwrap().cost(&o);
        let cost = cost.unwrap_or_else(|e| panic!("{}: {e}", layer["id"]));
        assert!(cost.memory_bytes <= MOST_MEMORY, "{}", layer["id"]);
        lengths.push(cost.frames);
    }
    assert_eq!(lengths.len(), 13);
    assert!(lengths.iter().all(|n| *n == lengths[0]), "{lengths:?}");
}

#[test]
fn the_file_is_that_of_the_engine() {
    let (about, file) = rendered(preset("dry_sub").to_string().as_bytes()).unwrap();
    let r = Registry::standard();
    let p = presets::get("dry_sub").unwrap().patch().unwrap();
    let x = p.plan(&r).unwrap().render(&Options::default()).unwrap();
    assert!(file == autosynth::wav::to_bytes(x.rate, &x.left, &x.right));
    assert_eq!(about["loop"], true);
    assert!(about["loudness_lufs"].is_f64());
}

#[test]
fn what_is_wrong_or_too_much_is_refused() {
    assert!(refusal(b"{\"instrument\": ").contains("line 1 column"));
    assert!(refusal(&vec![b' '; MOST_TEXT + 1]).contains("bytes of text"));

    let mut p = preset("acid");
    p["instrument"]["voice_nodes"][0]["type"] = json!("oscc");
    assert!(refusal(p.to_string().as_bytes()).contains("voice_nodes[0]"));

    // Each is under the limits of the engine itself.
    let mut p = preset("breathing_pad");
    p["performance"]["beats"] = json!(128);
    p["performance"]["notes"] =
        vec![json!({"bar": 0, "beat": 0, "length_beats": 128, "note": "A2"}); 8].into();
    engine_takes(&p);
    assert!(refusal(p.to_string().as_bytes()).contains("too heavy"));

    let mut p = preset("dry_sub");
    p["performance"]["bars"] = json!(60);
    p["performance"]["bpm"] = json!(125);
    let vca = p["instrument"]["voice_out"].clone();
    for k in ["a", "b", "c", "d"] {
        let nodes = p["instrument"]["voice_nodes"].as_array_mut().unwrap();
        nodes.push(json!({"id": k, "type": "amp", "inputs": {"in": vca}}));
        p["instrument"]["voice_buses"][k] = json!(k);
    }
    p["instrument"]["shared_nodes"] = json!([{"id": "all", "type": "amp",
        "inputs": {"in": ["voices", "voices.a", "voices.b", "voices.c", "voices.d"]}}]);
    p["instrument"]["out"] = json!("all");
    engine_takes(&p);
    assert!(refusal(p.to_string().as_bytes()).contains("MB of this page"));
}

fn engine_takes(p: &Value) {
    let r = Registry::standard();
    let plan = Patch::from_json(p).unwrap().plan(&r).unwrap();
    plan.cost(&Options::default()).unwrap();
}
