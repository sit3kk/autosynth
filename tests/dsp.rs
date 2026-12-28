//! What the sound itself must hold.
mod common;
use autosynth::Options;
use common::*;
use serde_json::{json, Value};

#[test]
fn shared_effects_pass_live_restart_and_play() {
    for effect in [
        "chorus",
        "delay",
        "reverb",
        "room",
        "compressor",
        "multiband",
        "limiter",
        "duck",
    ] {
        let p = autosynth::variant::Patch::from_json(&json!({
            "instrument":{
                "voice_nodes":[{"id":"osc","type":"osc"}],"voice_out":"osc",
                "shared_nodes":[{"id":"fx","type":effect,"inputs":{"in":"voices"}}],
                "out":"fx"
            },
            "performance":{"beats":1,"bpm":120}
        }))
        .unwrap();
        let mut live =
            autosynth::Live::prepare(&autosynth::Registry::standard(), &p, 48000).unwrap();
        let (mut l, mut r) = (vec![0.0; 4096], vec![0.0; 4096]);
        assert!(live.note_on(48, 1.0));
        live.process(&mut l, &mut r);
        assert!(l.iter().any(|&x| x != 0.0), "{effect}");
    }
}

#[test]
fn notes_are_in_tune_whatever_the_wave_and_the_rate() {
    for (wave, note, hz) in [
        ("sine", "A1", 55.0),
        ("saw", "A4", 440.0),
        ("pulse", "C6", 1046.502),
        ("triangle", "A3", 220.0),
    ] {
        for rate in [44_100, 48_000, 96_000] {
            let p = tone(
                json!({"wave": wave}),
                json!([{"bar": 0, "beat": 0, "length_beats": 3.5, "note": note}]),
            );
            let o = render_with(
                &p,
                &Options {
                    rate,
                    ..Options::default()
                },
            );
            let x = &o.left[rate as usize / 10..rate as usize];
            let c = cents(pitch(x, rate, hz), hz);
            assert!(c.abs() < 0.5, "{wave} {note} at {rate}: {c:.2} cents");
        }
    }
}

#[test]
fn the_physical_models_are_in_tune() {
    for (kind, param) in [
        ("pluck", json!({"decay_s": 8, "release_s": 8})),
        ("resonator", json!({"model": "string", "decay_s": 8})),
    ] {
        for (note, hz) in [("A2", 110.0), ("A4", 440.0), ("A5", 880.0)] {
            let mut p = tone(
                json!({}),
                json!([{"bar": 0, "beat": 0, "length_beats": 3.9, "note": note}]),
            );
            p["instrument"]["voice_nodes"][0] = json!({"id": "osc", "type": kind, "params": param});
            let o = render(&p);
            let c = cents(pitch(&o.left[9_600..72_000], 48_000, hz), hz);
            assert!(c.abs() < 4.0, "{kind} {note}: {c:.2} cents");
        }
    }
}

#[test]
fn a_loop_has_its_exact_length_and_notes_start_where_they_should() {
    for bpm in [90.0f64, 132.0, 133.37] {
        let mut p = tone(
            json!({"wave": "saw"}),
            json!([
                {"bar": 0, "beat": 0, "length_beats": 0.2, "note": "A4"},
                {"bar": 1, "beat": 2.5, "length_beats": 0.2, "note": "A4"},
                {"bar": 15, "beat": 3.75, "length_beats": 0.1, "note": "A4"}
            ]),
        );
        p["performance"]["bars"] = json!(16);
        p["performance"]["bpm"] = json!(bpm);
        p["instrument"]["voice_nodes"][1]["params"]["attack_ms"] = json!(0.1);
        let o = render(&p);
        let beat = 60.0 / bpm * 48_000.0;
        assert_eq!(o.left.len(), (64.0 * beat).round() as usize, "{bpm}");
        for at in [6.5, 63.75] {
            let want = at * beat;
            let from = want as usize - 200;
            let got = from + first_over(&o.left[from..], 0.005);
            // The decimator's own delay is taken out, to a few samples.
            assert!(
                (got as f64 - want).abs() < 12.0,
                "{bpm} beat {at}: {got} for {want:.1}"
            );
        }
    }
}

#[test]
fn a_loop_played_round_has_no_step_at_the_seam() {
    // A held chord whose release, echo and room all go over the end.
    let p = json!({
        "instrument": {
            "voice_nodes": [
                {"id": "osc", "type": "osc", "params": {"wave": "triangle"}},
                {"id": "env", "type": "adsr", "params": {"attack_ms": 20, "release_ms": 900}},
                {"id": "vca", "type": "amp", "inputs": {"in": "osc", "gain": "env"}, "params": {"level_db": -15}}
            ],
            "voice_out": "vca",
            "shared_nodes": [
                {"id": "wob", "type": "lfo", "params": {"rate_hz": 0.7}},
                {"id": "echo", "type": "delay", "inputs": {"in": "voices"}},
                {"id": "room", "type": "reverb", "inputs": {"in": "echo"}, "params": {"decay_s": 3}},
                {"id": "all", "type": "amp", "inputs": {"in": "room"}}
            ],
            "out": "all",
            "modulation": [{"from": "wob", "to": "all.level_db", "amount": 6}]
        },
        "performance": {"bars": 2, "bpm": 110, "notes": [
            {"bar": 0, "beat": 1, "length_beats": 2, "note": "A3"},
            {"bar": 1, "beat": 2, "length_beats": 2, "note": "E4"}
        ]}
    });
    let o = render(&p);
    for x in [&o.left, &o.right] {
        let n = x.len();
        // Three rounds: the second difference at a seam is like elsewhere.
        let three: Vec<f32> = x.iter().chain(x).chain(x).copied().collect();
        let bend = |i: usize| (three[i + 1] - 2.0 * three[i] + three[i - 1]).abs();
        let usual = (1..n - 1).map(bend).fold(0.0, f32::max);
        for i in [n - 1, n, 2 * n - 1, 2 * n] {
            assert!(bend(i) <= usual, "seam {} against {usual}", bend(i));
        }
        assert!(
            rms_db(&x[..480]) > -60.0,
            "the tail comes round to the start"
        );
    }
}

#[test]
fn a_cut_tail_ends_in_silence_and_a_one_shot_does_not_click() {
    let mut p = tone(
        json!({}),
        json!([{"bar": 0, "beat": 0, "length_beats": 3.99, "note": "A3"}]),
    );
    p["performance"]["bars"] = Value::Null;
    p["performance"]["beats"] = json!(4);
    p["instrument"]["voice_nodes"][1]["params"]["release_ms"] = json!(500);
    let o = render(&p);
    assert_eq!(o.left.len(), 96_000);
    assert!(o.left[95_999].abs() < 1e-3, "{}", o.left[95_999]);
}

#[test]
fn high_notes_do_not_alias() {
    // A saw at 4186 Hz: what is not a multiple of it must lie far below.
    let p = tone(
        json!({"wave": "saw"}),
        json!([{"bar": 0, "beat": 0, "length_beats": 3.9, "note": "C8"}]),
    );
    let o = render(&p);
    let x = &o.left[4_800..52_800];
    let f = pitch(x, 48_000, 4186.01);
    let top = at_hz(x, 48_000, f);
    let mut worst = -200.0f64;
    let mut hz = 60.0f64;
    while hz < 20_000.0 {
        let near = (hz / f - (hz / f).round()).abs() * f;
        if near > 20.0 {
            worst = worst.max(at_hz(x, 48_000, hz));
        }
        hz += 7.3;
    }
    println!("alias {:.1} dB under the note", top - worst);
    assert!(top - worst > 70.0, "{:.1} dB", top - worst);
}

/// A note of an osc that a second one drives through `port`.
fn driven(osc: Value, port: &str, by: Value, note: &str) -> Value {
    let notes = json!([{"bar": 0, "beat": 0, "length_beats": 3.6, "note": note}]);
    let mut p = tone(osc, notes);
    let i = &mut p["instrument"];
    i["guard"] = json!("off");
    i["voice_nodes"][0]["inputs"][port] = json!("by");
    let by = json!({"id": "by", "type": "osc", "params": by});
    i["voice_nodes"].as_array_mut().unwrap().insert(0, by);
    p
}

/// The partials of a note over its length but the ends.
fn osc_partials(p: &Value, rate: u32, f0: f64) -> Vec<f64> {
    let o = Options {
        rate,
        ..Options::default()
    };
    let x = render_with(p, &o).left;
    let n = rate as usize;
    let x = &x[n * 3 / 10..n * 17 / 10];
    (1..8).map(|k| at_hz(x, rate, f0 * f64::from(k))).collect()
}

#[test]
fn clean_phase_modulation_has_the_partials_of_the_plain_one() {
    for (note, f0) in [("A4", 440.0), ("A6", 1760.0)] {
        for rate in [48_000, 96_000] {
            for ratio in [1, 2] {
                let of = |clean: bool| {
                    let osc = json!({"wave": "sine", "clean": clean, "pm_depth": 2});
                    let by = json!({"wave": "sine", "ratio": ratio});
                    osc_partials(&driven(osc, "pm", by, note), rate, f0)
                };
                for (k, (a, b)) in of(false).iter().zip(of(true)).enumerate() {
                    let said = format!("{note} {rate} {ratio}, partial {}: {a:.2}, {b:.2}", k + 1);
                    assert!((a - b).abs() < 0.05 || a.max(b) < -100.0, "{said}");
                }
            }
        }
    }
}

#[test]
fn clean_phase_modulation_keeps_in_step_after_a_jump_of_the_pitch() {
    let of = |clean: bool| {
        let osc = json!({"wave": "sine", "clean": clean, "pm_depth": 2});
        let mut p = driven(osc, "pm", json!({"wave": "sine", "ratio": 2}), "A6");
        let points = json!([{"beat": 0, "value": -36, "curve": "hold"}, {"beat": 0.4, "value": 0}]);
        p["performance"]["automation"] = json!([
            {"target": "osc.tune_st", "smooth_ms": 0, "points": points},
            {"target": "by.tune_st", "smooth_ms": 0, "points": points}]);
        osc_partials(&p, 48_000, 1760.0)
    };
    for (k, (a, b)) in of(false).iter().zip(of(true)).enumerate().step_by(2) {
        let said = format!("partial {}: {a:.2}, {b:.2}", k + 1);
        assert!((a - b).abs() < 0.05, "{said}");
    }
}

#[test]
fn linear_fm_has_the_partials_of_the_ideal_one() {
    use std::f64::consts::TAU;
    for (ratio, depth) in [(1.0, 2.0), (2.0, 2.0), (1.0, 5.0)] {
        let ideal: Vec<f64> = (1..8)
            .map(|k| {
                let (mut re, mut im) = (0.0, 0.0);
                for i in 0..4096 {
                    let t = TAU * f64::from(i) / 4096.0;
                    let y = (t + depth / ratio * (1.0 - (ratio * t).cos())).sin();
                    re += y * (f64::from(k) * t).cos() / 2048.0;
                    im += y * (f64::from(k) * t).sin() / 2048.0;
                }
                // The amp of the note takes 12 dB.
                20.0 * f64::hypot(re, im).max(1e-9).log10() - 12.0
            })
            .collect();
        for (note, f0) in [("A4", 440.0), ("A6", 1760.0)] {
            for rate in [48_000, 96_000] {
                let osc = json!({"wave": "sine", "fm_depth": depth});
                let p = driven(osc, "fm", json!({"wave": "sine", "ratio": ratio}), note);
                for (k, (a, b)) in osc_partials(&p, rate, f0).iter().zip(&ideal).enumerate() {
                    let said = format!("{note} {rate} {ratio}, partial {}: {a:.2}, {b:.2}", k + 1);
                    assert!((a - b).abs() < 0.2 || a.max(*b) < -100.0, "{said}");
                }
            }
        }
    }
}

/// How far the difference of an osc and one with next to no sync is under it.
fn beside_the_plain(osc: Value, note: Value) -> f64 {
    let of = |sync: f64| {
        let mut p = tone(osc.clone(), json!([note]));
        p["instrument"]["guard"] = json!("off");
        p["instrument"]["voice_nodes"][0]["params"]["sync_st"] = json!(sync);
        let r = render(&p);
        [r.left, r.right].concat()
    };
    let (a, b) = (of(0.0), of(1e-5));
    let off: Vec<f32> = a.iter().zip(&b).map(|(a, b)| a - b).collect();
    rms_db(&a) - rms_db(&off)
}

#[test]
fn a_synced_osc_is_in_step_with_a_plain_one() {
    let note = |beat: f64| json!({"bar": 0, "beat": beat, "length_beats": 2.5, "note": "A6"});
    for osc in [
        json!({"wave": "sine", "phase": 0.3}),
        json!({"wave": "sine", "phase": 0.3, "phase_mode": "free"}),
        json!({"wave": "sine", "unison": 5, "detune_cents": 30, "spread": 0.7}),
        json!({"wave": "triangle", "unison": 4, "detune_cents": 9, "phase_mode": "free"}),
    ] {
        let under = beside_the_plain(osc.clone(), note(0.63));
        assert!(under > 40.0, "{osc}: {under:.1} dB");
    }
}

#[test]
fn feedback_makes_the_same_partials_with_sync() {
    let second = |sync: f64, feedback: f64| {
        let osc = json!({"wave": "sine", "feedback": feedback, "sync_st": sync});
        let x = render(&tone(osc, a4())).left;
        at_hz(&x[14_400..72_000], 48_000, 880.0) - at_hz(&x[14_400..72_000], 48_000, 440.0)
    };
    for feedback in [0.5, 1.0] {
        let (plain, synced) = (second(0.0, feedback), second(1e-5, feedback));
        assert!((plain - synced).abs() < 0.5, "{plain:.2}, {synced:.2}");
    }
}

#[test]
fn sync_and_fm_depth_move_within_a_block() {
    // Read once in 32 samples, they would leave sidebands around 1500 Hz.
    for (param, by) in [("sync_st", 6.0), ("fm_depth", 1.0)] {
        let mut p = driven(json!({"wave": "sine", param: 8}), "fm", json!({}), "A4");
        if param == "sync_st" {
            p["instrument"]["voice_nodes"][1]["inputs"] = json!({});
        }
        p["instrument"]["oversample"] = json!(1);
        let lfo = json!({"id": "wob", "type": "lfo", "params": {"rate_hz": 27.5}});
        p["instrument"]["voice_nodes"]
            .as_array_mut()
            .unwrap()
            .push(lfo);
        p["instrument"]["modulation"] =
            json!([{"from": "wob", "to": format!("osc.{param}"), "amount": by}]);
        let under = off_harmonic(&render(&p).left[14_400..80_000], 48_000, 27.5);
        assert!(under > 80.0, "{param}: {under:.1} dB");
    }
}

#[test]
fn sync_and_modulation_do_not_alias() {
    // Whole ratios: every partial that belongs is a multiple of the note. A depth
    // of just 1 would halt the phase on the very edge of a pulse.
    for (note, f0) in [("A2", 110.0), ("A4", 440.0), ("A6", 1760.0)] {
        let check = |osc: Value, port: &str, ratio: u32| {
            let said = format!("{note}, {osc}, {port} at {ratio}");
            let mut p = driven(osc, port, json!({"wave": "sine", "ratio": ratio}), note);
            p["instrument"]["oversample"] = json!(1);
            let under = off_harmonic(&render(&p).left[14_400..80_000], 48_000, f0);
            assert!(under > 70.0, "{said}: {under:.1} dB");
        };
        for wave in ["sine", "triangle", "saw", "pulse"] {
            for sync in [0.01, 7.0, 19.3, 31.0] {
                check(json!({"wave": wave, "sync_st": sync}), "pm", 1);
            }
            for ratio in [1, 3] {
                for depth in [1.1, 4.0, 12.0] {
                    let pm = json!({"wave": wave, "clean": true, "pm_depth": depth});
                    check(pm, "pm", ratio);
                }
                for depth in [0.5, 2.0, 6.0] {
                    check(json!({"wave": wave, "fm_depth": depth}), "fm", ratio);
                }
                let both = json!({"wave": wave, "fm_depth": 2, "sync_st": 19.3});
                check(both, "fm", ratio);
            }
        }
        // Far past where the wave would alias at the higher rate itself.
        for wave in ["sine", "triangle", "saw", "pulse"] {
            for sync in [0.0, 19.3, 31.0, 45.0, 60.0] {
                let far = json!({"wave": wave, "fm_depth": 16, "sync_st": sync});
                check(far, "fm", 3);
            }
        }
    }
}

#[test]
fn sync_and_fm_keep_the_pitch() {
    for rate in [22_050, 48_000, 96_000] {
        for (note, hz) in [("A1", 55.0), ("A3", 220.0), ("A5", 880.0), ("A7", 3520.0)] {
            let check = |osc: Value| {
                let said = format!("{note} at {rate}, {osc}");
                let p = driven(osc, "fm", json!({"wave": "sine", "ratio": 2}), note);
                let o = Options {
                    rate,
                    ..Options::default()
                };
                let r = rate as usize;
                let x = &render_with(&p, &o).left[r * 3 / 10..r * 17 / 10];
                assert!(at_hz(x, rate, hz) > -60.0, "{said}: no such partial");
                let off = off_pitch(x, rate, hz);
                assert!(off.abs() < 0.1, "{said}: {off:.3} cents");
            };
            for wave in ["sine", "saw"] {
                check(json!({"wave": wave, "sync_st": 7}));
                for depth in [0.0, 0.5, 2.0, 8.0] {
                    check(json!({"wave": wave, "fm_depth": depth}));
                }
            }
        }
    }
}

#[test]
fn an_osc_without_sync_or_fm_is_as_it_was() {
    let plain = |more: Value| {
        let mut osc = json!({"wave": "saw", "pm_depth": 3, "unison": 3});
        osc.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        let mut p = driven(osc, "pm", json!({"wave": "sine", "ratio": 2}), "A3");
        p["instrument"]["voice_nodes"][1]["inputs"]["fm"] = json!("by");
        render(&p).left
    };
    let x = plain(json!({}));
    assert_eq!(
        x,
        plain(json!({"clean": false, "fm_depth": 0, "sync_st": 0}))
    );
    // Rendered before there were any.
    for (i, was) in [
        (5000, -0.03021813),
        (20011, 0.02233888),
        (40022, 0.1535447),
        (61033, 0.0320187),
        (80044, -0.1126675),
    ] {
        assert!((x[i] - was).abs() < 1e-5, "{i}: {} for {was}", x[i]);
    }
    assert_ne!(x, plain(json!({"clean": true})));
}

#[test]
fn the_clean_osc_is_as_loud_as_the_plain_one() {
    for wave in ["sine", "triangle", "saw", "pulse"] {
        let level = |clean: bool| {
            let osc = json!({"wave": wave, "width": 0.3, "clean": clean});
            let p = driven(osc, "pm", json!({}), "A3");
            rms_db(&render(&p).left[14_400..80_000])
        };
        let off = level(true) - level(false);
        assert!(off.abs() < 0.05, "{wave}: {off:+.3} dB");
    }
}

#[test]
fn a_jump_of_sync_or_fm_does_not_click() {
    let steepest = |x: &[f32]| {
        x.windows(2)
            .fold(0.0, |a: f32, w| a.max((w[1] - w[0]).abs()))
    };
    // The phase goes on through a jump of the depth, here at a peak of the
    // modulator: no step is steeper than those of the deep part.
    for wave in ["sine", "triangle"] {
        let mut p = driven(json!({"wave": wave}), "fm", json!({"wave": "sine"}), "A2");
        p["performance"]["automation"] = json!([{"target": "osc.fm_depth", "smooth_ms": 0,
            "points": [{"beat": 0, "value": 0, "curve": "hold"}, {"beat": 1.005, "value": 6, "curve": "hold"},
                {"beat": 2.005, "value": 0}]}]);
        let x = render(&p).left;
        let steady = steepest(&x[30_000..45_000]);
        for at in [24_000, 48_000] {
            let jump = steepest(&x[at - 300..at + 600]);
            assert!(jump < 1.05 * steady, "{wave}: {jump} against {steady}");
        }
    }
    // A saw that is swept against its sync never leaves its own height.
    let mut p = driven(json!({"wave": "saw"}), "fm", json!({}), "A2");
    p["performance"]["automation"] = json!([{"target": "osc.sync_st", "smooth_ms": 0,
        "points": [{"beat": 0, "value": 0, "curve": "hold"}, {"beat": 1, "value": 48}, {"beat": 1.5, "value": 0}]}]);
    let x = render(&p).left;
    let height = steepest(&x[10_000..23_000]);
    let swept = steepest(&x[23_000..60_000]);
    assert!(swept < 1.05 * height, "{swept} against {height}");
}

#[test]
fn sync_and_fm_stay_finite_and_a_part_is_the_whole() {
    for wave in ["sine", "triangle", "saw", "pulse"] {
        for (pitch, note) in [(-60, "A0"), (60, "A7")] {
            let osc = json!({"wave": wave, "clean": true, "fm_depth": 16, "pm_depth": 24, "sync_st": 60,
                "tune_st": pitch, "feedback": 2, "unison": 2, "spread": 1, "phase_mode": "free"});
            let mut p = driven(osc, "fm", json!({"wave": "saw", "ratio": 3}), note);
            p["instrument"]["voice_nodes"][1]["inputs"]["pm"] = json!("by");
            for rate in [22_050, 48_000, 96_000] {
                let mut o = Options {
                    rate,
                    ..Options::default()
                };
                let whole = render_with(&p, &o);
                let all = whole.left.iter().chain(&whole.right);
                assert!(all.clone().all(|x| x.abs() < 4.0), "{wave} {note} {rate}");
                o.window = Some((1.0, 1.0));
                let part = render_with(&p, &o);
                let from = rate as usize / 2;
                assert_eq!(part.left, whole.left[from..from + part.left.len()]);
                assert_eq!(part.right, whole.right[from..from + part.right.len()]);
            }
        }
    }
}

/// osc -> node -> amp, one note for 0.75 s.
fn through(wave: &str, note: &str, over: u32, node: Value) -> Vec<f32> {
    let mut p = tone(
        json!({"wave": wave}),
        json!([{"bar": 0, "beat": 0, "length_beats": 1.5, "note": note}]),
    );
    let i = &mut p["instrument"];
    i["oversample"] = json!(over);
    i["guard"] = json!("off");
    let mut node = node;
    node["id"] = json!("x");
    node["inputs"] = json!({"in": "osc"});
    i["voice_nodes"].as_array_mut().unwrap().insert(1, node);
    i["voice_nodes"][3]["inputs"]["in"] = json!("x");
    render(&p).left[4_800..28_800].to_vec()
}

/// How far the loudest alias lies under a sine at A8 after `node`.
fn alias_under(over: u32, node: Value) -> f64 {
    let x = through("sine", "A8", over, node);
    // Every partial past the top comes back at a place we can name.
    let worst = (2..200)
        .map(|k| {
            let hz = f64::from(k) * 7040.0 % 48_000.0;
            hz.min(48_000.0 - hz)
        })
        .filter(|hz| *hz < 20_000.0 && (hz / 7040.0 - (hz / 7040.0).round()).abs() > 0.01)
        .map(|hz| at_hz(&x, 48_000, hz))
        .fold(-200.0, f64::max);
    at_hz(&x, 48_000, 7040.0) - worst
}

#[test]
fn distortion_of_high_notes_does_not_alias() {
    for over in [1, 2] {
        for shape in ["tanh", "uneven", "hard", "fold", "tube", "diode", "tape"] {
            let node = json!({"type": "drive", "params": {"shape": shape, "drive_db": 24}});
            let under = alias_under(over, node);
            assert!(under > 80.0, "{shape} at {over}x: {under:.1} dB");
        }
        for circuit in ["transistor", "diode"] {
            let node = json!({"type": "ladder", "params": {"circuit": circuit,
                "drive_db": 24, "resonance": 0, "cutoff_hz": 7000}});
            let under = alias_under(over, node);
            assert!(under > 80.0, "{circuit} at {over}x: {under:.1} dB");
        }
        for mode in ["lowpass", "highpass", "bandpass"] {
            let node = json!({"type": "svf", "params": {"mode": mode,
                "drive_db": 24, "resonance": 0, "cutoff_hz": 7000}});
            let under = alias_under(over, node);
            assert!(under > 80.0, "svf {mode} at {over}x: {under:.1} dB");
        }
        for mode in ["lowpass", "highpass"] {
            let node = json!({"type": "sallen_key", "params": {"mode": mode,
                "drive_db": 24, "resonance": 0, "cutoff_hz": 7000}});
            let under = alias_under(over, node);
            assert!(under > 80.0, "sallen_key {mode} at {over}x: {under:.1} dB");
        }
    }
}

/// The shapes of `drive` with a circuit.
const CIRCUITS: [&str; 3] = ["tube", "diode", "tape"];

/// A sine through `drive`: the level of the note, then of partials 2 to 5
/// against it, all in dB.
fn partials(note: &str, hz: f64, params: Value) -> [f64; 5] {
    let x = through("sine", note, 1, json!({"type": "drive", "params": params}));
    let own = at_hz(&x, 48_000, hz);
    [1, 2, 3, 4, 5].map(|k| match k {
        1 => own,
        k => at_hz(&x, 48_000, f64::from(k) * hz) - own,
    })
}

#[test]
fn each_circuit_has_its_own_colour() {
    let at =
        |shape: &str, drive: i32| partials("A2", 110.0, json!({"shape": shape, "drive_db": drive}));
    for drive in [12, 24] {
        let [tanh, hard, uneven] = ["tanh", "hard", "uneven"].map(|s| at(s, drive));
        let [tube, diode, tape] = CIRCUITS.map(|s| at(s, drive));
        // A tube has even partials, far over those of `uneven`.
        assert!(tube[1] > -22.0 && tube[1] > uneven[1] + 15.0, "{tube:?}");
        assert!(diode[1] < -100.0 && tape[1] < -100.0);
        // A diode is the brightest, a tape the softest.
        assert!(diode[4] > hard[4] + 1.5, "{diode:?} against {hard:?}");
        assert!(tape[4] < tanh[4] - 2.0, "{tape:?} against {tanh:?}");
    }
    // The bias of a tube moves with the level: so do its even partials.
    assert!(at("tube", 12)[1] > at("tube", 0)[1] + 6.0);
}

#[test]
fn the_highs_of_each_circuit_bend_in_their_own_way() {
    // How much louder A8 comes out than A2.
    let lift = |shape: &str| {
        let [high, low] = [("A8", 7040.0), ("A2", 110.0)].map(|(note, hz)| {
            let mut p = json!({"shape": shape, "drive_db": 24});
            let bent = partials(note, hz, p.clone())[0];
            p["mix"] = json!(0);
            bent - partials(note, hz, p)[0]
        });
        high - low
    };
    for (shape, range) in [
        ("tanh", -0.2..0.2),
        ("tube", -0.5..0.5),
        ("diode", 3.0..5.0),
        ("tape", -8.0..-5.0),
    ] {
        let d = lift(shape);
        assert!(range.contains(&d), "{shape}: {d:+.2} dB");
    }
}

#[test]
fn a_circuit_keeps_its_level_and_no_dc() {
    for shape in CIRCUITS {
        let x = |drive: i32, mix: i32| {
            let node = json!({"type": "drive",
                "params": {"shape": shape, "drive_db": drive, "mix": mix}});
            through("saw", "A2", 1, node)
        };
        let clean = rms_db(&x(0, 0));
        for drive in [0, 6, 12, 24, 36] {
            let y = x(drive, 1);
            let up = rms_db(&y) - clean;
            let mean = y.iter().map(|x| f64::from(*x)).sum::<f64>() / y.len() as f64;
            assert!(
                (-2.0..1.5).contains(&up),
                "{shape}, {drive} dB: {up:+.1} dB"
            );
            assert!(mean.abs() < 1e-3, "{shape}, {drive} dB: {mean}");
        }
    }
}

#[test]
fn the_tone_tilts_round_1_khz() {
    for shape in ["tanh", "tape"] {
        for (note, hz) in [("A2", 110.0), ("A8", 7040.0)] {
            let at = |tone: f64| {
                let p = json!({"shape": shape, "drive_db": 0, "tone_db": tone});
                partials(note, hz, p)[0]
            };
            for tone in [-12.0, 12.0] {
                let d = at(tone) - at(0.0);
                // One pole at 1 kHz between the two halves.
                let (up, r) = (10f64.powf(tone / 40.0), hz / 1000.0);
                let want = 20.0 * ((1.0 / up).hypot(r * up) / 1f64.hypot(r)).log10();
                assert!(
                    (d - want).abs() < 0.1,
                    "{shape} {note}, {tone} dB: {d:+.2} for {want:+.2} dB"
                );
            }
        }
    }
}

#[test]
fn a_jump_of_a_circuit_does_not_spike() {
    let jump = |shape: &str, mix: f64, to: &str, from: f64, then: f64| {
        let mut p = tone(
            json!({"wave": "sine"}),
            json!([{"bar": 0, "beat": 0, "length_beats": 3, "note": "A2"}]),
        );
        let i = &mut p["instrument"];
        i["guard"] = json!("off");
        i["voice_nodes"].as_array_mut().unwrap().insert(
            1,
            json!({"id": "x", "type": "drive", "inputs": {"in": "osc"},
                "params": {"shape": shape, "drive_db": 24, "mix": mix}}),
        );
        i["voice_nodes"][3]["inputs"]["in"] = json!("x");
        p["performance"]["automation"] = json!([{"target": format!("x.{to}"), "smooth_ms": 0,
            "points": [{"beat": 0, "value": from, "curve": "hold"}, {"beat": 1.5, "value": then}]}]);
        let x = render(&p).left;
        let peak =
            |from: usize, to: usize| x[from..to].iter().fold(0.0, |a: f32, x| a.max(x.abs()));
        peak(35_900, 47_000) / peak(28_000, 35_800).max(peak(60_000, 71_000))
    };
    for shape in CIRCUITS {
        for (to, low, high, most) in [
            ("drive_db", 0.0, 48.0, 1.2),
            ("bias", -1.0, 1.0, 1.45),
            ("tone_db", -24.0, 24.0, 1.05),
            ("mix", 0.0, 1.0, 1.05),
        ] {
            for mix in [1.0, 0.5] {
                for (from, then) in [(low, high), (high, low)] {
                    let up = jump(shape, mix, to, from, then);
                    assert!(
                        up < most,
                        "{shape} {to} {from} to {then}, mix {mix}: {up:.2}"
                    );
                }
            }
        }
    }
}

#[test]
fn a_circuit_ends_alike_in_a_voice_and_after_it() {
    for shape in CIRCUITS {
        let [voice, shared] = [false, true].map(|shared| {
            let mut p = tone(
                json!({"wave": "sine"}),
                json!([{"bar": 0, "beat": 0, "length_beats": 1, "note": "A2"}]),
            );
            let mut node = json!({"id": "x", "type": "drive", "inputs": {"in": "vca"},
                "params": {"shape": shape, "drive_db": 24, "bias": 0.5}});
            let i = &mut p["instrument"];
            if shared {
                node["inputs"]["in"] = json!("voices");
                i["shared_nodes"] = json!([node]);
                i["out"] = json!("x");
            } else {
                i["voice_nodes"].as_array_mut().unwrap().push(node);
                i["voice_out"] = json!("x");
            }
            render(&p).left
        });
        let apart = voice
            .iter()
            .zip(&shared)
            .fold(0.0f32, |a, (x, y)| a.max((x - y).abs()));
        // A voice fades its last 5 ms, here before the drive and there after.
        assert!(apart < 5e-3, "{shape}: {apart}");
        assert!(rms_db(&voice[40_000..90_000]) < -80.0, "{shape}");
    }
}

#[test]
fn hard_driven_shapes_stay_bounded_at_every_rate() {
    for shape in ["tanh", "uneven", "hard", "fold", "tube", "diode", "tape"] {
        for rate in [22_050, 48_000, 96_000] {
            for (bias, tone_db) in [(-1.0, -24.0), (1.0, 24.0)] {
                let mut p = tone(json!({"wave": "saw"}), a4());
                p["performance"]["notes"][0]["note"] = json!("A7");
                let i = &mut p["instrument"];
                i["guard"] = json!("off");
                i["voice_nodes"].as_array_mut().unwrap().push(
                    json!({"id": "x", "type": "drive", "inputs": {"in": "osc"}, "params":
                        {"shape": shape, "drive_db": 48, "bias": bias, "tone_db": tone_db}}),
                );
                i["voice_nodes"][2]["inputs"]["in"] = json!("x");
                i["voice_nodes"].as_array_mut().unwrap().swap(2, 3);
                let options = Options {
                    rate,
                    ..Options::default()
                };
                let o = render_with(&p, &options);
                assert!(
                    o.left.iter().all(|x| x.is_finite() && x.abs() < 2.0),
                    "{shape} at {rate}"
                );
            }
        }
    }
}

/// The filters that saturate, each with its choice.
const BENT: [(&str, &str, &str); 5] = [
    ("ladder", "circuit", "transistor"),
    ("ladder", "circuit", "diode"),
    ("svf", "mode", "lowpass"),
    ("sallen_key", "mode", "lowpass"),
    ("sallen_key", "mode", "highpass"),
];

/// What `node` makes of a short knock, from 0.9 s to 1.4 s after it.
fn knocked(note: &str, node: Value) -> Vec<f32> {
    let mut p = tone(
        json!({}),
        json!([{"bar": 0, "beat": 0, "length_beats": 3, "note": note}]),
    );
    let mut node = node;
    node["id"] = json!("x");
    node["inputs"] = json!({"in": "vca"});
    let i = &mut p["instrument"];
    i["voice_nodes"] = json!([
        {"id": "osc", "type": "noise"},
        {"id": "env", "type": "adsr", "params": {"attack_ms": 0.1, "decay_ms": 2, "sustain": 0}},
        {"id": "vca", "type": "amp", "inputs": {"in": "osc", "gain": "env"}},
        node
    ]);
    i["voice_out"] = json!("x");
    render(&p).left[43_200..67_200].to_vec()
}

#[test]
fn a_filter_sings_at_its_corner() {
    for (id, key, choice) in BENT {
        for hz in [220.0, 1000.0, 4000.0, 10_000.0] {
            let mut node = json!({"type": id, "params": {"cutoff_hz": hz, "resonance": 1}});
            node["params"][key] = json!(choice);
            let x = knocked("A4", node);
            let off = cents(pitch(&x, 48_000, hz), hz);
            assert!(
                rms_db(&x) > -60.0 && off.abs() < 3.0,
                "{id} {choice} at {hz} Hz: {off:.1} cents, {:.1} dB",
                rms_db(&x)
            );
        }
    }
}

#[test]
fn a_comb_rings_in_tune() {
    for (note, hz) in [("A1", 55.0), ("A2", 110.0), ("A3", 220.0)] {
        for (feedback, down) in [(0.99, 1.0), (-0.99, 2.0)] {
            for damp in [2000, 20_000] {
                let x = knocked(
                    note,
                    json!({"type": "comb",
                    "params": {"feedback": feedback, "damp_hz": damp}}),
                );
                let off = cents(pitch(&x, 48_000, hz / down), hz / down);
                assert!(
                    off.abs() < 1.0,
                    "{note}, {feedback}, {damp} Hz: {off:.2} cents"
                );
            }
        }
    }
}

#[test]
fn a_driven_filter_keeps_its_level() {
    for (id, key, choice) in BENT {
        if choice == "highpass" {
            // What it holds back is not bent, so the drive makes it louder.
            continue;
        }
        let level = |drive: f64| {
            let mut node = json!({"type": id, "params": {"cutoff_hz": 2000, "resonance": 0, "drive_db": drive}});
            node["params"][key] = json!(choice);
            rms_db(&through("saw", "A2", 2, node))
        };
        let clean = level(0.0);
        for drive in [12.0, 24.0, 36.0] {
            let up = level(drive) - clean;
            assert!(
                (-1.0..6.0).contains(&up),
                "{id} {choice}, {drive} dB: {up:+.1} dB"
            );
        }
    }
}

#[test]
fn the_clean_part_of_a_drive_ignores_its_drive() {
    let mut p = tone(
        json!({"wave": "sine"}),
        json!([{"bar": 0, "beat": 0, "length_beats": 3, "note": "A2"}]),
    );
    let i = &mut p["instrument"];
    i["guard"] = json!("off");
    i["voice_nodes"].as_array_mut().unwrap().insert(
        1,
        json!(
        {"id": "x", "type": "drive", "inputs": {"in": "osc"}, "params": {"drive_db": 0, "mix": 0}}),
    );
    i["voice_nodes"][3]["inputs"]["in"] = json!("x");
    let still = render(&p);
    p["performance"]["automation"] = json!([{"target": "x.drive_db", "smooth_ms": 0, "points": [
        {"beat": 0, "value": 48, "curve": "hold"}, {"beat": 1.1, "value": 0, "curve": "hold"},
        {"beat": 1.6, "value": 48, "curve": "hold"}, {"beat": 2.2, "value": 0}]}]);
    let moved = render(&p);
    let off = still
        .left
        .iter()
        .zip(&moved.left)
        .map(|(a, b)| (a - b).abs())
        .fold(0.0, f32::max);

    assert!(off < 1e-5, "{off}");
}

#[test]
fn a_fall_of_the_feedback_does_not_burst() {
    for to in [0.5, 0.0, -0.99] {
        let mut p = tone(
            json!({"wave": "sine"}),
            json!([{"bar": 0, "beat": 0, "length_beats": 3, "note": "A2"}]),
        );
        let i = &mut p["instrument"];
        i["guard"] = json!("off");
        i["voice_nodes"].as_array_mut().unwrap().insert(
            1,
            json!({"id": "x", "type": "comb", "inputs": {"in": "osc"}}),
        );
        i["voice_nodes"][3]["inputs"]["in"] = json!("x");
        p["performance"]["automation"] = json!([{"target": "x.feedback", "points": [
            {"beat": 0, "value": 0.99, "curve": "hold"}, {"beat": 2, "value": to}]}]);
        let x = render(&p).left;
        let peak = |x: &[f32]| x.iter().fold(0.0, |a: f32, x| a.max(x.abs()));
        let (before, moved) = (peak(&x[40_000..47_000]), peak(&x[47_000..70_000]));
        assert!(moved < 1.1 * before, "to {to}: {moved} after {before}");
    }
}

#[test]
fn each_mode_of_the_filter_passes_what_it_says() {
    // A sine of A4; the corner moves instead.
    let level = |mode: &str, corner: f64| {
        let node = json!({"type": "svf",
            "params": {"mode": mode, "cutoff_hz": corner, "resonance": 0}});
        at_hz(&through("sine", "A4", 1, node), 48_000, 440.0)
    };
    // The curve of the input takes its part of a full sine, whatever the mode.
    let open = level("lowpass", 20_000.0);
    for (mode, under, over) in [
        ("lowpass", 0.0, -24.0),
        ("highpass", -24.0, 0.0),
        ("bandpass", -12.0, -12.0),
        ("notch", 0.0, 0.0),
    ] {
        for (corner, want) in [(1760.0, under), (440.0, -3.0), (110.0, over)] {
            let got = level(mode, corner) - open;
            let fits = if mode == "notch" && want < 0.0 {
                got < -20.0
            } else {
                (got - want).abs() < 2.5
            };
            assert!(fits, "{mode}, corner {corner} Hz: {got:.1} dB");
        }
    }
}

#[test]
fn a_filter_rings_out_after_a_short_note() {
    for node in [
        json!({"type": "svf", "params": {"cutoff_hz": 100, "resonance": 0.95}}),
        json!({"type": "comb", "params": {"feedback": 0.95}}),
    ] {
        let mut p = tone(
            json!({}),
            json!([{"bar": 0, "beat": 0, "length_beats": 0.05, "note": "A2"}]),
        );
        let mut x = node.clone();
        x["id"] = json!("x");
        x["inputs"] = json!({"in": "vca"});
        p["instrument"]["voice_nodes"][1]["params"]["release_ms"] = json!(1);
        let i = &mut p["instrument"];
        i["voice_nodes"].as_array_mut().unwrap().push(x);
        i["voice_out"] = json!("x");
        let x = render(&p).left;
        let peak = |x: &[f32]| x.iter().fold(0.0, |a: f32, x| a.max(x.abs()));
        let (top, later) = (peak(&x), peak(&x[9_600..12_000]));
        assert!(later > 0.1 * top, "{node}: {later} under {top}");
    }
}

#[test]
fn a_jump_of_the_drive_does_not_thump() {
    for (id, key, choice) in BENT {
        let mut p = tone(
            json!({"wave": "sine"}),
            json!([{"bar": 0, "beat": 0, "length_beats": 3, "note": "A2"}]),
        );
        let i = &mut p["instrument"];
        i["guard"] = json!("off");
        i["voice_nodes"].as_array_mut().unwrap().insert(
            1,
            json!({"id": "x", "type": id,
            "inputs": {"in": "osc"}, "params": {"cutoff_hz": 1000, "resonance": 0}}),
        );
        i["voice_nodes"][1]["params"][key] = json!(choice);
        i["voice_nodes"][3]["inputs"]["in"] = json!("x");
        p["performance"]["automation"] = json!([{"target": "x.drive_db", "smooth_ms": 0,
            "points": [{"beat": 0, "value": 36, "curve": "hold"}, {"beat": 1.5045, "value": 0}]}]);
        let x = render(&p).left;
        let peak =
            |from: usize, to: usize| x[from..to].iter().fold(0.0, |a: f32, x| a.max(x.abs()));
        let (jump, mut after) = (peak(35_000, 40_000), peak(48_000, 60_000));
        if choice == "highpass" {
            // The drive makes it louder: what comes before is the measure.
            after = after.max(peak(24_000, 35_000));
        }

        assert!(jump < 1.05 * after, "{id} {choice}: {jump} against {after}");
    }
}

#[test]
fn extreme_settings_stay_finite_and_under_the_ceiling() {
    // Every number of every module at both ends, on a loud source.
    use autosynth::registry::{Holds, Moves, Scope, Signal};
    let mut r = autosynth::Registry::standard();
    let square = (0..48_000).map(|i| if i % 100 < 50 { 1.0 } else { -1.0 });
    let square = autosynth::sample::Sample::new(48_000, vec![square.collect()]);
    r.add_sample("x.wav", square.unwrap()).unwrap();
    let mut tried = 0;
    for d in r.all().iter().filter(|d| d.output == Signal::Audio) {
        for high in [false, true] {
            let mut params = json!({});
            for p in &d.params {
                match &p.holds {
                    Holds::Number { min, max, .. } => {
                        // Sixteen voices of the most grains is a matter of
                        // cost, not of this test.
                        params[p.id] = json!(if high { max } else { min });
                    }
                    Holds::Choice { options, .. } => {
                        params[p.id] = json!(if high {
                            options.last()
                        } else {
                            options.first()
                        });
                    }
                    Holds::Switch { .. } => params[p.id] = json!(high),
                    Holds::Zones => {
                        params[p.id] = json!([{"sample": "x.wav", "level_db": 24}]);
                    }
                    // At the high end one that has no partial for a high note.
                    Holds::Frames if high => {
                        params[p.id] =
                            json!([{"level_db": [48]}, {"partial": [512], "level_db": [0]}]);
                    }
                    Holds::Points { .. } | Holds::Partials | Holds::Tables | Holds::Frames => {}
                }
                let _ = Moves::Fixed;
            }
            let mut inputs = json!({});
            for i in &d.inputs {
                inputs[i.id] = json!(if i.signal == Signal::Audio {
                    "src"
                } else {
                    "env"
                });
            }
            let node = json!({"id": "x", "type": d.id, "inputs": inputs, "params": params});
            let mut voice = vec![
                json!({"id": "src", "type": "osc", "params": {"wave": "saw"}}),
                json!({"id": "env", "type": "adsr", "params": {"release_ms": 20}}),
                json!({"id": "vca", "type": "amp", "inputs": {"in": "src", "gain": "env"}}),
            ];
            let mut inst = json!({"voice_out": "vca"});
            if d.scope == Scope::Shared {
                let mut n = node;
                n["inputs"] = json!({"in": "voices"});
                inst["shared_nodes"] = json!([n]);
                inst["out"] = json!("x");
            } else {
                voice.push(node);
                voice[2]["inputs"]["in"] = json!("x");
            }
            inst["voice_nodes"] = json!(voice);
            let p = json!({"instrument": inst, "performance": {"bars": 1, "bpm": 200, "notes": [
                {"bar": 0, "beat": 0, "length_beats": 1.5, "note": "A1"}, {"bar": 0, "beat": 2, "length_beats": 1, "note": "A7"}]}});
            let plan = autosynth::variant::Patch::from_json(&p).unwrap();
            let o = plan.plan(&r).unwrap().render(&Default::default()).unwrap();
            tried += 1;
            for x in o.left.iter().chain(&o.right) {
                assert!(x.is_finite() && x.abs() <= 0.8913, "{} {high}: {x}", d.id);
            }
        }
    }
    assert!(tried >= 30, "{tried}");
}

#[test]
fn a_singing_filter_stays_bounded_while_its_corner_flies() {
    let p = json!({
        "instrument": {
            "voice_nodes": [
                {"id": "osc", "type": "osc", "params": {"wave": "pulse"}},
                {"id": "l", "type": "lfo", "params": {"rate_hz": 40}},
                {"id": "a", "type": "ladder", "inputs": {"in": "osc"}, "params": {"resonance": 1, "drive_db": 12}},
                {"id": "b", "type": "filter", "inputs": {"in": "a"}, "params": {"resonance": 1, "slope": "24"}},
                {"id": "env", "type": "adsr"},
                {"id": "vca", "type": "amp", "inputs": {"in": "b", "gain": "env"}, "params": {"level_db": -40}}
            ],
            "voice_out": "vca",
            "modulation": [
                {"from": "l", "to": "a.cutoff_hz", "amount": 6},
                {"from": "l", "to": "b.cutoff_hz", "amount": -6}
            ]
        },
        "performance": {"bars": 4, "bpm": 120, "notes": [{"bar": 0, "beat": 0, "length_beats": 15, "note": "A1"}]}
    });
    let o = render(&p);
    let peak = o.report.peak_before_guard_dbfs.unwrap();
    assert!(peak.is_finite() && peak < 6.0, "{peak}");
}

/// A 440 Hz sine through a filter at 1 kHz, its cutoff moved by `by`.
fn swept(kind: &str, params: Value, by: Value, amount: f64) -> Value {
    let mut p = tone(json!({"wave": "sine"}), a4());
    let i = &mut p["instrument"];
    i["guard"] = json!("off");
    let nodes = i["voice_nodes"].as_array_mut().unwrap();
    let mut f = json!({"id": "f", "type": kind, "inputs": {"in": "osc"}, "params": params});
    f["params"]["cutoff_hz"] = json!(1000);
    nodes[2]["inputs"]["in"] = json!("f");
    nodes.extend([f, by]);
    i["modulation"] = json!([{"from": "by", "to": "f.cutoff_hz", "amount": amount}]);
    p
}

fn sine_at(hz: f64) -> Value {
    json!({"id": "by", "type": "osc", "params": {"wave": "sine", "fixed_hz": hz}})
}

#[test]
fn a_cutoff_moved_by_audio_does_not_alias_and_sounds_alike_at_every_rate() {
    let hard = json!({"resonance": 0.8, "drive_db": 12});
    for (kind, params, within) in [
        ("svf", json!({}), 0.1),
        ("svf", hard.clone(), 0.1),
        ("ladder", json!({}), 0.1),
        ("ladder", json!({"circuit": "diode"}), 0.3),
        ("ladder", hard.clone(), 0.3),
        ("sallen_key", json!({}), 0.1),
        ("sallen_key", hard, 0.1),
        ("filter", json!({}), 0.8),
    ] {
        for by in [1320.0, 3080.0] {
            let p = swept(kind, params.clone(), sine_at(by), 2.0);
            let heard = |rate: u32| {
                let o = Options {
                    rate,
                    ..Options::default()
                };
                let x = render_with(&p, &o).left;
                x[rate as usize / 4..rate as usize * 5 / 4].to_vec()
            };
            let best = heard(96_000);
            // The strongest five sidebands under 8 kHz.
            let mut bands: Vec<(f64, f64)> = (-7..=7)
                .filter(|k| *k != 0)
                .map(|k| (440.0 + by * f64::from(k)).abs())
                .filter(|hz| *hz < 8000.0)
                .map(|hz| (hz, at_hz(&best, 96_000, hz)))
                .collect();
            bands.sort_by(|a, b| b.1.total_cmp(&a.1));
            bands.truncate(5);
            assert!(bands[0].1 > -45.0, "{kind} {by}: {bands:?}");
            for rate in [22_050, 44_100, 48_000] {
                let x = heard(rate);
                for (hz, want) in &bands {
                    let off = at_hz(&x, rate, *hz) - want;
                    assert!(
                        off.abs() < within,
                        "{kind} {params} {by} at {rate}: {hz} Hz off by {off:.2} dB"
                    );
                }
                let clean = off_harmonic(&x, rate, 440.0);
                assert!(
                    rate == 22_050 || clean > 90.0,
                    "{kind} {params} {by} at {rate}: {clean:.1}"
                );
            }
        }
    }
}

#[test]
fn via_scales_audio_on_a_cutoff() {
    for kind in ["filter", "svf", "ladder", "sallen_key"] {
        let at = |amount: f64, accent: Option<f64>| {
            let mut p = swept(kind, json!({}), sine_at(1320.0), amount);
            if let Some(a) = accent {
                p["instrument"]["modulation"][0]["via"] = json!("note.accent");
                p["performance"]["notes"][0]["accent"] = json!(a);
            }
            render(&p).left
        };
        assert!(at(2.0, Some(1.0)) == at(2.0, None), "{kind}");
        assert!(at(2.0, Some(0.5)) == at(1.0, None), "{kind}");
        let mut still = swept(kind, json!({}), sine_at(1320.0), 2.0);
        still["instrument"]["modulation"] = json!([]);
        let still = render(&still).left;
        let off = at(2.0, Some(0.0));
        let most = off.iter().zip(&still).map(|(a, b)| (a - b).abs());
        assert!(most.fold(0.0, f32::max) < 1e-5, "{kind}");
    }
}

#[test]
fn noise_on_a_cutoff_stays_finite_and_bounded() {
    for (kind, params, most) in [
        ("filter", json!({"resonance": 1}), 12.0),
        ("svf", json!({"resonance": 1, "drive_db": 36}), 0.0),
        ("svf", json!({"resonance": 1, "slope": "24"}), 0.0),
        ("ladder", json!({"resonance": 1, "drive_db": 36}), 0.0),
        ("ladder", json!({"resonance": 1, "circuit": "diode"}), 0.0),
        ("sallen_key", json!({"resonance": 1}), 0.0),
        (
            "sallen_key",
            json!({"resonance": 1, "mode": "highpass", "drive_db": 36}),
            0.0,
        ),
    ] {
        for color in ["white", "brown"] {
            let by = json!({"id": "by", "type": "noise", "params": {"color": color}});
            for amount in [12.0, -12.0] {
                let mut p = swept(kind, params.clone(), by.clone(), amount);
                p["instrument"]["voice_nodes"][0]["params"]["wave"] = json!("saw");
                for rate in [22_050, 48_000] {
                    let o = Options {
                        rate,
                        ..Options::default()
                    };
                    let peak = render_with(&p, &o).report.peak_before_guard_dbfs.unwrap();
                    assert!(peak < most, "{kind} {params} {color} at {rate}: {peak:.1}");
                }
            }
        }
    }
}

#[test]
fn audio_on_a_cutoff_counts_in_the_cost() {
    for (kind, least) in [
        ("filter", 10.0),
        ("svf", 100.0),
        ("ladder", 100.0),
        ("sallen_key", 100.0),
    ] {
        // The same nodes in both, and the amplifier ends the voice.
        let cost = |from: &str| {
            let mut p = swept(kind, json!({}), sine_at(1320.0), 1.0);
            let nodes = p["instrument"]["voice_nodes"].as_array_mut().unwrap();
            nodes[3]["inputs"]["in"] = json!(["osc", "by"]);
            nodes.push(json!({"id": "slow", "type": "lfo"}));
            let depth = json!({"from": "slow", "to": "osc.fine_cents", "amount": 1});
            let route = json!({"from": from, "to": "f.cutoff_hz", "amount": 1});
            p["instrument"]["modulation"] = json!([depth, route]);
            render(&p).report.cost
        };
        let (with, without) = (cost("by"), cost("slow"));
        assert_eq!(with.frames, without.frames);
        let more = with.estimated_seconds - without.estimated_seconds;
        let ns = more * 1e9 / with.frames as f64;
        assert!(ns > least, "{kind}: {ns:.1} ns a sample");
    }
}

#[test]
fn no_dc_and_mono_stays_mono() {
    for wave in ["saw", "pulse"] {
        let o = render(&tone(json!({"wave": wave, "width": 0.2}), a4()));
        let mean = o.left.iter().map(|x| f64::from(*x)).sum::<f64>() / o.left.len() as f64;
        assert!(mean.abs() < 1e-3, "{wave}: {mean}");
        assert!(o.report.mono && o.left == o.right);
    }
    let fm = json!({"wave": "saw", "fm_depth": 2, "sync_st": 7});
    let x = &render(&driven(fm, "fm", json!({"wave": "sine"}), "A4")).left[24_000..72_000];
    let mean = x.iter().map(|x| f64::from(*x)).sum::<f64>() / x.len() as f64;
    assert!(mean.abs() < 1e-3, "sync and fm: {mean}");
    let mut p = tone(json!({"wave": "saw"}), a4());
    p["instrument"]["voice_nodes"].as_array_mut().unwrap().push(json!(
        {"id": "d", "type": "drive", "inputs": {"in": "vca"}, "params": {"shape": "uneven", "drive_db": 20, "bias": 0.6}}));
    p["instrument"]["voice_out"] = json!("d");
    let o = render(&p);
    let mean = o.left.iter().map(|x| f64::from(*x)).sum::<f64>() / o.left.len() as f64;
    assert!(mean.abs() < 5e-3, "drive: {mean}");
}

#[test]
fn unison_spread_is_stereo_and_survives_mono() {
    let o = render(&tone(
        json!({"wave": "saw", "unison": 5, "spread": 1, "detune_cents": 15}),
        a4(),
    ));
    let m = autosynth::measure::measure(&autosynth::measure::Sound {
        rate: 48_000,
        left: &o.left,
        right: &o.right,
    });
    assert!(!o.report.mono);
    assert!(m.stereo.mono_loss_db.unwrap() < 3.0, "{:?}", m.stereo);
    // One copy with spread asked for is a sub that stays in the middle.
    assert!(
        render(&tone(json!({"wave": "sine", "spread": 1}), a4()))
            .report
            .mono
    );
}

// The last samples hold the first note's start: the filter that halves the
// rate rings a little before it.
#[test]
fn silence_is_silence() {
    let o = render(&tone(
        json!({}),
        json!([{"bar": 0, "beat": 0, "length_beats": 0.5, "note": "A4"}]),
    ));
    assert!(o.left[20_000..95_900]
        .iter()
        .chain(&o.right[20_000..95_900])
        .all(|x| x.abs() < 1e-7));
    let none = tone(json!({}), json!([]));
    let e = try_render(&none, &Options::default()).expect_err("nothing to play");
    assert_eq!(e.issues[0].path, "performance.notes");
}

#[test]
fn a_part_is_the_same_samples_as_in_the_whole() {
    for id in ["acid", "evolving_pad", "dub_stab", "electric_piano"] {
        let mut p = autosynth::presets::get(id).unwrap().patch().unwrap();
        if id == "evolving_pad" {
            p.performance.bpm = 160.0;
        }
        let r = autosynth::Registry::standard();
        let plan = p.plan(&r).unwrap();
        let whole = plan.render(&Options::default()).unwrap();
        let beat = 60.0 / p.performance.bpm * 48_000.0;
        for (from, len) in [(0.0, 1.0), (5.0, 2.0)] {
            let part = plan
                .render(&Options {
                    window: Some((from, len)),
                    ..Options::default()
                })
                .unwrap();
            let at = (from * beat).round() as usize;
            let worst = part
                .left
                .iter()
                .zip(&whole.left[at..])
                .chain(part.right.iter().zip(&whole.right[at..]))
                .map(|(a, b)| (a - b).abs())
                .fold(0.0, f32::max);
            println!("{id} from {from}: {worst:e}");
            assert!((part.left.len() as f64 - len * beat).abs() <= 1.0);
            assert!(worst < 2e-3, "{id} from {from}: {worst}");
        }
    }
}

#[test]
fn a_comb_in_the_shared_graph_starts_a_part_with_its_ring() {
    let mut p = tone(
        json!({}),
        json!([{"bar": 0, "beat": 0, "length_beats": 2, "note": "A2"}]),
    );
    p["instrument"]["guard"] = json!("off");
    p["instrument"]["shared_nodes"] = json!([{"id": "c", "type": "comb",
        "inputs": {"in": "voices"}, "params": {"tune_hz": 55, "feedback": 0.95}}]);
    p["instrument"]["out"] = json!("c");
    let whole = render(&p).left;
    let options = Options {
        window: Some((2.5, 1.0)),
        ..Options::default()
    };
    let part = render_with(&p, &options).left;
    let peak = whole.iter().fold(0.0, |a: f32, x| a.max(x.abs()));
    let off = part
        .iter()
        .zip(&whole[60_000..])
        .fold(0.0, |a: f32, (x, y)| a.max((x - y).abs()));
    assert!(off < 2e-3 * peak, "{off} under {peak}");
}

#[test]
fn an_effect_of_time_follows_the_tempo() {
    // One short note and its echo half a beat later, at two tempi.
    for bpm in [90.0, 140.0] {
        let mut p = tone(
            json!({"wave": "saw"}),
            json!([{"bar": 0, "beat": 0, "length_beats": 0.05, "note": "A4"}]),
        );
        p["performance"]["bpm"] = json!(bpm);
        p["instrument"]["shared_nodes"] = json!([{"id": "e", "type": "delay", "inputs": {"in": "voices"},
            "params": {"time_beats": 0.5, "feedback": 0, "mix": 0.5}}]);
        p["instrument"]["out"] = json!("e");
        let o = render(&p);
        let half = (0.5 * 60.0 / bpm * 48_000.0) as usize;
        let got = half - 1500 + first_over(&o.left[half - 1500..], 0.01);
        assert!(got.abs_diff(half) < 60, "{bpm}: {got} for {half}");
    }
}

#[test]
fn a_duck_dips_on_the_beat_and_on_triggers() {
    for (params, beats) in [
        (json!({"depth_db": 24}), vec![0.0, 1.0, 2.0, 3.0]),
        (json!({"on": "triggers", "depth_db": 24}), vec![0.5, 2.25]),
    ] {
        let mut p = tone(
            json!({"wave": "sine"}),
            json!([{"bar": 0, "beat": 0, "length_beats": 4, "note": "A4"}]),
        );
        p["performance"]["triggers"] = json!([0.5, 2.25]);
        p["instrument"]["shared_nodes"] =
            json!([{"id": "d", "type": "duck", "inputs": {"in": "voices"}, "params": params}]);
        p["instrument"]["out"] = json!("d");
        let o = render(&p);
        for b in beats {
            let at = (b * 24_000.0) as usize;
            let (low, high) = (
                rms_db(&o.left[at + 480..at + 1200]),
                rms_db(&o.left[at + 13_000..at + 14_000]),
            );
            // The first beat falls on the note's own start.
            if b > 0.0 {
                assert!(high - low > 18.0, "beat {b}: {low:.1} against {high:.1}");
            }
        }
    }
}

#[test]
fn automation_lands_on_its_beat_and_a_jump_can_stay_sharp() {
    for (smooth, most) in [(0.0, 60), (100.0, 6_000)] {
        let mut p = tone(
            json!({"wave": "sine"}),
            json!([{"bar": 0, "beat": 0, "length_beats": 4, "note": "A5"}]),
        );
        p["performance"]["automation"] = json!([{"target": "vca.level_db", "smooth_ms": smooth,
            "points": [{"beat": 0, "value": -60, "curve": "hold"}, {"beat": 2, "value": -6}]}]);
        let o = render(&p);
        assert!(rms_db(&o.left[40_000..47_000]) < -60.0);
        // The loop comes round from loud to quiet: look after that.
        let at = 24_000 + first_over(&o.left[24_000..], 0.4);
        assert!(at >= 47_900 && at < 48_000 + most, "{smooth} ms: {at}");
    }
}

#[test]
fn a_part_hears_a_chorus_whose_rate_moves_where_the_whole_does() {
    let mut p = tone(json!({"wave": "sine"}), a4());
    p["instrument"]["shared_nodes"] =
        json!([{"id": "chor", "type": "chorus", "inputs": {"in": "voices"}, "params": {"mix": 1}}]);
    p["instrument"]["out"] = json!("chor");
    p["performance"]["automation"] = json!([{"target": "chor.rate_hz", "points": [{"beat": 0, "value": 0.5}, {"beat": 4, "value": 6}]}]);
    for looped in [false, true] {
        p["performance"]["loop"] = json!(looped);
        let whole = render(&p);
        let part = render_with(
            &p,
            &Options {
                window: Some((1.3, 2.0)),
                ..Options::default()
            },
        );
        let pairs = whole.left[31_200..].iter().zip(&part.left);
        let apart = pairs.map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
        assert!(apart < 1e-6, "{looped}: {apart}");
    }
}

#[test]
fn a_measure_tells_dc_of_either_side_and_takes_any_rate() {
    let (l, r) = (vec![0.125; 48_000], vec![-0.125; 48_000]);
    let of = |rate| {
        autosynth::measure::measure(&autosynth::measure::Sound {
            rate,
            left: &l,
            right: &r,
        })
    };
    let dc = of(48_000).dc_dbfs.expect("both sides are off the centre");
    assert!((dc + 18.06).abs() < 0.1, "{dc}");
    for rate in [0, 1, 4] {
        let m = of(rate);
        assert_eq!(m.loudness_lufs, None);
        assert!(m.seconds.is_finite());
    }
    autosynth::wav::to_bytes(u32::MAX, &l, &r);
}

#[test]
fn even_morph_uses_the_last_pair_of_a_full_bank() {
    let play = |count: usize| {
        let mut frames = vec![json!({"level_db":[0]}); count - 2];
        frames.push(json!({"level_db":[0,-6]}));
        frames.push(json!({"level_db":[-6,0]}));
        let mut p = tone(json!({}), a4());
        p["instrument"]["voice_nodes"][0] = json!({"id":"osc","type":"wavetable",
            "params":{"morph":"even","frames":frames,"position":1.0-0.5/(count-1) as f64}});
        render(&p).left
    };
    let pair = play(2);
    let full = play(32);
    assert!(at_hz(&full[4800..24000], 48000, 880.0) > -30.0);
    assert!(pair.iter().zip(full).all(|(a, b)| (a - b).abs() < 1e-6));
}

#[test]
fn live_reset_clears_the_shared_effects() {
    for effect in [
        "chorus",
        "delay",
        "reverb",
        "room",
        "compressor",
        "multiband",
        "limiter",
        "duck",
    ] {
        let p = autosynth::variant::Patch::from_json(&json!({
            "instrument":{
                "voice_nodes":[{"id":"osc","type":"osc"}],"voice_out":"osc",
                "shared_nodes":[{"id":"fx","type":effect,"inputs":{"in":"voices"}}],
                "out":"fx"
            },
            "performance":{"beats":1,"bpm":120}
        }))
        .unwrap();
        let mut live =
            autosynth::Live::prepare(&autosynth::Registry::standard(), &p, 48000).unwrap();
        let play = |s: &mut autosynth::Live| {
            let (mut l, mut r) = (vec![0.0; 24017], vec![0.0; 24017]);
            assert!(s.note_on(48, 1.0));
            s.process(&mut l, &mut r);
            [l, r]
        };
        let fresh = play(&mut live);
        assert!(fresh[0].iter().any(|&x| x != 0.0), "{effect}");
        live.reset();
        assert!(fresh == play(&mut live), "{effect}");
    }
}

#[test]
fn a_released_voice_stops_work_when_its_only_envelope_finishes() {
    use autosynth::registry::{Io, Module, ModuleDef};
    use std::sync::atomic::{AtomicUsize, Ordering};

    static SAMPLES: AtomicUsize = AtomicUsize::new(0);
    struct Source;
    impl Module for Source {
        fn restart(&mut self, _: u64, _: f64) -> bool {
            true
        }

        fn run(&mut self, io: &mut Io) {
            SAMPLES.fetch_add(io.n, Ordering::Relaxed);
            io.out.l.fill(0.25);
        }
    }

    let mut registry = autosynth::Registry::standard();
    registry
        .register(ModuleDef {
            id: "counter",
            make: |_| Box::new(Source),
            ..ModuleDef::blank()
        })
        .unwrap();
    let mut patch = json!({
        "instrument":{
            "oversample":1, "voice":{"mode":"poly","polyphony":1},
            "voice_nodes":[
                {"id":"src","type":"counter"},
                {"id":"env","type":"adsr"},
                {"id":"out","type":"amp","inputs":{"in":"src","gain":"env"}}
            ],
            "voice_out":"out",
            "macros":[{"name":"Length","default":0,"maps":[{"to":"env.release_ms","min":5,"max":1000}]}]
        },
        "performance":{"beats":1,"bpm":120}
    });
    for bus in [false, true] {
        if bus {
            let ins = &mut patch["instrument"];
            ins["voice_nodes"].as_array_mut().unwrap().extend([
                json!({"id":"slow","type":"adsr","params":{"release_ms":500}}),
                json!({"id":"ring","type":"amp","inputs":{"in":"src","gain":"slow"}}),
            ]);
            ins["voice_buses"] = json!({"dry":"ring"});
            ins["shared_nodes"] =
                json!([{"id":"sum","type":"amp","inputs":{"in":["voices","voices.dry"]}}]);
            ins["out"] = json!("sum");
        }
        let p = autosynth::variant::Patch::from_json(&patch).unwrap();
        let mut live = autosynth::Live::prepare(&registry, &p, 48000).unwrap();
        let (mut l, mut r) = ([0.; 512], [0.; 512]);
        live.note_on(60, 1.);
        live.process(&mut l, &mut r);
        assert!(l[511] > 0.);
        live.note_off(60);
        live.process(&mut l, &mut r);
        let before = SAMPLES.load(Ordering::Relaxed);
        live.process(&mut l, &mut r);
        assert_eq!(
            SAMPLES.load(Ordering::Relaxed) - before,
            if bus { 512 } else { 0 }
        );
        assert_eq!(l[511] > 0., bus);
        live.note_on(62, 1.);
        live.process(&mut l, &mut r);
        assert!(l[511] > 0.);
    }
}

#[test]
fn resting_controls_follow_the_next_move_and_glide() {
    let play = |always_move| {
        let mut patch = json!({
            "instrument":{
                "voice":{"mode":"mono","legato":true,"glide_ms":45},
                "voice_nodes":[
                    {"id":"src","type":"osc"},
                    {"id":"tone","type":"filter","inputs":{"in":"src"}},
                    {"id":"amp","type":"amp","inputs":{"in":"tone"}}
                ],
                "voice_out":"amp",
                "shared_nodes":[
                    {"id":"press","type":"drive","params":{"shape":"tube"},"inputs":{"in":"voices"}},
                    {"id":"limit","type":"limiter","inputs":{"in":"press"}}
                ],
                "out":"limit",
                "modulation":[{"from":"note.key","to":"tone.cutoff_hz","amount":0.5}],
                "macros":[{"name":"Tone","default":0.2,"maps":[
                    {"to":"tone.cutoff_hz","min":200,"max":4000},
                    {"to":"amp.level_db","min":-18,"max":0}
                ]}]
            },
            "performance":{"beats":1,"bpm":120}
        });
        if always_move {
            // A zero route keeps the reference computing every control step.
            let ins = &mut patch["instrument"];
            ins["voice_nodes"]
                .as_array_mut()
                .unwrap()
                .push(json!({"id":"lfo","type":"lfo"}));
            for to in ["tone.cutoff_hz", "amp.level_db"] {
                ins["modulation"]
                    .as_array_mut()
                    .unwrap()
                    .push(json!({"from":"lfo","to":to,"amount":0}));
            }
        }
        let p = autosynth::variant::Patch::from_json(&patch).unwrap();
        let mut live =
            autosynth::Live::prepare(&autosynth::Registry::standard(), &p, 48000).unwrap();
        let (mut l, mut r) = (vec![0.; 9600], vec![0.; 9600]);
        live.note_on(48, 0.6);
        live.process(&mut l[..1547], &mut r[..1547]);
        assert!(live.set_macro("Tone", 0.9));
        live.process(&mut l[1547..2617], &mut r[1547..2617]);
        live.note_on(67, 1.);
        live.process(&mut l[2617..], &mut r[2617..]);
        assert!(l[5000..].iter().any(|x| x.abs() > 0.01));
        [l, r]
    };
    assert!(play(false) == play(true));
}

#[test]
fn live_echo_follows_beats_but_leaves_milliseconds_alone() {
    for beats in [0., 0.25] {
        let patch = autosynth::variant::Patch::from_json(&json!({
            "instrument":{"oversample":1,
                "voice_nodes":[{"id":"osc","type":"osc","params":{"wave":"sine","phase":0.25,"ratio":0}}],
                "voice_out":"osc",
                "shared_nodes":[{"id":"fx","type":"delay","inputs":{"in":"voices"},
                    "params":{"time_beats":beats,"time_ms":125,"mix":1,"feedback":0}}],"out":"fx"},
            "performance":{"beats":1,"bpm":120}
        })).unwrap();
        let mut s =
            autosynth::Live::prepare(&autosynth::Registry::standard(), &patch, 48000).unwrap();
        for tempo in [120., 40., 240.] {
            s.reset();
            assert!(s.set_tempo(tempo));
            assert!(!s.set_tempo(f64::NAN));
            s.note_on(60, 1.);
            let (mut l, mut r) = (vec![0.; 20000], vec![0.; 20000]);
            s.process(&mut l, &mut r);
            let delay = l.iter().position(|v| v.abs() > 0.0001).unwrap() - s.latency();
            println!("delay at {tempo} BPM, {beats} beats: {delay} frames");
            assert_eq!(
                delay,
                if beats == 0. {
                    6000
                } else {
                    (720000. / tempo) as usize
                }
            );
            assert_eq!(l, r);
        }
    }
}

#[test]
fn live_modulators_keep_phase_through_tempo_changes() {
    for (kind, params) in [("lfo", json!({"every":1})), ("points", json!({"every":1}))] {
        let patch = autosynth::variant::Patch::from_json(&json!({
            "instrument":{"oversample":1,
                "voice_nodes":[{"id":"mod","type":kind,"params":params},
                  {"id":"src","type":"osc","params":{"wave":"sine","phase":0.25,"ratio":0}},
                  {"id":"out","type":"amp","params":{"level_db":-24},"inputs":{"in":"src"}}],
                "modulation":[{"from":"mod","to":"out.level_db","amount":12}],"voice_out":"out"},
            "performance":{"beats":1,"bpm":120}
        }))
        .unwrap();
        let mut s =
            autosynth::Live::prepare(&autosynth::Registry::standard(), &patch, 48000).unwrap();
        let mut play = |tempo| {
            s.reset();
            s.set_tempo(120.);
            s.note_on(60, 1.);
            let (mut l, mut r) = (vec![0.; 19000], vec![0.; 19000]);
            s.process(&mut l[..8000], &mut r[..8000]);
            assert!(s.set_tempo(tempo));
            s.process(&mut l[8000..], &mut r[8000..]);
            l[s.latency()..].to_vec()
        };
        let slow = play(120.);
        let fast = play(240.);
        assert_eq!(&slow[..8000], &fast[..8000]);
        assert!((slow[8000] - fast[8000]).abs() < 0.0001, "{kind}");
        assert!((slow[16000] - fast[12000]).abs() < 0.0001, "{kind}");
        assert!((slow[12000] - fast[12000]).abs() > 0.001, "{kind}");
    }
}

#[test]
fn changing_tempo_only_reschedules_future_triggers() {
    for kind in ["duck", "points", "square"] {
        let control = match kind {
            "points" => json!({"id":"mod","type":"points","params":{"unit":"ms","every":1,
                "points":[{"at":0,"value":1},{"at":500,"value":0}]}}),
            _ => {
                json!({"id":"mod","type":"lfo","params":{"shape":"square","every":1,"edge_ms":200}})
            }
        };
        let mut patch = json!({
            "instrument":{"oversample":1,
                "voice_nodes":[{"id":"src","type":"osc","params":{"wave":"sine","phase":0.25,"ratio":0}}],
                "voice_out":"src","shared_nodes":[{"id":"fx","type":"duck","inputs":{"in":"voices"}}],"out":"fx"},
            "performance":{"beats":1,"bpm":120}
        });
        if kind != "duck" {
            patch["instrument"]["shared_nodes"] = json!([control,{"id":"fx","type":"amp","params":{"level_db":-24},"inputs":{"in":"voices"}}]);
            patch["instrument"]["modulation"] =
                json!([{"from":"mod","to":"fx.level_db","amount":12}]);
        }
        let p = autosynth::variant::Patch::from_json(&patch).unwrap();
        let mut s = autosynth::Live::prepare(&autosynth::Registry::standard(), &p, 48000).unwrap();
        let mut play = |tempo| {
            s.reset();
            s.set_tempo(120.);
            s.note_on(60, 1.);
            let (mut l, mut r) = (vec![0.; 19000], vec![0.; 19000]);
            s.process(&mut l[..4800], &mut r[..4800]);
            s.set_tempo(tempo);
            s.process(&mut l[4800..], &mut r[4800..]);
            l[s.latency()..].to_vec()
        };
        let a = play(120.);
        let b = play(240.);
        if kind == "square" {
            assert!((b[4832] - a[4832]).abs() < 0.002);
        } else {
            assert!(a[..14000] == b[..14000], "{kind}");
            assert!(a[15000..] != b[15000..], "{kind}");
        }
    }
}
