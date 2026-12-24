//! Notes to voices: overlap, stealing, glides, accents, phases.
mod common;
use autosynth::registry::{Ends, Io, Module, ModuleDef, PortDef};
use autosynth::variant::Patch;
use autosynth::{Options, Registry};
use common::*;
use serde_json::{json, Value};

#[test]
fn poly_steals_the_note_released_longest_ago_and_says_so() {
    let notes: Vec<_> = (0..6)
        .map(|k| json!({"bar": 0, "beat": 0.1 * f64::from(k), "length_beats": 3, "note": (["A3", "C4", "E4", "G4", "B4", "D5"][k as usize])}))
        .collect();
    let mut p = tone(json!({"wave": "sine"}), json!(notes));
    p["instrument"]["voice"] = json!({"polyphony": 4});
    let o = render(&p);
    assert_eq!(o.report.cost.voices, 4);
    assert_eq!(o.report.cost.stolen_voices, 2);
    assert!(o.report.notices.iter().any(|n| n.contains("polyphony")));
    // The two oldest are gone, the others sound.
    let x = &o.left[36_000..60_000];
    for (hz, there) in [
        (220.0, false),
        (261.63, false),
        (329.63, true),
        (587.33, true),
    ] {
        assert_eq!(at_hz(x, 48_000, hz) > -40.0, there, "{hz}");
    }
}

#[test]
fn a_steal_does_not_click() {
    let notes: Vec<_> = (0..16)
        .map(|k| json!({"bar": 0, "beat": 0.25 * f64::from(k), "length_beats": 0.25, "note": "A2"}))
        .collect();
    let mut p = tone(json!({"wave": "sine"}), json!(notes));
    p["instrument"]["voice"] = json!({"polyphony": 1});
    p["instrument"]["voice_nodes"][1]["params"]["release_ms"] = json!(300);
    let o = render(&p);
    // A 110 Hz sine at -12 dBFS moves at most 0.0036 a sample; two at once
    // and a 4 ms fade a little more.
    let step = o
        .left
        .windows(2)
        .map(|w| (w[1] - w[0]).abs())
        .fold(0.0, f32::max);
    assert!(step < 0.012, "{step}");
}

#[test]
fn a_mono_line_glides_from_note_to_note() {
    let glide = |mode: &str, slide: bool| {
        let mut p = tone(
            json!({"wave": "sine"}),
            json!([
                {"bar": 0, "beat": 0, "length_beats": 1, "note": "A3"},
                {"bar": 0, "beat": 1, "length_beats": 2, "note": "A4", "slide": slide}
            ]),
        );
        p["instrument"]["voice"] = json!({"mode": "mono", "glide_ms": 200, "glide": mode});
        let o = render(&p);
        // Crossings of zero in the first 100 ms of the second note.
        let x = &o.left[24_000 + 1_000..24_000 + 5_800];
        x.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count()
    };
    // At 440 Hz there are 44, on the way there from 220 far fewer.
    assert!(glide("slide", false) >= 43);
    assert!(glide("slide", true) <= 36, "{}", glide("slide", true));
    assert!(glide("always", false) <= 36);
}

#[test]
fn legato_keeps_the_envelope_and_a_new_note_starts_it() {
    let dip = |legato: bool| {
        let mut p = tone(
            json!({"wave": "sine"}),
            json!([
                {"bar": 0, "beat": 0, "length_beats": 2.5, "note": "A4"},
                {"bar": 0, "beat": 2, "length_beats": 1.5, "note": "C5"}
            ]),
        );
        p["instrument"]["voice"] = json!({"mode": "mono", "legato": legato});
        p["instrument"]["voice_nodes"][1]["params"] =
            json!({"attack_ms": 1, "decay_ms": 100, "sustain": 0.1, "release_ms": 10});
        let o = render(&p);
        rms_db(&o.left[48_100..49_500]) - rms_db(&o.left[44_000..47_000])
    };
    assert!(dip(true).abs() < 1.0, "{}", dip(true));
    assert!(dip(false) > 12.0, "{}", dip(false));
}

#[test]
fn a_mono_note_that_ends_gives_the_voice_back_silent() {
    let mut p = tone(
        json!({}),
        json!([{"bar": 0, "beat": 0, "length_beats": 1, "note": "A3"}, {"bar": 0, "beat": 2, "length_beats": 1, "note": "A3"}]),
    );
    p["instrument"]["voice"] = json!({"mode": "mono"});
    let o = render(&p);
    assert!(rms_db(&o.left[30_000..46_000]) < -100.0);
}

#[test]
fn velocity_and_accent_are_two_controls() {
    let mut p = tone(
        json!({"wave": "sine"}),
        json!([
            {"bar": 0, "beat": 0, "length_beats": 0.9, "note": "A4"},
            {"bar": 0, "beat": 1, "length_beats": 0.9, "note": "A4", "velocity": 0.5},
            {"bar": 0, "beat": 2, "length_beats": 0.9, "note": "A4", "accent": true}
        ]),
    );
    p["instrument"]["modulation"] =
        json!([{"from": "note.accent", "to": "vca.level_db", "amount": 6}]);
    let o = render(&p);
    let l = |b: usize| rms_db(&o.left[b * 24_000 + 2_000..b * 24_000 + 20_000]);
    assert!((l(1) - l(0) + 6.02).abs() < 0.1, "{}", l(1) - l(0));
    assert!((l(2) - l(0) - 6.0).abs() < 0.1, "{}", l(2) - l(0));
}

#[test]
fn a_reset_phase_repeats_and_a_random_one_does_not() {
    let same = |mode: &str| {
        let p = tone(
            json!({"wave": "saw", "phase_mode": mode}),
            json!([
            {"bar": 0, "beat": 0, "length_beats": 0.5, "note": "A3"}, {"bar": 0, "beat": 2, "length_beats": 0.5, "note": "A3"}]),
        );
        let o = render(&p);
        (0..12_000)
            .map(|i| (o.left[i] - o.left[48_000 + i]).abs())
            .fold(0.0, f32::max)
            < 1e-3
    };
    assert!(same("reset"));
    assert!(!same("random"));
}

#[test]
fn an_endless_mono_line_goes_round_the_loop() {
    // Held over the end into the first note again.
    let mut p = tone(
        json!({"wave": "sine"}),
        json!([
        {"bar": 0, "beat": 0, "length_beats": 2, "note": "A3"}, {"bar": 0, "beat": 2, "length_beats": 2, "note": "E4", "slide": true}]),
    );
    p["performance"]["notes"][0]["slide"] = json!(true);
    p["instrument"]["voice"] = json!({"mode": "mono", "legato": true, "glide_ms": 80});
    let o = render(&p);
    let n = o.left.len();
    assert!(
        rms_db(&o.left[..400]) > -20.0,
        "it sounds at the seam: {}",
        rms_db(&o.left[..400])
    );
    assert!((o.left[0] - o.left[n - 1]).abs() < 0.03);
}

/// Plays its control input as audio.
struct Probe;

impl Module for Probe {
    fn run(&mut self, io: &mut Io) {
        io.out.l[..io.n].copy_from_slice(&io.ports[0].l[..io.n]);
    }
}

fn probe() -> ModuleDef {
    ModuleDef {
        id: "probe",
        group: "test",
        summary: "a control as audio",
        inputs: vec![PortDef::control("in", "what is played")],
        ends: Ends::At(|_, held| held),
        cost: |_| 1.0,
        make: |_| Box::new(Probe),
        ..ModuleDef::blank()
    }
}

/// The samples of an `lfo` in a voice, one bar at 120 bpm.
fn movement(voice: Value, lfo: &Value, notes: &Value, more: Value, o: &Options) -> Vec<f32> {
    let mut r = Registry::standard();
    r.register(probe()).unwrap();
    let mut v = json!({
        "instrument": {
            "voice": voice,
            "voice_nodes": [
                {"id": "vib", "type": "lfo", "params": lfo},
                {"id": "out", "type": "probe", "inputs": {"in": "vib"}}
            ],
            "voice_out": "out", "oversample": 1, "guard": "off"
        },
        "performance": {"bars": 1, "bpm": 120, "loop": false, "gain_db": 0, "notes": notes}
    });
    let perf = v["performance"].as_object_mut().unwrap();
    perf.extend(more.as_object().unwrap().clone());
    let plan = Patch::from_json(&v).unwrap().plan(&r).unwrap();
    plan.render(o).unwrap().left
}

/// An `lfo` that rests at 1, so that what is heard of it is its fade.
fn fade(ms: f64, from: &str) -> Value {
    json!({"shape": "square", "positive": true, "start": "note", "phase": 0.1, "rate_hz": 0.01, "fade_in_ms": ms, "fade_from": from})
}

/// Four notes that overlap, the third with a slide. All but the first start
/// off the border of a block of 32, at the frames in `STARTS`.
fn line() -> Value {
    json!([
        {"bar": 0, "beat": 0, "length_beats": 1.2, "note": "A3"},
        {"bar": 0, "beat": 1.030125, "length_beats": 0.99, "note": "C4"},
        {"bar": 0, "beat": 1.93046, "length_beats": 1.05, "note": "E4", "slide": true},
        {"bar": 0, "beat": 2.90004, "length_beats": 1, "note": "G4"}
    ])
}
const STARTS: [usize; 4] = [0, 24_723, 46_331, 69_601];

/// The fade that each of `STARTS` should give: 10 ms down, `ms` up.
fn come_in(ms: f64, i: usize) -> f64 {
    let (mut left, mut from) = (0.0, 0);
    let at = |left: f64, t: usize| {
        let t = t as f64;
        (t / (ms * 48.0)).min(1.0).max(left * (1.0 - t / 480.0))
    };
    for s in STARTS.into_iter().filter(|s| *s <= i) {
        left = at(left, s - from);
        from = s;
    }
    at(left, i - from)
}

fn largest_step(x: &[f32]) -> f32 {
    let steps = x.windows(2).map(|w| (w[1] - w[0]).abs());
    steps.fold(0.0, f32::max)
}

#[test]
fn an_lfo_fades_in_again_on_every_note_of_a_mono_line() {
    for legato in [true, false] {
        let voice = json!({"mode": "mono", "legato": legato});
        let o = Options::default();
        // 600 ms is longer than the notes: the next one finds it half way.
        for ms in [200.0, 600.0, 4.0] {
            let x = movement(voice.clone(), &fade(ms, "note"), &line(), json!({}), &o);
            for (i, x) in x[..93_000].iter().enumerate() {
                let want = come_in(ms, i);
                assert!((f64::from(*x) - want).abs() < 1e-6, "{ms} {i}: {x} {want}");
            }
        }
        // By default it runs once, from the first note.
        let x = movement(voice, &fade(200.0, "voice"), &line(), json!({}), &o);
        for (i, x) in x[..93_000].iter().enumerate() {
            let want = (i as f64 / 9_600.0).min(1.0);
            assert!((f64::from(*x) - want).abs() < 1e-6, "{i}: {x} {want}");
        }
    }
}

#[test]
fn a_fade_that_starts_again_does_not_jump() {
    let voice = json!({"mode": "mono", "legato": true});
    let o = Options::default();
    let x = movement(voice.clone(), &fade(200.0, "note"), &line(), json!({}), &o);
    // All of it in 10 ms is 1/480 a sample.
    let step = largest_step(&x[..93_000]);
    assert!(x[STARTS[1]] > 0.99 && x[STARTS[1] + 480] < 0.1);
    assert!(step < 1.0 / 480.0 + 1e-6, "{step}");

    // Nor where a line that never pauses comes round.
    let round = json!([
        {"bar": 0, "beat": 0, "length_beats": 2, "note": "A3", "slide": true},
        {"bar": 0, "beat": 2, "length_beats": 2, "note": "E4", "slide": true}
    ]);
    let mut x = movement(
        voice,
        &fade(200.0, "note"),
        &round,
        json!({"loop": true}),
        &o,
    );
    assert!(x[0] > 0.99 && x[600] < 0.1, "{} {}", x[0], x[600]);
    x.push(x[0]);
    let step = largest_step(&x);
    assert!(step < 1.0 / 480.0 + 1e-6, "{step}");
}

#[test]
fn a_fade_that_starts_again_leaves_the_rest_of_the_lfo_alone() {
    let voice = json!({"mode": "mono", "legato": true});
    let lanes = json!({"automation": [
        {"target": "vib.depth", "points": [{"beat": 0, "value": 1}, {"beat": 1.5, "value": 0.2}, {"beat": 4, "value": 0.9}]},
        {"target": "vib.rate_hz", "points": [{"beat": 0, "value": 3}, {"beat": 4, "value": 9}]}
    ]});
    let play = |ms: f64, o: &Options| {
        let lfo = json!({"start": "note", "fade_in_ms": ms, "fade_from": "note"});
        movement(voice.clone(), &lfo, &line(), lanes.clone(), o)
    };
    let all = Options::default();
    let (bare, x) = (play(0.0, &all), play(200.0, &all));
    assert!(rms_db(&bare[..93_000]) > -12.0);
    for i in 0..93_000 {
        let want = f64::from(bare[i]) * come_in(200.0, i);
        assert!(
            (f64::from(x[i]) - want).abs() < 1e-6,
            "{i}: {} {want}",
            x[i]
        );
    }
    // A part is cut into other blocks than the whole.
    let part = Options {
        window: Some((0.9, 1.3)),
        ..Options::default()
    };
    let part = play(200.0, &part);
    assert!(part[..] == x[21_600..21_600 + part.len()]);
}

#[test]
fn a_fade_from_the_note_is_the_same_in_poly() {
    let voice = json!({"polyphony": 8});
    let o = Options::default();
    let mut notes = line();
    notes[2]["slide"] = json!(false);
    let play = |from: &str| movement(voice.clone(), &fade(200.0, from), &notes, json!({}), &o);
    let x = play("note");
    assert!(x == play("voice"));
    // The second note comes in from nothing, over the first.
    let at = |i: usize| f64::from(x[STARTS[1] + i]);
    assert!((at(0) - 1.0).abs() < 1e-6 && (at(960) - 1.1).abs() < 1e-6);
}
