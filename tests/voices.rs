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

/// The largest difference between what a note that starts at a beat hears of
/// an `lfo` and what one from the start hears, while both are held.
fn apart(lfo: &Value, more: &Value, beat: f64, part: Option<(f64, f64)>) -> f64 {
    let play = |beat: f64, window| {
        let note = json!([{"bar": 0, "beat": beat, "length_beats": 3.9 - beat, "note": "A3"}]);
        let o = Options {
            window,
            ..Options::default()
        };
        movement(json!({}), lfo, &note, more.clone(), &o)
    };
    let (first, late) = (play(0.0, None), play(beat, part));
    // 24,000 frames a beat.
    let from = part.map_or(0, |p| (p.0 * 24_000.0).round() as usize);
    let pairs = first[from..].iter().zip(&late).enumerate();
    let held = (beat * 24_000.0).round() as usize..93_000;
    pairs
        .filter(|(i, _)| held.contains(&(i + from)))
        .map(|(_, (a, b))| f64::from(a - b).abs())
        .fold(0.0, f64::max)
}

#[test]
fn every_note_hears_the_same_lfo_when_its_rate_moves() {
    let sweep = json!([{"beat": 0, "value": 0.7}, {"beat": 1, "value": 9, "curve": "smooth"}, {"beat": 3, "value": 2}]);
    let jumps = json!([{"beat": 0, "value": 0.01, "curve": "hold"}, {"beat": 0.7, "value": 40, "curve": "hold"}, {"beat": 2, "value": 3}]);
    for shape in ["sine", "triangle", "smooth_random"] {
        for (points, smooth) in [(&sweep, 5), (&jumps, 0)] {
            for looped in [false, true] {
                let more = json!({"loop": looped, "automation": [{"target": "vib.rate_hz", "points": points, "smooth_ms": smooth}]});
                let lfo = json!({"shape": shape});
                for beat in [0.3, 0.7001, 1.030125, 2.5] {
                    for part in [None, Some((beat + 0.2, 1.0))] {
                        let d = apart(&lfo, &more, beat, part);
                        assert!(d < 1e-6, "{shape} {looped} {beat} {part:?}: {d}");
                    }
                }
            }
        }
    }
}

/// A loop of one bar in which every note is heard for a beat after its end.
fn round(lfo: Value, instrument: Value, performance: Value, rate: u32) -> Vec<f32> {
    let mut r = Registry::standard();
    r.register(ModuleDef {
        ends: Ends::At(|_, held| held + 0.5),
        ..probe()
    })
    .unwrap();
    let mut v = json!({
        "instrument": {
            "voice_nodes": [
                {"id": "vib", "type": "lfo", "params": lfo},
                {"id": "out", "type": "probe", "inputs": {"in": "vib"}}
            ],
            "voice_out": "out", "oversample": 1, "guard": "off"
        },
        "performance": {"bars": 1, "bpm": 120, "gain_db": 0}
    });
    for (k, more) in [("instrument", instrument), ("performance", performance)] {
        let part = v[k].as_object_mut().unwrap();
        part.extend(more.as_object().unwrap().clone());
    }
    let plan = Patch::from_json(&v).unwrap().plan(&r).unwrap();
    let o = Options {
        rate,
        ..Options::default()
    };
    plan.render(&o).unwrap().left
}

#[test]
fn an_lfo_whose_rate_moves_is_the_same_over_the_seam_of_a_loop() {
    let lanes = json!([{"target": "vib.rate_hz", "points": [{"beat": 0, "value": 1}, {"beat": 4, "value": 5.3}]}]);
    let play = |notes: Value| {
        round(
            json!({}),
            json!({}),
            json!({"notes": notes, "automation": lanes}),
            48_000,
        )
    };
    let first = play(json!([{"bar": 0, "beat": 0, "length_beats": 2.9, "note": "A3"}]));
    let over = play(json!([{"bar": 0, "beat": 3, "length_beats": 1, "note": "A3"}]));
    for i in (0..23_000).chain(73_000..93_000) {
        assert!((first[i] - over[i]).abs() < 1e-6, "{i}");
    }
    // A mono line that never pauses is one voice that runs round twice.
    let slid = json!([
        {"bar": 0, "beat": 0.5, "length_beats": 2, "note": "A3", "slide": true},
        {"bar": 0, "beat": 2.5, "length_beats": 1.5, "note": "E4", "slide": true}
    ]);
    let mono = json!({"mode": "mono", "legato": true});
    let more = json!({"loop": true, "automation": lanes});
    let line = movement(mono, &json!({}), &slid, more, &Options::default());
    for i in 1_000..93_000 {
        assert!((first[i] - line[i]).abs() < 1e-6, "{i}");
    }
}

#[test]
fn a_note_that_moves_the_rate_of_an_lfo_leaves_from_where_the_song_is() {
    // A shared control that stands at 1.
    let one =
        json!([{"id": "one", "type": "points", "params": {"points": [{"at": 0, "value": 1}]}}]);
    let ways = [
        json!({"from": "note.velocity", "to": "vib.rate_hz", "amount": 1}),
        json!({"from": "note.velocity", "via": "one", "to": "vib.rate_hz", "amount": 1}),
        json!({"from": "one", "via": "note.velocity", "to": "vib.rate_hz", "amount": 1}),
    ];
    let notes = json!({"notes": [{"bar": 0, "beat": 2.75, "length_beats": 1.25, "velocity": 0.5, "note": "A3"}]});
    // 1.375 s at 2 Hz before the note; its own rate from there, over the seam
    // too.
    let starts = [("song", 2.75), ("note", 0.0)];
    for ((start, before), way) in starts.iter().flat_map(|s| ways.iter().map(move |w| (s, w))) {
        let x = round(
            json!({"rate_hz": 2, "start": start}),
            json!({"shared_nodes": one, "modulation": [way]}),
            notes.clone(),
            48_000,
        );
        for i in 0..53_000 {
            let t = i as f64 / 48_000.0;
            let want = (std::f64::consts::TAU * (before + 8f64.sqrt() * t)).sin();
            let got = f64::from(x[(66_000 + i) % 96_000]);
            assert!((got - want).abs() < 1e-3, "{start} {way} {i}: {got} {want}");
        }
    }
}

#[test]
fn an_lfo_moved_by_a_macro_and_a_shared_lfo_is_the_same_for_every_note() {
    let by = json!({
        "shared_nodes": [{"id": "slow", "type": "lfo", "params": {"every": 2}}],
        "macros": [{"name": "Rate", "default": 0, "maps": [{"to": "vib.rate_hz", "min": 1, "max": 6, "curve": 2}]}],
        "modulation": [{"from": "slow", "to": "vib.rate_hz", "amount": 1}]
    });
    let play = |beat: f64| {
        let note = json!([{"bar": 0, "beat": beat, "length_beats": 3.9 - beat, "note": "A3"}]);
        let lane = json!([{"target": "macro.Rate", "points": [{"beat": 0, "value": 0}, {"beat": 4, "value": 1}]}]);
        let more = json!({"notes": note, "automation": lane});
        round(json!({}), by.clone(), more, 48_000)
    };
    let (first, late) = (play(0.0), play(1.7));
    for i in 40_800..93_000 {
        assert!((first[i] - late[i]).abs() < 1e-6, "{i}");
    }
}

#[test]
fn notes_stay_together_over_two_minutes_of_jumps() {
    let square = |hz: f64, amount: f64, edge: f64| {
        let by = json!({
            "shared_nodes": [{"id": "sq", "type": "lfo", "params": {"shape": "square", "rate_hz": hz, "edge_ms": edge}}],
            "modulation": [{"from": "sq", "to": "vib.rate_hz", "amount": amount}]
        });
        (by, json!([]))
    };
    let points: Vec<Value> = (0..480)
        .map(|k| json!({"beat": 0.5 * f64::from(k), "value": if k % 2 == 0 { 0.01 } else { 40.0 }, "curve": "hold"}))
        .collect();
    let lanes = json!([{"target": "vib.rate_hz", "points": points, "smooth_ms": 0}]);
    let ways = [
        square(8.0, 2.0, 0.0),
        square(8.0, 2.0, 3.0),
        square(40.0, 6.0, 3.0),
        (json!({}), lanes),
    ];
    for (k, (by, lanes)) in ways.iter().enumerate() {
        for rate in [48_000, 22_050] {
            let play = |bar: u32, beat: f64| {
                let note = json!([{"bar": bar, "beat": beat, "length_beats": 239.9 - 4.0 * f64::from(bar) - beat, "note": "A3"}]);
                let more = json!({"bars": 60, "loop": false, "notes": note, "automation": lanes});
                round(json!({}), by.clone(), more, rate)
            };
            let (first, late) = (play(0, 0.0), play(57, 2.3));
            let frame = |beat: f64| (beat * 0.5 * f64::from(rate)).round() as usize;
            let held = frame(230.3)..frame(239.8);
            let far = held.map(|i| (first[i] - late[i]).abs()).fold(0.0, f32::max);
            assert!(far < 1e-6, "way {k}, {rate} Hz: {far}");
            // At most 40 Hz: no step that the rate does not explain.
            let step = largest_step(&first[..frame(239.8)]);
            let most = std::f32::consts::TAU * 40.0 / rate as f32;
            assert!(step < 1.001 * most, "way {k}, {rate} Hz: {step}");
        }
    }
}

/// Plays the length of each block it is given, against 32, or 1.
struct Blocks(bool);

impl Module for Blocks {
    fn run(&mut self, io: &mut Io) {
        let x = if self.0 { io.n as f64 / 32.0 } else { 1.0 };
        io.out.l[..io.n].fill(x);
    }
}

#[test]
fn a_voice_that_rings_past_the_end_stops_with_the_file() {
    let play = |blocks: bool, window: Option<(f64, f64)>| {
        let mut r = Registry::standard();
        r.register(ModuleDef {
            id: "blocks",
            group: "test",
            summary: "the length of a block",
            ends: Ends::At(|_, held| held + 1.0),
            make: if blocks {
                |_| Box::new(Blocks(true))
            } else {
                |_| Box::new(Blocks(false))
            },
            ..ModuleDef::blank()
        })
        .unwrap();
        let v = json!({
            "instrument": {"voice_nodes": [{"id": "b", "type": "blocks"}],
                "voice_out": "b", "oversample": 1, "guard": "off"},
            "performance": {"beats": 1, "bpm": 119, "gain_db": 0, "notes": [
                {"bar": 0, "beat": 0, "length_beats": 0.5, "note": "A3"}]}
        });
        let o = Options {
            window,
            ..Options::default()
        };
        let plan = Patch::from_json(&v).unwrap().plan(&r).unwrap();
        plan.render(&o).unwrap().left
    };
    let (x, one) = (play(true, None), play(false, None));
    // The note ends in a block of its own length, and the file does too: a
    // module that reads its controls once a block hears where that is.
    let last = 32 * ((x.len() - 12_101) / 32) + 12_101;
    let rest = (x.len() - last) as f32 / 32.0;
    assert!(rest < 1.0);
    for i in 12_101..x.len() - 1 {
        let want = if i < last { 1.0 } else { rest };
        assert!((x[i] - want * one[i]).abs() < 1e-6, "{i}: {} {want}", x[i]);
    }
    assert!(one[last] > 1e-3);
    // A part has the blocks of the whole.
    let part = play(true, Some((0.0, 0.6777)));
    let end = part.len() - 300;
    assert_eq!(part[..end], x[..end]);
    let tail = play(true, Some((0.6, 0.4)));
    assert_eq!(tail[300..], x[x.len() - tail.len() + 300..]);
}
