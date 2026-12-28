use autosynth::{presets, Live, Options, Registry};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

thread_local! { static CALLS: Cell<usize> = const { Cell::new(0) }; }
struct Count;
#[global_allocator]
static ALLOC: Count = Count;

// Count on the thread under test, including reallocations and frees.
unsafe impl GlobalAlloc for Count {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        CALLS.with(|c| c.set(c.get() + 1));
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        CALLS.with(|c| c.set(c.get() + 1));
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[test]
fn no_heap_from_first_note_through_reuse() {
    let mut refused = Vec::new();
    for preset in presets::PRESETS {
        let mut p = preset.patch().unwrap();
        p.instrument.voice.polyphony = 1;
        let mut live = match Live::prepare(&Registry::standard(), &p, 48000) {
            Ok(x) => x,
            Err(e) => {
                refused.push((preset.id, e.to_string()));
                continue;
            }
        };
        let (mut l, mut r) = ([0.0; 257], [0.0; 257]);
        CALLS.with(|c| c.set(0));
        for key in [48, 61, 72, 50] {
            assert!(live.set_tempo(f64::from(key) * 2.0));
            assert!(live.set_pitch_bend(f64::from(key) / 64.0 - 1.0));
            assert!(live.note_on(key, 0.8));
            live.process(&mut l[..57], &mut r[..57]);
            for m in &p.instrument.macros {
                assert!(live.set_macro(&m.name, 1.0));
            }
        }
        live.note_off(50);
        for _ in 0..18 {
            live.process(&mut l, &mut r);
            assert!(l.iter().chain(&r).all(|x| x.is_finite()));
        }
        live.all_notes_off();
        let calls = CALLS.with(Cell::get);
        assert_eq!(calls, 0, "{}", preset.id);
    }
    assert!(refused.is_empty(), "{refused:?}");
}

#[test]
fn events_alone_set_the_boundaries() {
    let mut p = presets::get("swarming_pluck").unwrap().patch().unwrap();
    p.instrument.voice.polyphony = 1;
    let run = |blocks: &[usize]| {
        let mut live = Live::prepare(&Registry::standard(), &p, 44100).unwrap();
        let (mut l, mut r) = (vec![0.0; 8000], vec![0.0; 8000]);
        let mut start = 0;
        for (i, end) in [1201, 1304, 1350, 4003, 8000].into_iter().enumerate() {
            if i == 4 {
                live.all_notes_off();
            } else {
                live.note_on(54 + i as u8, 0.7);
            }
            if i == 1 {
                live.set_macro(&p.instrument.macros[0].name, 0.9);
            }
            for &n in blocks.iter().cycle() {
                let to = (start + n).min(end);
                assert!(live.process(&mut l[start..to], &mut r[start..to]));
                start = to;
                if start == end {
                    break;
                }
            }
        }
        assert!(l.iter().any(|x| x.abs() > 0.01));
        (l, r)
    };
    assert_eq!(run(&[1]), run(&[128, 3, 111, 1024, 17]));
}

#[test]
fn the_same_note_after_the_reported_delay() {
    let p = autosynth::variant::Patch::from_json(&serde_json::json!({
        "instrument":{"voice_nodes":[{"id":"osc","type":"osc"},{"id":"env","type":"adsr"},
        {"id":"vca","type":"amp","inputs":{"in":"osc","gain":"env"}}],"voice_out":"vca",
        "shared_nodes":[{"id":"lim","type":"limiter","inputs":{"in":"voices"}}],"out":"lim"},
        "performance":{"beats":2,"bpm":120,"notes":[{"bar":0,"beat":0,"length_beats":0.5,"note":"C4"}]}
    })).unwrap();
    let offline = p
        .plan(&Registry::standard())
        .unwrap()
        .render(&Options::default())
        .unwrap();
    let mut live = Live::prepare(&Registry::standard(), &p, 48000).unwrap();
    let delay = live.latency();
    let (mut l, mut r) = (vec![0.0; 48000 + delay], vec![0.0; 48000 + delay]);
    live.note_on(60, 1.0);
    live.process(&mut l[..12000], &mut r[..12000]);
    live.note_off(60);
    live.process(&mut l[12000..], &mut r[12000..]);
    let peak = offline
        .left
        .iter()
        .zip(&l[delay..])
        .map(|(a, b)| (a - b).abs())
        .fold(0.0, f32::max);
    assert!(peak < 0.001, "peak {peak}");
    assert_eq!(l, r);
    assert!(!live.note_on(128, 1.0));
    assert!(!live.note_on(60, f64::NAN));
    assert!(!live.process(&mut l[..2], &mut r[..1]));
}

const _: fn() = || {
    fn send<T: Send>() {}
    send::<Live>();
};

#[test]
fn gate_fades_and_a_knob_move_do_not_step() {
    // A constant signal makes a jump at either end of a fade easy to see.
    let mut p = autosynth::variant::Patch::from_json(&serde_json::json!({
        "instrument": {
            "oversample":1, "voice":{"mode":"mono"},
            "voice_nodes":[
                {"id":"src","type":"osc","params":{"wave":"sine","phase":0.25,"ratio":0}},
                {"id":"out","type":"amp","inputs":{"in":"src"}}
            ],
            "voice_out":"out",
            "macros":[{"name":"Level","default":0,"maps":[{"to":"out.level_db","min":-12,"max":-36}]}]
        },
        "performance":{"beats":1,"bpm":120}
    })).unwrap();
    let reg = Registry::standard();
    let mut live = Live::prepare(&reg, &p, 48000).unwrap();
    let (mut l, mut r) = ([0.0; 1400], [0.0; 1400]);
    live.note_on(60, 1.0);
    live.process(&mut l[..157], &mut r[..157]);
    live.note_off(60);
    live.process(&mut l[157..317], &mut r[157..317]);
    live.note_on(60, 1.0);
    live.process(&mut l[317..600], &mut r[317..600]);
    assert!(live.set_macro("Level", 1.0));
    assert!(!live.set_macro("Level", f64::NAN));
    live.process(&mut l[600..1000], &mut r[600..1000]);
    live.all_notes_off();
    live.process(&mut l[1000..], &mut r[1000..]);
    assert!(l[120] > 0.24 && l[349] < 0.1 && l[599] > 0.24 && l[980] < 0.02);
    assert!(l[100..].windows(2).all(|x| (x[1] - x[0]).abs() < 0.01));
    assert_eq!(l[1399], 0.0);

    // Replacing two simultaneous notes must keep both new keys.
    p.instrument.voice.mode = autosynth::patch::VoiceMode::Poly;
    p.instrument.voice.polyphony = 2;
    let mut live = Live::prepare(&reg, &p, 48000).unwrap();
    for key in 60..64 {
        live.note_on(key, 1.0);
    }
    live.process(&mut l[..100], &mut r[..100]);
    live.note_off(62);
    live.note_off(63);
    live.process(&mut l[100..], &mut r[100..]);
    assert!(l[90] > 0.49 && l[500] == 0.0);
    p.instrument.macros[0].maps[0].to = "src.phase".into();
    assert!(Live::prepare(&reg, &p, 48000)
        .err()
        .unwrap()
        .to_string()
        .contains("fixed"));
}

#[test]
fn a_stolen_voice_fades_but_the_new_strike_matches_the_score() {
    let reg = Registry::standard();
    let mut p = presets::get("tambourine").unwrap().patch().unwrap();
    p.instrument.voice.polyphony = 1;
    p.performance.bpm = 120.0;
    p.performance.beats = Some(1);
    p.performance.looped = Some(false);
    p.performance.notes.truncate(2);
    for (i, n) in p.performance.notes.iter_mut().enumerate() {
        n.beat = 0.25 * i as f64;
        n.length_beats = 0.5;
        n.velocity = 1.0;
        n.accent = 1.0;
    }
    let offline = p.plan(&reg).unwrap().render(&Options::default()).unwrap();
    let mut live = Live::prepare(&reg, &p, 48000).unwrap();
    let n = 12000 + live.latency();
    let (mut l, mut r) = (vec![0.0; n], vec![0.0; n]);
    live.note_on_accent(60, 1.0, 1.0);
    live.process(&mut l[..6000], &mut r[..6000]);
    live.note_on_accent(59, 1.0, 1.0);
    live.process(&mut l[6000..], &mut r[6000..]);
    for (actual, expected) in [(&l, &offline.left), (&r, &offline.right)] {
        let peak = actual[live.latency()..]
            .iter()
            .zip(expected)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0, f32::max);
        assert!(peak < 0.001, "peak {peak}");
    }
}

#[test]
fn same_frame_events_keep_the_attack() {
    let mut p = autosynth::variant::Patch::from_json(&serde_json::json!({
        "instrument":{"oversample":1,"voice":{"mode":"mono","legato":true},
            "voice_nodes":[{"id":"osc","type":"osc"},{"id":"env","type":"adsr",
                "params":{"attack_ms":0.1,"sustain":1,"release_ms":20}},
                {"id":"out","type":"amp","inputs":{"in":"osc","gain":"env"}}],
            "voice_out":"out"},"performance":{"beats":1,"bpm":120}
    }))
    .unwrap();
    let reg = Registry::standard();
    for back in [false, true] {
        let play = |pair| {
            let mut live = Live::prepare(&reg, &p, 48000).unwrap();
            let (mut l, mut r) = ([0.0; 3000], [0.0; 3000]);
            live.note_on(60, 1.0);
            live.process(&mut l[..512], &mut r[..512]);
            live.note_off(60);
            live.process(&mut l[..400], &mut r[..400]);
            if pair {
                live.note_on(64, 1.0);
                live.note_on(67, 1.0);
                if back {
                    live.note_off(67);
                }
            } else {
                live.note_on(if back { 64 } else { 67 }, 1.0);
            }
            live.process(&mut l, &mut r);
            l
        };
        let actual = play(true);
        assert!(actual[2000..].iter().any(|x| x.abs() > 0.1));
        assert!(actual == play(false));
    }
    p.instrument.voice.mode = autosynth::patch::VoiceMode::Poly;
    p.instrument.voice.legato = false;
    let play = |held| {
        let mut live = Live::prepare(&reg, &p, 48000).unwrap();
        let (mut l, mut r) = ([0.0; 1500], [0.0; 1500]);
        live.note_on(64, 1.0);
        live.process(&mut l[..held], &mut r[..held]);
        live.note_off(64);
        live.process(&mut l[held..], &mut r[held..]);
        l
    };
    let short = play(0);
    assert!(short.iter().any(|x| x.abs() > 0.01));
    assert!(short == play(1));
}

#[test]
fn own_frames_match_offline_without_heap_calls() {
    use serde_json::json;
    for count in [2, 32] {
        let frames: Vec<_> = (0..count).map(|i| json!({"level_db":[0, -i]})).collect();
        for (kind, morph) in [
            ("wavetable", "blend"),
            ("wavetable", "even"),
            ("grains", ""),
        ] {
            let mut params = json!({"frames":frames, "position":0.99});
            if kind == "wavetable" {
                params["morph"] = json!(morph);
            }
            let p = autosynth::variant::Patch::from_json(&json!({
                "instrument":{"voice":{"polyphony":1},"voice_nodes":[{"id":"src","type":kind,"params":params}],"voice_out":"src"},
                "performance":{"beats":2,"bpm":120,"notes":[
                    {"bar":0,"beat":0,"length_beats":0.25,"note":"C4"},
                    {"bar":0,"beat":0.5,"length_beats":0.25,"note":"A5"}]}
            })).unwrap();
            let offline = p
                .plan(&Registry::standard())
                .unwrap()
                .render(&Options::default())
                .unwrap();
            let mut live = Live::prepare(&Registry::standard(), &p, 48000).unwrap();
            let delay = live.latency();
            let (mut l, mut r) = (vec![0.0; 24000 + delay], vec![0.0; 24000 + delay]);
            CALLS.with(|c| c.set(0));
            for (i, key) in [60, 81].into_iter().enumerate() {
                let start = i * 12000;
                assert!(live.note_on(key, 1.0));
                live.process(&mut l[start..start + 6000], &mut r[start..start + 6000]);
                live.note_off(key);
                live.process(
                    &mut l[start + 6000..start + 12000],
                    &mut r[start + 6000..start + 12000],
                );
            }
            live.process(&mut l[24000..], &mut r[24000..]);
            assert_eq!(CALLS.with(Cell::get), 0, "{kind} {morph} {count}");

            for (actual, expected) in [(&l, &offline.left), (&r, &offline.right)] {
                assert!(actual[12000 + delay..].iter().any(|v| v.abs() > 0.01));
                let peak = actual[delay..]
                    .iter()
                    .zip(expected)
                    .map(|(a, b)| (a - b).abs())
                    .fold(0.0, f32::max);
                assert_eq!(peak, 0.0, "{kind} {morph} {count}");
            }
        }
    }
}

#[test]
fn knobs_before_first_note_match_prepared_values() {
    use serde_json::json;
    let mut p = autosynth::variant::Patch::from_json(&json!({
        "instrument":{"voice_nodes":[
            {"id":"vib","type":"lfo"},
            {"id":"osc","type":"osc","params":{"wave":"sine"}}],"voice_out":"osc",
            "shared_nodes":[{"id":"pulse","type":"lfo","params":{"phase":0.15}},
                {"id":"trim","type":"amp","inputs":{"in":"voices"}}],"out":"trim",
            "modulation":[{"from":"pulse","to":"trim.level_db","amount":6},
                {"from":"vib","to":"osc.tune_st","amount":2}],
            "macros":[{"name":"Pitch","default":0,"maps":[{"to":"osc.ratio","min":1,"max":2}]},
                {"name":"Move","default":0,"maps":[{"to":"pulse.rate_hz","min":1,"max":14},
                    {"to":"vib.rate_hz","min":1,"max":20},{"to":"trim.level_db","min":-24,"max":-12}]}]},
        "performance":{"beats":1,"bpm":120}
    })).unwrap();
    for silence in [0, 157] {
        p.performance.macros.clear();
        let mut live = Live::prepare(&Registry::standard(), &p, 48000).unwrap();
        p.performance.macros.insert("Pitch".into(), 0.75);
        p.performance.macros.insert("Move".into(), 1.0);
        let mut prepared = Live::prepare(&Registry::standard(), &p, 48000).unwrap();
        let play = |s: &mut Live, set: bool| {
            let (mut l, mut r) = ([0.0; 4096], [0.0; 4096]);
            CALLS.with(|c| c.set(0));
            s.process(&mut l[..silence], &mut r[..silence]);
            if set {
                assert!(!s.note_on(0, 1.0));
                assert!(s.set_macro("Pitch", 0.5));
                assert!(s.set_macro("Move", 1.0));
                assert!(s.set_macro("Pitch", 0.75));
            }
            assert!(s.note_on(60, 0.8));
            s.process(&mut l[..13], &mut r[..13]);
            assert!(s.note_on(67, 0.7));
            s.process(&mut l[13..], &mut r[13..]);
            assert_eq!(CALLS.with(Cell::get), 0);
            l
        };
        let a = play(&mut live, true);
        let b = play(&mut prepared, false);
        assert!(b.iter().any(|x| x.abs() > 0.01));
        assert!(a == b, "silence {silence}");
    }
}

#[test]
fn mono_returns_like_an_overlapping_note() {
    use serde_json::json;
    for legato in [false, true] {
        let p = autosynth::variant::Patch::from_json(&json!({
            "instrument":{"voice":{"mode":"mono","legato":legato,"glide_ms":12},
                "voice_nodes":[{"id":"osc","type":"osc"},{"id":"env","type":"adsr","params":{"attack_ms":5,"release_ms":5}},
                    {"id":"amp","type":"amp","inputs":{"in":"osc","gain":"env"},"params":{"velocity":1}}],
                "modulation":[{"from":"note.accent","to":"amp.level_db","amount":-6}],
                "voice_out":"amp"},"performance":{"beats":1,"bpm":120}
        })).unwrap();
        let play = |explicit: bool| {
            let mut live = Live::prepare(&Registry::standard(), &p, 48000).unwrap();
            let (mut l, mut r) = (vec![0.0; 12000], vec![0.0; 12000]);
            CALLS.with(|c| c.set(0));
            for (i, (l, r)) in l.chunks_mut(1000).zip(r.chunks_mut(1000)).enumerate() {
                match i {
                    0 => assert!(live.note_on(60, 0.8)),
                    1 => assert!(live.note_on(64, 0.9)),
                    2 => assert!(live.note_on(67, 0.6)),
                    3 => assert!(live.note_on_accent(64, 0.4, 0.7)),
                    4 => assert!(live.note_on(72, 1.0)),
                    5 if !explicit => live.note_off(67),
                    6 if explicit => assert!(live.note_on_accent(64, 0.4, 0.7)),
                    6 => live.note_off(72),
                    7 if explicit => assert!(live.note_on(60, 0.8)),
                    7 => live.note_off(64),
                    8 => assert!(live.note_on(69, 0.9)),
                    9 => live.all_notes_off(),
                    10 => assert!(live.note_on(55, 0.8)),
                    11 => live.note_off(55),
                    _ => {}
                }
                live.process(l, r);
            }
            assert_eq!(CALLS.with(Cell::get), 0);
            l
        };
        let actual = play(false);
        let expected = play(true);
        assert!(expected[7500..8000].iter().any(|v| v.abs() > 0.01));
        assert!(actual == expected, "legato {legato}");
        assert!(actual[11900..].iter().all(|v| v.abs() < 0.00001));
    }
}

#[test]
fn long_room_matches_offline_across_large_stage_boundaries() {
    let mut p = presets::get("drifting_tones").unwrap().patch().unwrap();
    p.instrument.voice.polyphony = 1;
    p.performance.bpm = 120.0;
    p.performance.beats = Some(7);
    p.performance.looped = Some(false);
    p.performance.notes.truncate(1);
    p.performance.notes[0].length_beats = 6.5;
    p.performance.notes[0].note = Some("C3".into());
    for (rate, block, latency) in [
        (48000, 128, 288),
        (48000, 256, 288),
        (96000, 128, 528),
        (96000, 256, 528),
    ] {
        let offline = p
            .plan(&Registry::standard())
            .unwrap()
            .render(&Options {
                rate,
                ..Options::default()
            })
            .unwrap();
        let mut live = Live::prepare(&Registry::standard(), &p, rate).unwrap();
        let delay = live.latency();
        assert_eq!(delay, latency);
        let n = 3 * rate as usize + delay;
        let (mut l, mut r) = (vec![0.0; n], vec![0.0; n]);
        CALLS.with(|c| c.set(0));
        assert!(live.note_on(48, 0.8));
        for (l, r) in l.chunks_mut(block).zip(r.chunks_mut(block)) {
            assert!(live.process(l, r));
        }
        assert_eq!(CALLS.with(Cell::get), 0);
        for (actual, expected) in [(&l, &offline.left), (&r, &offline.right)] {
            let mut error = 0.0;
            let mut power = 0.0;
            for (&a, &b) in actual[delay..].iter().zip(expected) {
                error += f64::from(a - b).powi(2);
                power += f64::from(b).powi(2);
            }
            let db = 10.0 * f64::log10(error / power);
            eprintln!("{rate} Hz, block {block}, latency {delay}, error {db} dB");
            assert!(db < -100.0, "{rate}: {db} dB");
        }
    }
}

#[test]
fn reset_rewinds_voices_and_clocks_with_the_last_knob_targets() {
    for preset in presets::PRESETS {
        let mut p = preset.patch().unwrap();
        p.instrument.voice.polyphony = 1;
        let mut live = Live::prepare(&Registry::standard(), &p, 48000).unwrap();
        let play = |s: &mut Live| {
            let (mut l, mut r) = ([0.0; 3019], [0.0; 3019]);
            assert!(s.note_on(48, 0.8));
            s.process(&mut l[..513], &mut r[..513]);
            assert!(s.note_on(64, 0.6));
            s.process(&mut l[513..], &mut r[513..]);
            [l, r]
        };
        for m in &p.instrument.macros {
            assert!(live.set_macro(&m.name, 1.0));
        }
        let fresh = play(&mut live);
        for m in &p.instrument.macros {
            assert!(live.set_macro(&m.name, 0.0));
        }
        let _ = play(&mut live);
        for m in &p.instrument.macros {
            assert!(live.set_macro(&m.name, 1.0));
        }
        CALLS.with(|c| c.set(0));
        live.reset();
        live.reset();
        let mut l = [1.0; 123];
        live.process(&mut l, &mut [1.0; 123]);
        assert_eq!(l, [0.0; 123]);
        assert!(fresh == play(&mut live), "{}", preset.id);
        assert_eq!(CALLS.with(Cell::get), 0);
    }
}

#[test]
fn own_waves_move_and_restart_without_heap_calls() {
    use serde_json::json;
    let frames: Vec<_> = (0..32).map(|i| json!({"level_db":[0, -i]})).collect();
    for warp in ["none", "sync", "mirror", "squeeze", "fold"] {
        let p = autosynth::variant::Patch::from_json(&json!({
            "instrument":{"voice":{"polyphony":1},"oversample":2,"voice_nodes":[
                {"id":"by","type":"osc","params":{"ratio":2}},
                {"id":"table","type":"wavetable","inputs":{"pm":"by","fm":"by"},
                "params":{"frames":frames,"morph":"even","warp":warp,"warp_amount":0.35,
                "pm_depth":1.1,"fm_depth":0.6}}
            ],"voice_out":"table","macros":[{"name":"Place","default":0,
                "maps":[{"to":"table.position","min":0,"max":1}]}]},
            "performance":{"beats":1,"bpm":120,"notes":[{"bar":0,"beat":0,"length_beats":0.5,"note":"C3","velocity":0.8}]}
        })).unwrap();
        let offline = p
            .plan(&Registry::standard())
            .unwrap()
            .render(&Options::default())
            .unwrap();
        let mut live = Live::prepare(&Registry::standard(), &p, 48000).unwrap();
        let (mut l, mut r) = ([0.; 2048], [0.; 2048]);
        CALLS.with(|c| c.set(0));
        live.note_on(48, 0.8);
        live.process(&mut l[..768], &mut r[..768]);
        assert!(live.set_macro("Place", 1.));
        live.process(&mut l[768..1171], &mut r[768..1171]);
        for key in [82, 36, 67] {
            live.note_on(key, 0.8);
            live.process(&mut l[1171..], &mut r[1171..]);
        }
        assert_eq!(CALLS.with(Cell::get), 0, "{warp}");
        assert!(l.iter().chain(&r).all(|x| x.is_finite()));
        let played = &l[live.latency()..];
        let error = |i: usize| (played[i] - offline.left[i]).abs();
        assert!((0..600).all(|i| error(i) < 0.001), "{warp}");
        assert!((900..1080).any(|i| error(i) > 0.001), "{warp}");
    }
}

fn retrigger(release_ms: u32, gap: usize, duration: usize) -> Vec<f32> {
    let patch = autosynth::variant::Patch::from_json(&serde_json::json!({
        "instrument":{"oversample":1,"voice":{"mode":"mono"},
            "voice_nodes":[
                {"id":"src","type":"osc","params":{"wave":"sine","phase":0.25,"ratio":0}},
                {"id":"env","type":"adsr","params":{"attack_ms":0.1,"sustain":1,"release_ms":release_ms}},
                {"id":"out","type":"amp","inputs":{"in":"src","gain":"env"}}],
            "voice_out":"out"},"performance":{"beats":1,"bpm":120}
    })).unwrap();
    let mut live = Live::prepare(&Registry::standard(), &patch, 48000).unwrap();
    live.note_on(60, 1.);
    frames(&mut live, 512);
    live.note_off(60);
    frames(&mut live, gap);
    let mut l = vec![0.; 5200];
    let mut r = vec![0.; l.len()];
    live.note_on(64, 1.);
    live.process(&mut l[..duration], &mut r[..duration]);
    live.note_off(64);
    live.process(&mut l[duration..], &mut r[duration..]);
    l
}

#[test]
fn mono_same_frame_retrigger_keeps_one_sample_of_attack() {
    let short = retrigger(20, 400, 0);
    let held = retrigger(20, 400, 1);
    let peak = |x: &[f32]| x[80..].iter().copied().fold(0., f32::max);
    eprintln!("peaks {} {}", peak(&short), peak(&held));
    assert!(peak(&held) > 0.3);
    assert!(short == held);
}

#[test]
fn mono_late_retrigger_keeps_its_own_release() {
    for gap in [4740, 4765, 4790] {
        let audio = retrigger(100, gap, 10);
        let last = audio.iter().rposition(|&x| x != 0.).unwrap();
        eprintln!("gap {gap} last {last}");
        assert!((4600..5000).contains(&last), "{gap}: {last}");
    }
}

#[test]
fn mono_retrigger_between_an_endless_and_a_dying_key_does_not_jump() {
    let patch = autosynth::variant::Patch::from_json(&serde_json::json!({
        "instrument":{"oversample":1,"voice":{"mode":"mono"},
            "voice_nodes":[{"id":"src","type":"additive","params":{"tables":[
                {"key":"C3","level_db":[0],"decay_s":[100]},
                {"key":"C6","level_db":[0],"decay_s":[1]}]}}],
            "voice_out":"src"},"performance":{"beats":1,"bpm":120}
    }))
    .unwrap();
    let step = |gap: usize, hold: usize| {
        let mut live = Live::prepare(&Registry::standard(), &patch, 48000).unwrap();
        live.note_on(48, 1.);
        frames(&mut live, 1000);
        live.note_off(48);
        let mut l = frames(&mut live, gap);
        live.note_on(84, 1.);
        l.extend(frames(&mut live, hold));
        live.note_off(84);
        l.extend(frames(&mut live, 600));
        l[gap.saturating_sub(1)..]
            .windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0., f32::max)
    };
    for gap in [100, 150, 200, 235] {
        let held = step(gap, 1000);
        for hold in [0, 1, 20] {
            let short = step(gap, hold);
            assert!(short < 1.05 * held, "{gap} {hold}: {short} {held}");
        }
    }
}

fn constant(polyphony: usize) -> Live {
    let patch = autosynth::variant::Patch::from_json(&serde_json::json!({
        "instrument":{"oversample":1,"voice":{"mode":"poly","polyphony":polyphony},
            "voice_nodes":[
                {"id":"src","type":"osc","params":{"wave":"sine","phase":0.25,"ratio":0}},
                {"id":"out","type":"amp","params":{"velocity":1},"inputs":{"in":"src"}}],
            "voice_out":"out"},"performance":{"beats":1,"bpm":120}
    }))
    .unwrap();
    Live::prepare(&Registry::standard(), &patch, 48000).unwrap()
}

fn frames(live: &mut Live, count: usize) -> Vec<f32> {
    let mut l = vec![0.; count];
    live.process(&mut l, &mut vec![0.; count]);
    l
}

#[test]
fn stealing_during_a_gate_fade_preserves_the_weight() {
    let mut live = constant(1);
    live.note_on(60, 0.5);
    let level = frames(&mut live, 512)[511];
    live.note_off(60);
    frames(&mut live, 46);
    live.note_on(62, 0.0001);
    let l = frames(&mut live, 400);
    let step = l.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0., f32::max);
    eprintln!("step {step} start {} end {}", l[0], l[399]);
    assert!(l[0] > 0.1 && l[399] < 0.001);
    assert!(step < 0.01, "{step}");
    // The reused voice is back at full weight.
    live.note_on(64, 0.5);
    let again = frames(&mut live, 512)[511];
    assert!((again - level).abs() < 1e-5, "{again} {level}");
}

#[test]
fn stealing_prefers_the_oldest_release_to_the_oldest_press() {
    let mut live = constant(3);
    for key in 60..63 {
        live.note_on(key, 0.25);
        frames(&mut live, 128);
    }
    live.note_off(62);
    frames(&mut live, 32);
    live.note_off(61);
    frames(&mut live, 8);
    live.note_on(63, 0.25);
    let l = frames(&mut live, 512);
    // When the stolen tail ends, key 61 must still have 40 samples of
    // gate fade left. Stealing it instead would leave only 8 on key 62.
    let at = live.latency() + 192;
    assert!((l[at] - (0.5 + 0.25 * 40. / 240.)).abs() < 1e-5);
    assert!(l[511] > 0.4, "the held key must survive");
}

#[test]
fn stealing_twice_carries_the_first_tail() {
    let mut live = constant(1);
    live.note_on(60, 0.5);
    frames(&mut live, 512);
    live.note_on(62, 0.0001);
    frames(&mut live, 80);
    live.note_on(64, 0.0001);
    let l = frames(&mut live, 400);
    let at = live.latency();
    assert!(l[at] > 0.1 && l[399] < 0.001);
    assert!((l[at] - l[at - 1]).abs() < 0.001);
}

#[test]
fn prepare_refuses_shared_and_global_modules_without_restart() {
    use autosynth::registry::{ModuleDef, PortDef, Scope, Signal};
    use serde_json::json;
    let mut registry = Registry::standard();
    registry
        .register(ModuleDef {
            id: "effect",
            scope: Scope::Shared,
            inputs: vec![PortDef::audio("in", "input")],
            ..ModuleDef::blank()
        })
        .unwrap();
    registry
        .register(ModuleDef {
            id: "control",
            scope: Scope::Shared,
            output: Signal::Control,
            ..ModuleDef::blank()
        })
        .unwrap();
    for (source, effect, id) in [("lfo", "effect", "fx"), ("control", "amp", "pulse")] {
        let patch = autosynth::variant::Patch::from_json(&json!({
            "instrument":{"voice_nodes":[{"id":"osc","type":"osc"},{"id":"vca","type":"amp","inputs":{"in":"osc"}}],"voice_out":"vca",
                "shared_nodes":[{"id":"pulse","type":source},{"id":"fx","type":effect,"inputs":{"in":"voices"}}],
                "modulation":[{"from":"pulse","to":"vca.level_db","amount":6}],"out":"fx"},
            "performance":{"beats":1,"bpm":120,"notes":[{"bar":0,"beat":0,"length_beats":0.5,"note":"C4"}]}
        })).unwrap();
        patch.plan(&registry).unwrap();
        let err = Live::prepare(&registry, &patch, 48000)
            .err()
            .expect("cannot restart");
        assert_eq!(err.issues[0].path, id);
        assert!(err.issues[0].problem.contains("cannot restart"));
    }
}

#[test]
fn bend_changes_frequency_at_the_event_and_keeps_key_identity() {
    for over in [1, 2] {
        let patch = autosynth::variant::Patch::from_json(&serde_json::json!({
        "instrument":{"oversample":over,"voice_nodes":[{"id":"osc","type":"osc","params":{"wave":"sine"}}],"voice_out":"osc"},
        "performance":{"beats":1,"bpm":120}
    })).unwrap();
        let mut synth = Live::prepare(&Registry::standard(), &patch, 48000).unwrap();
        let latency = synth.latency();
        let mut render = |bend| {
            synth.reset();
            assert!(synth.note_on(69, 1.));
            let (mut l, mut r) = (vec![0.; 32000], vec![0.; 32000]);
            synth.process(&mut l[..2011], &mut r[..2011]);
            assert!(synth.set_pitch_bend(bend));
            assert!(!synth.set_pitch_bend(f64::NAN));
            assert!(!synth.set_pitch_bend(1.1));
            synth.process(&mut l[2011..28000], &mut r[2011..28000]);
            synth.note_off(69);
            synth.process(&mut l[28000..], &mut r[28000..]);
            assert!(l[31000..].iter().all(|x| *x == 0.));
            l
        };
        let reference = render(0.);
        for bend in [-1., 1.] {
            let l = render(bend);
            // The symmetric downsampling filter starts responding before its
            // centre. Without it, latency is exactly one internal block.
            let first = l.iter().zip(&reference).position(|(a, b)| a != b).unwrap();
            let start = 2011 + if over == 1 { latency } else { latency - 32 };
            assert!((start..=start + 3).contains(&first), "{over}: {first}");
            let hz = l[3000..27000]
                .windows(2)
                .filter(|p| p[0] <= 0. && p[1] > 0.)
                .count() as f64
                * 2.;
            println!("bend {bend}: {hz} Hz");
            assert!((hz - 440. * 2f64.powf(bend / 6.)).abs() <= 2.);
        }
    }
}

#[test]
fn bend_retunes_a_ringing_string() {
    let patch = autosynth::variant::Patch::from_json(&serde_json::json!({
        "instrument":{"voice_nodes":[{"id":"string","type":"pluck"}],"voice_out":"string"},
        "performance":{"beats":1,"bpm":120}
    }))
    .unwrap();
    let mut synth = Live::prepare(&Registry::standard(), &patch, 48000).unwrap();
    let mut period = |bend| {
        synth.reset();
        synth.note_on(69, 1.);
        let (mut l, mut r) = (vec![0.; 12000], vec![0.; 12000]);
        synth.process(&mut l, &mut r);
        synth.set_pitch_bend(bend);
        synth.process(&mut l, &mut r);
        // Best waveform match within the pitch wheel's range.
        (94..126)
            .min_by(|&a, &b| {
                let error = |lag: usize| {
                    (2000..11000)
                        .map(|i| (l[i] - l[i - lag]).powi(2))
                        .sum::<f32>()
                };
                error(a).total_cmp(&error(b))
            })
            .unwrap()
    };
    for (bend, expected) in [(-1., 122usize), (0., 109), (1., 97)] {
        let n = period(bend);
        println!("pluck {bend}: {n} samples");
        assert!(n.abs_diff(expected) <= 2);
    }
}
