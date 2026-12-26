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
        let mut live = match Live::prepare(&p, 48000, 257) {
            Ok(x) => x,
            Err(e) => {
                refused.push((preset.id, e.to_string()));
                continue;
            }
        };
        let (mut l, mut r) = ([0.0; 257], [0.0; 257]);
        CALLS.with(|c| c.set(0));
        for key in [48, 61, 72, 50] {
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
        let mut live = Live::prepare(&p, 44100, *blocks.iter().max().unwrap()).unwrap();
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
    let mut live = Live::prepare(&p, 48000, 48000).unwrap();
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

#[test]
fn stealing_and_a_knob_move_do_not_step() {
    // A constant signal makes a jump at either end of a fade easy to see.
    let mut p = autosynth::variant::Patch::from_json(&serde_json::json!({
        "instrument": {
            "oversample":1, "voice":{"polyphony":1},
            "voice_nodes":[
                {"id":"src","type":"osc","params":{"wave":"sine","phase":0.25,"ratio":0}},
                {"id":"out","type":"amp","inputs":{"in":"src"}}
            ],
            "voice_out":"out",
            "macros":[{"name":"Level","default":0,"maps":[{"to":"out.level_db","min":-12,"max":-36}]}]
        },
        "performance":{"beats":1,"bpm":120}
    })).unwrap();
    let mut live = Live::prepare(&p, 48000, 512).unwrap();
    let mut l = [0.0; 1400];
    let mut r = [0.0; 1400];
    live.note_on(60, 1.0);
    live.process(&mut l[..157], &mut r[..157]);
    live.note_on(61, 1.0);
    live.process(&mut l[157..208], &mut r[157..208]);
    live.note_on(62, 1.0);
    live.process(&mut l[208..600], &mut r[208..600]);
    assert!(live.set_macro("Level", 1.0));
    assert!(!live.set_macro("Level", f64::NAN));
    live.process(&mut l[600..1000], &mut r[600..1000]);
    live.all_notes_off();
    live.process(&mut l[1000..], &mut r[1000..]);
    assert!(l[120] > 0.24 && l[599] > 0.24 && l[980] < 0.02);
    assert!(l[100..].windows(2).all(|x| (x[1] - x[0]).abs() < 0.01));
    assert_eq!(l[1399], 0.0);
    p.instrument.macros[0].maps[0].to = "src.phase".into();
    assert!(Live::prepare(&p, 48000, 512)
        .err()
        .unwrap()
        .to_string()
        .contains("fixed"));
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
        let mut live = Live::prepare(&p, 48000, 128).unwrap();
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
