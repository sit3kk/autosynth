//! Notes to voices: overlap, stealing, glides, accents, phases.
mod common;
use common::*;
use serde_json::json;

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
