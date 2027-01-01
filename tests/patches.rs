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
fn a_macro_of_a_preset_is_heard_or_says_why_not() {
    let r = Registry::standard();
    let silent: Vec<String> = std::thread::scope(|s| {
        let all: Vec<_> = PRESETS
            .iter()
            .map(|p| {
                let r = &r;
                s.spawn(move || masked(r, p))
            })
            .collect();
        all.into_iter().flat_map(|t| t.join().unwrap()).collect()
    });
    assert_eq!(
        silent,
        [
            "acid Brightness",
            "pulse_bass Brightness",
            "rolling_bass Brightness",
            "vowel_lead Vowel",
            "rotor_organ Rotor",
            "bleep Overtone",
            "slow_opening_arp Open",
            "riser Rise",
            "siren Horn"
        ]
    );
}

/// The macros of a preset that change nothing as it plays its example, looked
/// for in the first beat, then in all of it; each must have its notice, and no
/// other.
fn masked(r: &Registry, p: &autosynth::presets::Preset) -> Vec<String> {
    let w = Options {
        window: Some((0.0, 1.0)),
        ..Options::default()
    };
    let patch = p.patch().unwrap();
    let plan = patch.plan(r).unwrap();
    assert!(plan.notices().is_empty(), "{}: {:?}", p.id, plan.notices());
    let base = plan.render(&w).unwrap();
    let mut out = Vec::new();
    for m in &patch.instrument.macros {
        let to = if m.default > 0.5 { 0.0 } else { 1.0 };
        let set = json!({format!("macro.{}", m.name): to});
        let v = patch.with(set.as_object().unwrap(), &[]).unwrap().0;
        let o = v.plan(r).unwrap().render(&w).unwrap();
        let mut same = o.left == base.left && o.right == base.right;
        // A later note, or a slow lfo, may be the first to show it.
        if same {
            let [a, b] = [&patch, &v].map(|x| {
                let plan = x.plan(r).unwrap();
                plan.render(&Options::default()).unwrap()
            });
            same = a.left == b.left && a.right == b.right;
        }
        let at = format!("performance.macros.{}: {to} is not heard", m.name);
        let told = o.report.notices.iter().any(|n| n.starts_with(&at));
        assert_eq!(same, told, "{} {}: {:?}", p.id, m.name, o.report.notices);
        if told {
            out.push(format!("{} {}", p.id, m.name));
        }
    }
    out
}

/// What a patch says is not heard. It must give the same samples when the
/// settings in `without` are left out.
fn unheard(v: &Value, without: &[&str]) -> Vec<String> {
    let r = Registry::standard();
    let plan = Patch::from_json(v).unwrap().plan(&r).unwrap();
    let mut less = v.clone();
    for at in without {
        let (to, field) = at.rsplit_once('/').unwrap();
        let o = less.pointer_mut(to).unwrap();
        o.as_object_mut().unwrap().remove(field).expect(at);
    }
    let (a, b) = (render(v), render(&less));
    assert!(a.left == b.left && a.right == b.right, "{without:?}");
    // Written out in full it says the same and no more.
    let (i, p) = plan.normalized();
    let full = Patch::from_json(&json!({"instrument": i, "performance": p})).unwrap();
    assert_eq!(full.plan(&r).unwrap().notices(), plan.notices());
    let heard = |n: &&String| n.contains("is not heard:");
    plan.notices().iter().filter(heard).cloned().collect()
}

#[test]
fn a_setting_that_something_else_replaces_gives_a_notice() {
    let says = |got: Vec<String>, want: &[(&str, &str)]| {
        assert_eq!(got.len(), want.len(), "{got:#?}");
        for (n, (path, word)) in got.iter().zip(want) {
            assert!(n.starts_with(path) && n.contains(word), "{n}");
        }
    };
    let vca = "/instrument/voice_nodes/2/params/level_db";
    let mut p = tone(json!({}), a4());
    p["instrument"]["macros"] = json!([{"name": "Level", "default": 0.5, "maps": [{"to": "vca.level_db", "min": -30, "max": -6}]}]);
    let vca_is = "instrument.voice_nodes[2].params.level_db: -12 ";
    says(unheard(&p, &[vca]), &[(vca_is, "set macro.Level")]);
    let mut left_out = p.clone();
    let params = &mut left_out["instrument"]["voice_nodes"][2]["params"];
    params.as_object_mut().unwrap().remove("level_db");
    says(unheard(&left_out, &[]), &[]);

    // A lane of the macro, then one of the parameter itself.
    let lane = |to: &str, a: f64, b: f64| json!([{"target": to, "points": [{"beat": 0, "value": a}, {"beat": 4, "value": b}]}]);
    p["performance"]["macros"] = json!({"Level": 0.5});
    let mut q = p.clone();
    q["performance"]["automation"] = lane("macro.Level", 0.2, 0.9);
    let stands = "/performance/macros/Level";
    says(
        unheard(&q, &[vca, stands]),
        &[
            (vca_is, "change performance.automation[0]"),
            (
                "performance.macros.Level: 0.5 ",
                "automation of macro.Level",
            ),
        ],
    );
    q["performance"]["automation"] = lane("vca.level_db", -30.0, -6.0);
    says(
        unheard(&q, &[vca, stands, "/instrument/macros"]),
        &[
            (vca_is, "the automation of vca.level_db"),
            ("instrument.macros[0].maps[0]: ", "automation[0]"),
            ("performance.macros.Level: 0.5 ", "vca.level_db"),
        ],
    );

    // One parameter in place of another.
    let mut p = tone(json!({"fixed_hz": 300, "ratio": 2}), a4());
    p["instrument"]["voice_nodes"][2]["params"]["pan"] = json!(0.1);
    let nodes = p["instrument"]["voice_nodes"].as_array_mut().unwrap();
    nodes.push(json!({"id": "slow", "type": "lfo", "params": {"every": 2, "rate_hz": 3}}));
    p["instrument"]["shared_nodes"] = json!([
        {"id": "echo", "type": "delay", "inputs": {"in": "voices"}, "params": {"time_ms": 90,
            "right_ms": 80, "right_beats": 0.5, "cross": 0.5, "ping_pong": true}},
        {"id": "dip", "type": "duck", "inputs": {"in": "echo"},
            "params": {"on": "triggers", "every_beats": 2, "offset_beats": 1}},
        {"id": "wave", "type": "lfo", "params": {"every": 4, "start": "note", "fade_in_ms": 500, "fade_from": "note"}},
        {"id": "end", "type": "amp", "inputs": {"in": "dip"}, "params": {"velocity": 0.2}}]);
    p["instrument"]["out"] = json!("end");
    p["instrument"]["modulation"] = json!([
        {"from": "slow", "to": "vca.pan", "amount": 0.5},
        {"from": "wave", "to": "end.pan", "amount": 0.5},
        {"from": "note.velocity", "to": "slow.rate_hz", "amount": 1}]);
    p["instrument"]["voice"] = json!({"legato": true, "glide_ms": 80, "glide": "always"});
    p["performance"]["triggers"] = json!([1, 3]);
    let of = |i: usize, p: &str| format!("/instrument/shared_nodes/{i}/params/{p}");
    let shared = [
        of(0, "time_ms"),
        of(0, "right_ms"),
        of(0, "cross"),
        of(1, "every_beats"),
        of(1, "offset_beats"),
        of(2, "start"),
        of(2, "fade_in_ms"),
        of(2, "fade_from"),
        of(3, "velocity"),
    ];
    let mut without = vec![
        "/instrument/voice_nodes/0/params/ratio",
        "/instrument/voice_nodes/3/params/rate_hz",
        "/instrument/voice",
    ];
    without.extend(shared.iter().map(String::as_str));
    says(
        unheard(&p, &without),
        &[
            ("instrument.voice_nodes[0].params.ratio", "`fixed_hz`"),
            ("instrument.voice_nodes[3].params.rate_hz", "`every`"),
            ("instrument.shared_nodes[0].params.cross", "`ping_pong`"),
            (
                "instrument.shared_nodes[0].params.right_ms",
                "`right_beats`",
            ),
            ("instrument.shared_nodes[0].params.time_ms", "`time_beats`"),
            ("instrument.shared_nodes[1].params.every_beats", "triggers"),
            ("instrument.shared_nodes[1].params.offset_beats", "triggers"),
            ("instrument.shared_nodes[2].params.start", "no note"),
            ("instrument.shared_nodes[2].params.fade_in_ms", "no note"),
            ("instrument.shared_nodes[2].params.fade_from", "no note"),
            ("instrument.shared_nodes[3].params.velocity", "no note"),
            ("instrument.voice.legato", "mode is poly"),
            ("instrument.voice.glide_ms", "mode is poly"),
            ("instrument.voice.glide", "mode is poly"),
            ("instrument.modulation[2]", "`every`"),
        ],
    );
    let mut p = tone(json!({}), a4());
    p["instrument"]["voice"] = json!({"mode": "mono", "polyphony": 3});
    says(
        unheard(&p, &["/instrument/voice/polyphony"]),
        &[("instrument.voice.polyphony: 3 ", "mode is mono")],
    );

    // A hammer without a tied note, and a glide that a string hears in poly.
    let mut p = tone(json!({}), a4());
    p["instrument"]["voice_nodes"][0] =
        json!({"id": "osc", "type": "pluck", "params": {"hammer": 0.5}});
    p["instrument"]["voice"] = json!({"glide_ms": 80});
    let told = |p: &Value| {
        let r = Registry::standard();
        let plan = Patch::from_json(p).unwrap().plan(&r).unwrap();
        plan.notices().join(" ")
    };
    let said = told(&p);
    assert!(said.contains("params.hammer"), "{said}");
    assert!(said.contains("voice.glide_ms"), "{said}");
    p["performance"]["notes"][0]["string"] = json!(1);
    p["performance"]["notes"][0]["slide"] = json!(true);
    let said = told(&p);
    assert!(!said.contains("params.hammer"), "{said}");
    assert!(!said.contains("voice.glide_ms"), "{said}");

    // A fade with nothing to start it again, or none to start.
    let from = "/instrument/voice_nodes/3/params/fade_from";
    for (mode, ms, from_is, said) in [
        ("poly", 300, "note", Some("mode is poly")),
        ("mono", 0, "note", Some("`fade_in_ms` is 0")),
        ("mono", 300, "note", None),
        ("poly", 300, "voice", None),
    ] {
        let mut p = tone(json!({}), a4());
        p["instrument"]["voice"] = json!({"mode": mode});
        let nodes = p["instrument"]["voice_nodes"].as_array_mut().unwrap();
        nodes.push(
            json!({"id": "vib", "type": "lfo", "params": {"fade_in_ms": ms, "fade_from": from_is}}),
        );
        p["instrument"]["modulation"] = json!([{"from": "vib", "to": "osc.tune_st", "amount": 1}]);
        let is = "instrument.voice_nodes[3].params.fade_from: \"note\" ";
        let want: Vec<(&str, &str)> = said.iter().map(|w| (is, *w)).collect();
        says(unheard(&p, &[from]), &want);
    }

    // A warp needs both of its settings.
    for (p, left_out) in [
        (
            json!({"warp_amount": 0.5}),
            Some(("warp_amount: 0.5", "`warp`")),
        ),
        (
            json!({"warp": "fold"}),
            Some(("warp: \"fold\"", "`warp_amount`")),
        ),
        (json!({"warp": "none", "warp_amount": 0}), None),
        (json!({"warp": "fold", "warp_amount": 0.5}), None),
    ] {
        let mut v = tone(json!({}), a4());
        v["instrument"]["voice_nodes"][0] = json!({"id": "osc", "type": "wavetable", "params": p});
        let notices = render(&v).report.notices;
        match left_out {
            None => assert!(notices.is_empty(), "{notices:?}"),
            Some((is, why)) => {
                assert_eq!(notices.len(), 1, "{notices:?}");
                assert!(
                    notices[0].contains(is) && notices[0].contains(why),
                    "{notices:?}"
                );
            }
        }
    }

    // An input that is not connected.
    let osc = json!({"pm_depth": 2, "clean": true, "fm_depth": 3});
    let mut p = tone(osc, a4());
    p["instrument"]["macros"] = json!([{"name": "Bend", "default": 0.5, "maps": [{"to": "osc.pm_depth", "min": 0, "max": 4}]}]);
    p["instrument"]["modulation"] = json!([{"from": "env", "to": "osc.fm_depth", "amount": 2}]);
    p["performance"]["macros"] = json!({"Bend": 0.7});
    p["performance"]["automation"] = lane("osc.fm_depth", 1.0, 4.0);
    let of = |p: &str| format!("/instrument/voice_nodes/0/params/{p}");
    let own = ["pm_depth", "clean", "fm_depth"].map(of);
    let mut without: Vec<&str> = own.iter().map(String::as_str).collect();
    without.extend([
        "/instrument/macros",
        "/instrument/modulation",
        "/performance/macros",
        "/performance/automation",
    ]);
    says(
        unheard(&p, &without),
        &[
            ("instrument.voice_nodes[0].params.clean: true ", "`pm`"),
            ("instrument.voice_nodes[0].params.fm_depth: 3 ", "`fm`"),
            ("instrument.voice_nodes[0].params.pm_depth: 2 ", "`pm`"),
            ("instrument.macros[0].maps[0]: ", "`pm`"),
            ("instrument.modulation[0]: ", "`fm`"),
            ("performance.macros.Bend: 0.7 ", "`pm`"),
            ("performance.automation[0]: ", "`fm`"),
        ],
    );
    let mut table = tone(json!({"pm_depth": 2, "fm_depth": 3}), a4());
    table["instrument"]["voice_nodes"][0]["type"] = json!("wavetable");
    says(
        unheard(&table, &[&own[0], &own[2]]),
        &[
            ("instrument.voice_nodes[0].params.fm_depth: 3 ", "`fm`"),
            ("instrument.voice_nodes[0].params.pm_depth: 2 ", "`pm`"),
        ],
    );
    // Off is what they are without the input.
    let off = json!({"pm_depth": 0, "clean": false, "fm_depth": 0});
    says(unheard(&tone(off, a4()), &without[..3]), &[]);
    // Each input is for its own.
    for (port, said) in [("pm", &["fm_depth"][..]), ("fm", &["clean", "pm_depth"])] {
        let mut p = tone(json!({"pm_depth": 2, "clean": true, "fm_depth": 3}), a4());
        p["instrument"]["voice_nodes"][0]["inputs"] = json!({port: "by"});
        let nodes = p["instrument"]["voice_nodes"].as_array_mut().unwrap();
        nodes.push(json!({"id": "by", "type": "osc", "params": {"wave": "sine"}}));
        let without: Vec<String> = said.iter().map(|p| of(p)).collect();
        let without: Vec<&str> = without.iter().map(String::as_str).collect();
        let want: Vec<(String, &str)> = said
            .iter()
            .map(|p| {
                (
                    format!("instrument.voice_nodes[0].params.{p}: "),
                    "connected",
                )
            })
            .collect();
        let want: Vec<(&str, &str)> = want.iter().map(|(p, w)| (p.as_str(), *w)).collect();
        says(unheard(&p, &without), &want);
    }

    // An automated macro that is not set stays so when written out in full.
    let mut p = tone(json!({}), a4());
    p["instrument"]["macros"] = json!([{"name": "Level", "default": 0.5, "maps": [{"to": "vca.level_db", "min": -30, "max": -6}]}]);
    p["instrument"]["voice_nodes"][2]["params"]
        .as_object_mut()
        .unwrap()
        .remove("level_db");
    p["performance"]["automation"] = lane("macro.Level", 0.2, 0.9);
    says(unheard(&p, &[]), &[]);
    let (_, full) = Patch::from_json(&p)
        .unwrap()
        .plan(&Registry::standard())
        .unwrap()
        .normalized();
    assert!(full.get("macros").is_none(), "{full}");

    // What no partial of an `additive` follows.
    let own = json!([{"ratio": 1, "decay_s": 2}, {"ratio": 3, "decay_s": 1}]);
    for (params, param, word) in [
        (
            json!({"count": 8, "partials": [{"ratio": 1}]}),
            "count: 8 ",
            "`partials` lists them",
        ),
        (
            json!({"count": 8, "tables": [{"key": "C4", "level_db": [0, -6]}]}),
            "count: 8 ",
            "`tables` lists the partials",
        ),
        (
            json!({"partials": [{"ratio": 1}], "tables": [{"key": "C4", "level_db": [0]}]}),
            "partials: ",
            "`tables` lists the partials",
        ),
        (
            json!({"decay_s": 2, "tables": [{"key": "C4", "level_db": [0], "decay_s": [3]}]}),
            "decay_s: 2 ",
            "`decay_s` of its own",
        ),
        (
            json!({"detune_cents": 9, "tables": [{"key": "C4", "level_db": [0]}]}),
            "detune_cents: 9 ",
            "there is one partial",
        ),
        (
            json!({"damping": 0.5}),
            "damping: 0.5 ",
            "`decay_s` is at its top",
        ),
        (
            json!({"decay_s": 2, "partials": own}),
            "decay_s: 2 ",
            "`decay_s` of its own",
        ),
        (json!({"motion_hz": 2}), "motion_hz: 2 ", "`motion_db` is 0"),
        (
            json!({"count": 1, "tilt_db": -6}),
            "tilt_db: -6 ",
            "no partial is above or below",
        ),
        (
            json!({"partials": [{"ratio": 1}], "stretch": 1.1}),
            "stretch: 1.1 ",
            "no partial is above or below",
        ),
        (
            json!({"partials": [{"ratio": 2}], "detune_cents": 20}),
            "detune_cents: 20 ",
            "there is one partial",
        ),
    ] {
        let mut p = tone(json!({}), a4());
        p["instrument"]["voice_nodes"][0]["type"] = json!("additive");
        p["instrument"]["voice_nodes"][0]["params"] = params;
        let at = format!(
            "/instrument/voice_nodes/0/params/{}",
            param.split(':').next().unwrap()
        );
        let path = format!("instrument.voice_nodes[0].params.{param}");
        says(unheard(&p, &[&at]), &[(&path, word)]);
        let plan = Patch::from_json(&p).unwrap();
        let (instrument, performance) = plan.plan(&Registry::standard()).unwrap().normalized();
        let full = json!({"instrument": instrument, "performance": performance});
        assert!(render(&full).left == render(&p).left, "{param}");
    }
    for kind in ["wavetable", "grains"] {
        let mut p = tone(json!({}), a4());
        let params = json!({"bank": "vowel", "frames": [{"tilt_db": -6}]});
        p["instrument"]["voice_nodes"][0] = json!({"id": "osc", "type": kind, "params": params});
        let path = "instrument.voice_nodes[0].params.bank: \"vowel\"";
        let own = "/instrument/voice_nodes/0/params/bank";
        says(unheard(&p, &[own]), &[(path, "`frames` gives the waves")]);
    }
    // Heard once each has what it needs.
    let mut p = tone(json!({}), a4());
    p["instrument"]["voice_nodes"][0]["type"] = json!("additive");
    p["instrument"]["voice_nodes"][0]["params"] = json!({"count": 8, "decay_s": 2, "damping": 0.5,
        "motion_db": 3, "motion_hz": 2});
    says(unheard(&p, &[]), &[]);
    for params in [
        json!({"count": 2, "tilt_db": -6, "stretch": 1.1, "detune_cents": 20}),
        json!({"count": 1, "tilt_db": 0, "stretch": 1, "detune_cents": 0}),
        // One that is off the pitch is tilted and stretched.
        json!({"partials": [{"ratio": 2}], "tilt_db": -6, "stretch": 1.1}),
        json!({"partials": [{"ratio": 1}, {"ratio": 2}], "tilt_db": -6, "stretch": 1.1}),
        json!({"tables": [{"key": "C4", "level_db": [0, -6]}], "tilt_db": -6, "decay_s": 2}),
    ] {
        p["instrument"]["voice_nodes"][0]["params"] = params;
        says(unheard(&p, &[]), &[]);
    }

    // A macro that raises `count` gives them partials to work on.
    p["instrument"]["voice_nodes"][0]["params"] = json!({"count": 1, "tilt_db": -6});
    p["instrument"]["macros"] = json!([{"name": "M", "default": 1, "maps": [
        {"to": "osc.count", "min": 1, "max": 8}]}]);
    for line in unheard(&p, &[]) {
        assert!(!line.contains("tilt_db"), "{line}");
    }

    // A default that a macro takes the place of is told, as any other value.
    for (kind, params, param) in [
        ("additive", json!({"count": 8, "tilt_db": 0}), "tilt_db"),
        (
            "additive",
            json!({"count": 8, "detune_cents": 0}),
            "detune_cents",
        ),
        (
            "wavetable",
            json!({"warp": "fold", "warp_amount": 0}),
            "warp_amount",
        ),
    ] {
        let mut p = tone(json!({}), a4());
        p["instrument"]["voice_nodes"][0]["type"] = json!(kind);
        p["instrument"]["voice_nodes"][0]["params"] = params;
        p["instrument"]["macros"] = json!([{"name": "M", "default": 0.5, "maps": [
            {"to": format!("osc.{param}"), "min": 0, "max": 1}]}]);
        let all = unheard(&p, &[]);
        assert!(
            all.iter()
                .any(|l| l.contains(param) && l.contains("the macro M sets it")),
            "{kind} {param}: {all:?}"
        );
    }

    for kind in ["osc", "wavetable", "grains", "additive"] {
        let mut p = tone(json!({}), a4());
        let own = "/instrument/voice_nodes/0/params/ratio";
        p["instrument"]["voice_nodes"][0]["type"] = json!(kind);
        p["instrument"]["voice_nodes"][0]["params"] = json!({"ratio": 2, "fixed_hz": 300});
        let ratio = "instrument.voice_nodes[0].params.ratio: 2 ";
        says(unheard(&p, &[own]), &[(ratio, "`fixed_hz` is above 0")]);
        // Heard for as long as the other one is at 0.
        let fixed = "/instrument/voice_nodes/0/params/fixed_hz";
        let mut q = p.clone();
        q["performance"]["automation"] = lane("osc.fixed_hz", 0.0, 300.0);
        says(
            unheard(&q, &[fixed]),
            &[(
                "instrument.voice_nodes[0].params.fixed_hz: 300 ",
                "osc.fixed_hz",
            )],
        );
        // A lane of the parameter that is replaced.
        p["performance"]["automation"] = lane("osc.ratio", 1.0, 3.0);
        says(
            unheard(&p, &[own, "/performance/automation"]),
            &[
                (ratio, "`fixed_hz` is above 0"),
                (
                    "performance.automation[0]: the lane of osc.ratio ",
                    "`fixed_hz`",
                ),
            ],
        );
    }
}

/// The edge of a jump follows the rate that is played, not the node's own.
#[test]
fn an_lfo_whose_rate_is_automated_does_not_hear_its_own() {
    let patch = |shape: &str, own: Option<f64>, by: &str| {
        let mut p = tone(json!({}), a4());
        // In a loop a steady rate draws the last value before the first.
        p["performance"]["loop"] = json!(false);
        let mut params = json!({"shape": shape, "edge_ms": 20});
        if let Some(hz) = own {
            params["rate_hz"] = json!(hz);
        }
        let nodes = p["instrument"]["voice_nodes"].as_array_mut().unwrap();
        nodes.push(json!({"id": "slow", "type": "lfo", "params": params}));
        p["instrument"]["modulation"] = json!([{"from": "slow", "to": "vca.pan", "amount": 0.9}]);
        p["instrument"]["macros"] = json!([{"name": "Rate", "default": 0.5, "maps": [{"to": "slow.rate_hz", "min": 4, "max": 12}]}]);
        let points = match by {
            "macro.Rate" => json!([{"beat": 0, "value": 0}, {"beat": 1, "value": 1}]),
            _ => json!([{"beat": 0, "value": 7}]),
        };
        match by {
            "" => p["instrument"]["macros"] = json!([]),
            _ => p["performance"]["automation"] = json!([{"target": by, "points": points}]),
        }
        render(&p)
    };
    for shape in ["saw_up", "saw_down", "square", "sample_hold"] {
        for by in ["slow.rate_hz", "macro.Rate"] {
            let left_out = patch(shape, None, by);
            for own in [0.01, 40.0] {
                let set = patch(shape, Some(own), by);
                assert!(set.left == left_out.left, "{shape}, {by}, {own}");
            }
        }
        // A lane that stands still is the rate it stands at.
        let (moved, still) = (
            patch(shape, None, "slow.rate_hz"),
            patch(shape, Some(7.0), ""),
        );
        let apart = moved.left.iter().zip(&still.left);
        let apart = apart.map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
        println!("{shape}: {apart:e}");
        assert!(apart < 1e-4, "{shape}: {apart}");
    }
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

fn names(x: &[&str]) -> Vec<String> {
    x.iter().map(|l| (*l).to_string()).collect()
}

#[test]
fn a_lock_holds_whatever_would_move_it() {
    let mut base = autosynth::presets::get("acid").unwrap().patch().unwrap();
    let points = |v: f64| json!([{"beat": 0, "value": v}]);
    let lane = |to: &str, v: f64| json!({"target": to, "points": points(v)});
    let bright = base.get("automation[0]");
    // Each lock refuses the first list, naming the word, and lets the second be.
    let try_all = |base: &Patch, lock: &str, no: &[(Value, &str)], yes: &[Value]| {
        for (set, word) in no {
            let e = base
                .with(set.as_object().unwrap(), &names(&[lock]))
                .expect_err(&format!("{lock} lets {set} through"));
            let (path, _) = set.as_object().unwrap().iter().next().unwrap();
            println!("{e}");
            assert_eq!(e.issues.len(), 1, "{e}");
            assert_eq!(&e.issues[0].path, path);
            let said = &e.issues[0].problem;
            assert!(
                said.contains(word) && said.contains(&format!("locked by `{lock}`")),
                "{lock}, {set}: {said}"
            );
        }
        for set in yes {
            let got = base.with(set.as_object().unwrap(), &names(&[lock]));
            assert!(got.is_ok(), "{lock}, {set}: {}", got.unwrap_err());
        }
    };
    let decay = "the macro Decay moves fenv.decay_ms,";
    let lanes = json!([bright, lane("fenv.sustain", 0.5)]);
    try_all(
        &base,
        "envelopes",
        &[
            (json!({"macro.Decay": 0.9}), decay),
            (json!({"macros.Decay": 0.9}), "fenv.decay_ms"),
            (json!({"macros": {"Decay": 0.9}}), "fenv.decay_ms"),
            (json!({"env.sustain": 0.1}), "it is"),
            (json!({"automation": lanes}), "fenv.sustain"),
        ],
        &[
            json!({"macro.Squeal": 0.9}),
            json!({"automation": []}),
            json!({"macros": {"Grit": 0.9}}),
            json!({"notes": [], "bpm": 90}),
        ],
    );
    for lock in ["fenv.decay_ms", "fenv.*", "fenv"] {
        let lanes = json!([bright, lane("macro.Decay", 0.5)]);
        try_all(
            &base,
            lock,
            &[
                (json!({"macro.Decay": 0.9}), decay),
                (json!({"automation": lanes}), "fenv.decay_ms"),
            ],
            &[json!({"macro.Grit": 0.9}), json!({"env.sustain": 0.1})],
        );
    }
    // One macro over two nodes.
    for lock in ["vca.level_db", "filt.*"] {
        try_all(
            &base,
            lock,
            &[(json!({"macro.Grit": 0.9}), "the macro Grit moves ")],
            &[json!({"macro.Decay": 0.9})],
        );
    }
    // What automation holds, a macro's own value does not move. What a
    // modulation adds belongs to its source.
    try_all(
        &base,
        "filt.cutoff_hz",
        &[
            (json!({"automation": []}), "filt.cutoff_hz"),
            (
                json!({"automation[0].points[1].value": 0.9}),
                "filt.cutoff_hz",
            ),
            (
                json!({"automation": [bright, lane("filt.cutoff_hz", 900.0)]}),
                "filt.cutoff_hz",
            ),
        ],
        &[
            json!({"macro.Brightness": 0.9}),
            json!({"macro.Decay": 0.9, "fenv.sustain": 0.2}),
            json!({"automation": [bright, lane("filt.resonance", 0.3)]}),
        ],
    );
    try_all(
        &base,
        "automation",
        &[
            (json!({"automation": []}), "it is"),
            (json!({"automation[0].smooth_ms": 1}), "it is"),
        ],
        &[json!({"macro.Decay": 0.9})],
    );
    for lock in ["macros", "macro.Decay", "macro.*"] {
        let lanes = json!([bright, lane("macro.Decay", 0.5)]);
        try_all(
            &base,
            lock,
            &[
                (json!({"macro.Decay": 0.9}), "it is"),
                (json!({"macros": {"Decay": 0.9}}), "macro.Decay"),
                (json!({"automation": lanes}), "macro.Decay"),
            ],
            &[json!({"env.sustain": 0.1}), json!({"bpm": 90})],
        );
    }
    let note = |b: f64, d: i32| json!({"bar": 0, "beat": b, "length_beats": 0.14, "degree": d, "octave": 1});
    base.performance.notes.truncate(2);
    let louder = json!([{"bar": 0, "beat": 0, "length_beats": 0.14, "degree": 4, "velocity": 0.3}, note(0.25, 6)]);
    let slid = json!([note(0.0, 1), {"bar": 0, "beat": 0.25, "length_beats": 0.14, "degree": 1, "slide": true}]);
    let mut strung = json!([note(0.0, 1), note(0.25, 1)]);
    strung[1]["string"] = json!(2);
    try_all(
        &base,
        "rhythm",
        &[
            (json!({"bpm": 90}), "it is"),
            (json!({"bars": 3}), "it is"),
            (json!({"notes[1].beat": 0.5}), "it is"),
            (json!({"notes": [note(0.0, 1), note(0.5, 1)]}), "places"),
            (json!({"notes": slid}), "places"),
            (json!({"notes": strung}), "places"),
        ],
        &[json!({"notes": louder}), json!({"key.root": "C"})],
    );
    let key = json!({"root": "C", "mode": "minor"});
    try_all(
        &base,
        "notes",
        &[
            (json!({"notes": louder}), "it is"),
            (json!({"notes[0].velocity": 0.2}), "it is"),
            (json!({"key": key}), "it is"),
            (json!({"bars": 3}), "it is"),
        ],
        &[json!({"bpm": 90}), json!({"macro.Decay": 0.9})],
    );
    for lock in ["notes[0]", "notes[0].degree"] {
        try_all(
            &base,
            lock,
            &[
                (json!({"notes": louder}), "notes[0]"),
                (json!({"key": key}), "the pitch of notes[0]"),
            ],
            &[json!({"notes[1].degree": 5}), json!({"bpm": 90})],
        );
    }
    try_all(
        &base,
        "notes[0].velocity",
        &[(json!({"notes": louder}), "notes[0].velocity")],
        &[json!({"key": key})],
    );
    for (lock, set) in [
        ("key", json!({"key.root": "C"})),
        ("key.root", json!({"key": key})),
        ("bpm", json!({"bpm": 90})),
        ("seed", json!({"seed": 4})),
        ("voice", json!({"voice.glide_ms": 5})),
        ("voice.glide_ms", json!({"voice.glide_ms": 5})),
        ("voice.glide_ms", json!({"voice.mode": "poly"})),
        ("voice.polyphony", json!({"voice.mode": "poly"})),
        ("automation[0]", json!({"automation": []})),
    ] {
        try_all(
            &base,
            lock,
            &[(set, "")],
            &[json!({"voice.legato": false, "gain_db": -3})][usize::from(lock == "voice")..],
        );
    }
    // Only the first of two breaks the lock, so only it is charged.
    let set = json!({"macro.Decay": 0.9, "macro.Squeal": 0.9});
    try_all(&base, "envelopes", &[(set, decay)], &[]);

    // One parameter in place of another.
    let mut p = tone(json!({}), a4());
    p["instrument"]["shared_nodes"] = json!([{"id": "echo", "type": "delay", "inputs": {"in": "voices"}, "params": {"time_beats": 0}}]);
    try_all(
        &Patch::from_json(&p).unwrap(),
        "echo.time_ms",
        &[(json!({"echo.time_beats": 0.5}), "echo.time_ms")],
        &[json!({"echo.feedback": 0.1})],
    );

    // What a duck on triggers follows.
    p["instrument"]["shared_nodes"] = json!([{"id": "dip", "type": "duck", "inputs": {"in": "voices"}, "params": {"on": "triggers"}}]);
    p["instrument"]["out"] = json!("dip");
    p["performance"]["triggers"] = json!([1]);
    let ducked = Patch::from_json(&p).unwrap();
    let moved = json!({"triggers": [2]});
    for lock in ["dip", "dip.*", "dip.on"] {
        try_all(&ducked, lock, &[(moved.clone(), "it moves triggers")], &[]);
    }
    try_all(&ducked, "dip.depth_db", &[], std::slice::from_ref(&moved));
    p["instrument"]["shared_nodes"][0]["params"]["on"] = json!("beats");
    try_all(&Patch::from_json(&p).unwrap(), "dip.*", &[], &[moved]);

    // All of a thing, and the thing.
    let looped = json!({"loop": false});
    for (lock, set, free) in [
        ("notes", looped.clone(), json!({"bpm": 90})),
        ("rhythm", looped, json!({"key.root": "C"})),
        ("notes.*", json!({"notes[1].beat": 0.5}), json!({"bpm": 90})),
        ("notes.*", json!({"notes": []}), json!({"bpm": 90})),
        (
            "notes[0].*",
            json!({"notes[0].degree": 5}),
            json!({"notes[1].degree": 5}),
        ),
        ("notes[0].*", json!({"notes": louder}), json!({"bpm": 90})),
        ("key.*", json!({"key.root": "C"}), json!({"bpm": 90})),
        ("key.*", json!({"key": key}), json!({"bpm": 90})),
        (
            "automation.*",
            json!({"automation[0].smooth_ms": 1}),
            json!({"bpm": 90}),
        ),
        (
            "automation.*",
            json!({"automation": []}),
            json!({"bpm": 90}),
        ),
        ("voice.*", json!({"voice.glide_ms": 5}), json!({"bpm": 90})),
    ] {
        try_all(&base, lock, &[(set, "")], &[free]);
    }
}

#[test]
fn a_lock_that_names_nothing_is_refused() {
    let r = Registry::standard();
    let base = autosynth::presets::get("acid").unwrap().patch().unwrap();
    for lock in [
        "",
        ".",
        ".*",
        "*",
        "melody",
        "fenv.",
        "fenv.decay",
        "fenv.decay_ms.*",
        "fenv[0]",
        "voice.",
        "voice.gliide",
        "notes[99]",
        "notes[99].*",
        "notes[0].pitch",
        "notes.degree",
        "automation[7]",
        "automation[0].points[9]",
        "key.rot",
        "bpm.x",
        "bpm.*",
        "macro.",
        "macro.Nothing",
        "rhythm.*",
    ] {
        let locks = names(&[lock]);
        let set = json!({"seed": 4});
        let e = base.with(set.as_object().unwrap(), &locks).expect_err(lock);
        assert_eq!(e.issues.len(), 1, "{e}");
        assert_eq!(e.issues[0].path, "locks");
        assert!(e.issues[0].problem.starts_with(&format!("`{lock}` names")));
        let all = Explore {
            count: 2,
            vary: vec![],
            amount: 1.0,
            seed: 1,
        };
        assert!(base.explore(&r, &all, &locks).is_err(), "{lock}");
    }
    // What is there, or may be left out.
    for lock in [
        "fenv",
        "filt.key_track",
        "voice",
        "voice.mode",
        "voice.polyphony",
        "voice.legato",
        "voice.glide",
        "notes[0].accent",
        "notes[0].note",
        "automation[0].points[1].value",
        "automation[0].smooth_ms",
        "key.mode",
        "loop",
        "beats",
        "triggers",
        "gain_db",
    ] {
        let set = json!({"macro.Squeal": 0.4});
        let got = base.with(set.as_object().unwrap(), &names(&[lock]));
        assert!(got.is_ok(), "{lock}: {}", got.unwrap_err());
    }
}

#[test]
fn a_search_leaves_out_what_would_move_a_lock_and_refuses_it_by_name() {
    let r = Registry::standard();
    let e = |vary: &[&str]| Explore {
        count: 8,
        vary: names(vary),
        amount: 1.0,
        seed: 1,
    };
    let base = autosynth::presets::get("acid").unwrap().patch().unwrap();
    let no = base
        .explore(&r, &e(&["macro.Decay"]), &names(&["envelopes"]))
        .unwrap_err()
        .to_string();
    println!("{no}");
    assert!(no.contains("the macro Decay moves fenv.decay_ms, locked by `envelopes`"));

    // A setting that is named twice counts once.
    let once = base.explore(&r, &e(&["macro.*"]), &[]).unwrap();
    for vary in [["macro.*", "macro.Decay"], ["macro.Decay", "macro.*"]] {
        assert_eq!(base.explore(&r, &e(&vary), &[]).unwrap(), once);
    }

    let mut left_out = 0;
    for p in PRESETS {
        let base = p.patch().unwrap();
        let maps = base.instrument.macros.iter().flat_map(|m| &m.maps);
        let single = maps.map(|m| m.to.as_str());
        for lock in single.chain(["envelopes", "notes", "rhythm", "automation"]) {
            let locks = names(&[lock]);
            for vary in [&[][..], &["macro.*"]] {
                // Every macro may be left out.
                let Ok(sets) = base.explore(&r, &e(vary), &locks) else {
                    continue;
                };
                for set in sets {
                    let (v, _) = base.with(&set, &locks).unwrap();
                    for m in &base.instrument.macros {
                        let path = format!("macro.{}", m.name);
                        let lanes = &base.performance.automation;
                        let still = lanes.iter().any(|l| l.target == path);
                        let touches = m.maps.iter().any(|x| {
                            let id = x.to.split('.').next().unwrap();
                            let nodes = &base.instrument.voice_nodes;
                            let kind = nodes.iter().find(|n| n.id == id).map(|n| &n.kind[..]);
                            x.to == lock
                                || lock == "envelopes" && matches!(kind, Some("adsr" | "points"))
                        });
                        if touches && !still {
                            assert_eq!(v.get(&path), base.get(&path), "{} {lock} {path}", p.id);
                            left_out += 1;
                        }
                    }
                }
            }
        }
    }
    println!("{left_out} macros left out");
    assert!(left_out > 100);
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
    let text = autosynth::FORMAT.split("## An example").nth(1).unwrap();
    let text = text.split("```json").nth(1).unwrap();
    let v: Value = serde_json::from_str(text.split("```").next().unwrap()).unwrap();
    let o = render(&v);
    assert!(rms_db(&o.left) > -40.0);
    // Its lists of names are those the code reads.
    for c in autosynth::patch::Curve::NAMES {
        assert!(autosynth::FORMAT.contains(&format!("`{c}`")), "{c}");
    }
}
