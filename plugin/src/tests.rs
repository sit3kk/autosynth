use super::*;
use plugframe::audit::{CountingAllocator, allocator_calls};
use plugframe::testing::{BlockBuilder, TestHost};
use plugframe::{Event, EventBuffer, Message, Note, ProcessMode, Transport};
use std::time::{Duration, Instant};

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

const KEY: Note = Note::new(0, 48, 0.8);

#[test]
fn project_restores_the_sound_and_level() {
    let a = TestHost::<AutoSynth>::new();
    let b = TestHost::<AutoSynth>::new();
    a.parameters().set_plain(MACROS + 1, 0.25);
    assert!(a.apply_preset(2));
    assert_eq!(a.parameters().plain(MACROS + 1), 0.25);
    a.parameters().set_plain(1usize, -0.75);
    let state = a.save(StateKind::Project);
    b.restore(&state, StateKind::Project).unwrap();
    assert!(b.take_notices().contains(&Notice::ParameterNames));
    assert_eq!(b.parameters().plain(0usize), 2.);
    assert_eq!(b.parameters().plain(1usize), -0.75);
    assert_eq!(b.parameters().plain(MACROS + 1), 0.25);
    assert!(b.restore(&state[..8], StateKind::Project).is_err());
    assert_eq!(state, b.save(StateKind::Project));
    let play = |host: &TestHost<AutoSynth>| {
        let (mut l, mut r) = ([0.; 2048], [0.; 2048]);
        host.activate(48000., l.len(), ProcessMode::Realtime)
            .unwrap();
        host.process_events(
            l.len(),
            &mut [&mut l, &mut r],
            None,
            &[Event::new(19, Message::NoteOn(KEY))],
            Transport::default(),
        );
        assert!(l.iter().any(|x| x.abs() > 0.001));
        host.reset();
        let mut silence = [1.; 2048];
        host.process(&mut [&mut silence, &mut r], Transport::default());
        assert_eq!(silence, [0.; 2048]);
        l
    };
    assert_eq!(play(&a), play(&b));
}

#[test]
fn note_timing_is_independent_of_host_blocks() {
    for rate in [8000., 48000., 96000., 384000.] {
        let play = |sizes: &[usize]| {
            let host = TestHost::<AutoSynth>::new();
            host.parameters().set_plain(MACROS + 1, 1.);
            let latency = host.activate(rate, 512, ProcessMode::Realtime).unwrap() as usize;
            let mut audio = vec![0.; latency + 2048];
            let mut start = 0;
            for size in sizes.iter().cycle() {
                let end = (start + size).min(audio.len());
                let mut right = [0.; 512];
                let mut channels = [&mut audio[start..end], &mut right[..end - start]];
                if (start..end).contains(&19) {
                    host.process_events(
                        end - start,
                        &mut channels,
                        None,
                        &[Event::new(19 - start, Message::NoteOn(KEY))],
                        Transport::default(),
                    );
                } else {
                    host.process(&mut channels, Transport::default());
                }
                start = end;
                if end == audio.len() {
                    break;
                }
            }
            assert!(audio.iter().all(|v| v.is_finite()));
            assert!(audio[latency..].iter().any(|v| v.abs() > 1e-5), "{rate}");
            audio
        };
        let audio = play(&[512]);
        assert_eq!(audio, play(&[1, 18, 1, 7, 128, 5, 321]));
        if rate == 48000. {
            let patch = bank::preset(0).patch().unwrap();
            let mut live =
                autosynth::Live::prepare(&autosynth::Registry::standard(), &patch, 48000).unwrap();
            let (mut l, mut r) = ([0.; 2048], [0.; 2048]);
            live.process(&mut l[..19], &mut r[..19]);
            live.note_on(KEY.key, KEY.velocity.into());
            live.process(&mut l[19..], &mut r[19..]);
            let pad = 544 - live.latency();
            assert_eq!(l, &audio[pad..pad + l.len()]);
        }
    }
}

#[test]
fn switching_instruments_keeps_sustained_keys_without_heap_traffic() {
    let mut synth = Synth {
        loader: Loader::new(0, Rate::new(48000.)).unwrap(),
        notifier: HostNotifier::default(),
        selected: None,
        held: Keys::new(),
        level: Smoothed::new(0.8, 0.005, 48000.),
    };
    let params = Parameters::new(AutoSynth::PARAMETERS);
    let mut events = EventBuffer::new();
    let pedal = |value| Message::ControlChange {
        channel: 0,
        controller: 64,
        value,
    };
    events.push(Event::new(0, Message::NoteOn(KEY)));
    events.push(Event::new(1, bend(-0.25)));
    events.push(Event::new(2, cc(1, 0.5)));
    events.push(Event::new(3, pedal(1.)));
    events.push(Event::new(6, Message::NoteOff(KEY)));
    let (mut l, mut r) = ([0.; 128], [0.; 128]);
    let deadline = Instant::now() + Duration::from_secs(10);
    for index in [0, 2, 1] {
        params.set_plain(0usize, index as f64);
        params.set_plain(1usize, 0.5);
        let mut heard = false;
        let mut settled = 0;
        while settled < 16 {
            let mut channels: [&mut [f32]; 2] = [&mut l, &mut r];
            let mut block = BlockBuilder::new(&mut channels, &params)
                .with_events(events.events())
                .build();
            assert_eq!(allocator_calls(|| synth.process(&mut block)), 0);
            events.clear();
            if synth.loader.settled(index) {
                heard |= l.iter().any(|v| v.abs() > 0.001);
                settled += 1;
            } else {
                assert!(Instant::now() < deadline);
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        assert!(heard);
    }
    events.push(Event::new(0, pedal(0.)));
    let mut channels: [&mut [f32]; 2] = [&mut l, &mut r];
    let mut block = BlockBuilder::new(&mut channels, &params)
        .with_events(events.events())
        .build();
    assert_eq!(allocator_calls(|| synth.process(&mut block)), 0);
}

fn host(id: &str, rate: f64) -> (TestHost<AutoSynth>, usize) {
    let host = TestHost::<AutoSynth>::new();
    select(&host, id);
    host.parameters().set_plain(MACROS + 1, 1.);
    let latency = host.activate(rate, 8192, ProcessMode::Realtime).unwrap();
    (host, latency as usize)
}

fn select(host: &TestHost<AutoSynth>, id: &str) {
    let index = PROGRAMS.iter().position(|&(s, _)| s == id).unwrap();
    host.parameters().set_plain(0usize, index as f64);
}

fn play(host: &TestHost<AutoSynth>, frames: usize, events: &[Event<'_>]) -> [Vec<f32>; 2] {
    let mut audio = [vec![0.; frames], vec![0.; frames]];
    let [l, r] = &mut audio;
    host.process_events(frames, &mut [l, r], None, events, Transport::default());
    audio
}

fn cc(controller: u8, value: f32) -> Message<'static> {
    Message::ControlChange {
        channel: 0,
        controller,
        value,
    }
}

#[test]
fn repeated_resets_play_the_next_note_on_time() {
    for id in ["prowling_bass", "trembling_voices", "grand_piano", "lead"] {
        for rate in [48000., 44100.5] {
            let (host, latency) = host(id, rate);
            let note = [Event::new(17, Message::NoteOn(KEY))];
            let fresh = play(&host, latency + 2049, &note);
            assert!(fresh[0].iter().any(|x| x.abs() > 1e-6), "{id}");
            for i in 0..4 {
                host.reset();
                play(&host, 7, &[]);
                host.reset();
                let next = play(&host, latency + 2049, &note);
                assert!(
                    fresh == next,
                    "{id} at {rate} after reset {i}, nonzero frames {}",
                    next[0].iter().filter(|x| **x != 0.).count()
                );
            }
        }
    }
}

#[test]
fn offline_changes_take_effect_in_the_requested_block() {
    let render = || {
        let (host, _) = host("acid", 48000.);
        host.set_mode(ProcessMode::Offline);
        let mut audio = Vec::new();
        for id in ["grand_piano", "lead", "trembling_voices"] {
            host.reset();
            select(&host, id);
            audio.push(play(&host, 3072, &[Event::new(0, Message::NoteOn(KEY))]));
        }
        audio
    };
    let a = render();
    for (audio, id) in a.iter().zip(["grand_piano", "lead", "trembling_voices"]) {
        let (direct, _) = host(id, 48000.);
        assert!(
            *audio == play(&direct, 3072, &[Event::new(0, Message::NoteOn(KEY))]),
            "{id}"
        );
    }
    assert!(a == render());
}

#[test]
fn sound_off_fades_at_the_event_and_notes_off_releases() {
    let (host, latency) = host("grand_piano", 48000.);
    let on = Event::new(0, Message::NoteOn(KEY));
    let cut = 2037;
    let mut prefix = None;
    for controller in [123, 120] {
        host.reset();
        let audio = play(&host, 4096, &[on, Event::new(cut, cc(controller, 0.))]);
        let l = &audio[0];
        let tail = l[cut + 240..].iter().filter(|x| **x != 0.).count();
        if controller == 123 {
            assert!(tail > 0);
            prefix = Some(l[..cut].to_vec());
            continue;
        }
        assert_eq!(&l[..cut], prefix.as_ref().unwrap());
        assert_eq!(tail, 0);
        for channel in audio {
            assert!(channel[cut - 1].abs() > 1e-6);
            assert!(
                channel[cut..cut + 240]
                    .windows(2)
                    .all(|x| x[1].abs() <= x[0].abs())
            );
            assert!((channel[cut] - channel[cut - 1]).abs() < 1e-5);
            assert!(channel[cut + 240..].iter().all(|&x| x == 0.));
        }
    }
    let next = play(&host, latency + 2048, &[on]);
    host.reset();
    assert!(next == play(&host, latency + 2048, &[on]));
}

fn knobs(host: &TestHost<AutoSynth>, end: f64) {
    for slot in 1..=MACROS {
        host.parameters().set_plain(slot, end);
    }
}

#[test]
fn first_note_matches_after_a_hundred_ms_for_every_macro_preset() {
    for (index, (id, _)) in PROGRAMS.iter().enumerate() {
        let patch = bank::preset(index).patch().unwrap();
        if patch.instrument.macros.is_empty() {
            continue;
        }
        let (host, latency) = host(id, 48000.);
        let mut live =
            autosynth::Live::prepare(&autosynth::Registry::standard(), &patch, 48000).unwrap();
        let mut processor = AutoSynth::new()
            .processor(&host.editor_context().setup().unwrap(), host.parameters())
            .unwrap();
        let pad = latency - live.latency();
        for end in [-1., 1.] {
            knobs(&host, end);
            let on = Message::NoteOn(KEY);
            let immediate = play(&host, 3072, &[Event::new(0, on)]);
            for m in &patch.instrument.macros {
                assert!(live.set_macro(&m.name, (end + 1.) / 2.));
            }
            assert!(live.note_on(KEY.key, KEY.velocity.into()));
            let mut reference = [vec![0.; 3072], vec![0.; 3072]];
            let [l, r] = &mut reference;
            live.process(&mut l[pad..], &mut r[pad..]);
            // Run the processor directly for the engine comparison. TestHost
            // flushes subnormals, while the reference above preserves them.
            let mut raw = [vec![0.; 3072], vec![0.; 3072]];
            let [l, r] = &mut raw;
            let mut channels: [&mut [f32]; 2] = [l, r];
            let mut events = EventBuffer::new();
            events.push(Event::new(0, on));
            processor.process(
                &mut BlockBuilder::new(&mut channels, host.parameters())
                    .with_events(events.events())
                    .build(),
            );
            assert!(
                raw == reference,
                "{id} at {end}, reported latency {latency}"
            );
            processor.reset();
            host.reset();
            let late = play(
                &host,
                4800 + 3072,
                &[
                    Event::new(7, Message::NoteOn(Note::new(0, 0, 1.))),
                    Event::new(4800, on),
                ],
            );
            for (a, b) in immediate.iter().zip(late) {
                assert!(b[..4800].iter().all(|&x| x == 0.));
                assert!(*a == b[4800..], "{id} at {end}");
            }
            host.reset();
            live.reset();
        }
    }
}

#[test]
fn mono_replay_keeps_pedal_keys_and_the_latest_press_through_the_fade() {
    let (switch, latency) = host("grand_piano", 48000.);
    let (old, _) = host("grand_piano", 48000.);
    let (new, _) = host("acid", 48000.);
    switch.set_mode(ProcessMode::Offline);
    let b = Note::new(0, 52, 0.3);
    let again = Note::new(0, 52, 0.9);
    let c = Note::new(0, 55, 0.5);
    let d = Note::new(0, 60, 0.7);
    let on = |at, key| Event::new(at, Message::NoteOn(key));
    let off = |at, key| Event::new(at, Message::NoteOff(key));
    for h in [&switch, &old] {
        play(
            h,
            3000,
            &[
                on(0, KEY),
                on(256, b),
                Event::new(512, cc(64, 1.)),
                off(600, b),
                on(700, c),
                off(800, c),
                on(900, again),
                on(1500, d),
                off(1800, d),
            ],
        );
    }
    select(&switch, "acid");
    knobs(&switch, 1.);
    knobs(&new, 1.);
    let actual = play(
        &switch,
        6000,
        &[Event::new(1500, cc(64, 0.)), off(3000, again)],
    );
    let release = play(&old, 6000, &[Event::new(0, cc(123, 0.))]);
    // Replay the distinct keys in press order. Pedal-up releases C and D,
    // leaving B (at its new velocity), then lifting B returns to KEY.
    let direct = play(
        &new,
        6000,
        &[
            on(0, KEY),
            on(0, c),
            on(0, again),
            on(0, d),
            off(1500, c),
            off(1500, d),
            off(3000, again),
        ],
    );
    for channel in 0..2 {
        let a = &actual[channel];
        let b = &release[channel];
        let c = &direct[channel];
        assert!(b[..latency].iter().any(|x| x.abs() > 0.001));
        assert!(c[latency..].iter().any(|x| x.abs() > 0.001));
        assert!(a[..latency] == b[..latency]);
        for i in latency..latency + 240 {
            let w = (latency + 240 - i) as f32 / 240.;
            assert_eq!(a[i], c[i] + w * (b[i] - c[i]));
        }
        assert!(a[latency + 240..] == c[latency + 240..]);
    }
}

#[test]
fn realtime_resets_and_sound_off_use_prepared_storage() {
    let mut loader = Loader::new(0, Rate::new(44100.5)).unwrap();
    let mut held = Keys::new();
    let (mut l, mut r) = ([0.; 1536], [0.; 1536]);
    assert_eq!(
        allocator_calls(|| {
            for _ in 0..8 {
                loader.reset();
                held.clear();
                loader.get(0, [1.; MACROS], &held, ProcessMode::Realtime);
                loader.event(&mut held, Message::NoteOn(KEY));
                loader.render(&mut l, &mut r);
                assert!(l.iter().any(|&v| v != 0.));
                loader.event(&mut held, cc(120, 0.));
                loader.render(&mut l, &mut r);
                assert!(l[300..].iter().all(|&v| v == 0.));
            }
        }),
        0
    );
}

#[test]
fn rapid_offline_changes_preserve_audio_already_in_flight() {
    let (a, latency) = host("grand_piano", 48000.);
    let (b, _) = host("grand_piano", 48000.);
    for h in [&a, &b] {
        h.set_mode(ProcessMode::Offline);
        play(h, 3072, &[Event::new(0, Message::NoteOn(KEY))]);
        select(h, "acid");
        play(h, 91, &[]);
    }
    select(&a, "lead");
    let switched = play(&a, latency, &[]);
    // A switch releases the outgoing keys. Match that event too, since
    // oversampling can spread its effect ahead of the nominal delay.
    let unchanged = play(&b, latency, &[Event::new(0, cc(123, 0.))]);
    assert!(switched == unchanged);
    let (direct, _) = host("lead", 48000.);
    play(
        &direct,
        latency + 240,
        &[Event::new(0, Message::NoteOn(KEY))],
    );
    play(&a, 240, &[]);
    assert!(play(&a, 2048, &[]) == play(&direct, 2048, &[]));
}

#[test]
fn sound_off_during_a_crossfade_accepts_a_note_at_the_same_offset() {
    let (switch, latency) = host("grand_piano", 48000.);
    switch.set_mode(ProcessMode::Offline);
    play(&switch, 3072, &[Event::new(0, Message::NoteOn(KEY))]);
    select(&switch, "lead");
    let on = Message::NoteOn(Note::new(0, 60, 0.6));
    let cut = latency + 73;
    let before = play(
        &switch,
        cut + 11,
        &[
            Event::new(cut, cc(120, 0.)),
            Event::new(cut, cc(120, 0.)),
            Event::new(cut, on),
        ],
    );
    let after = play(&switch, 2048, &[]);
    let (direct, _) = host("lead", 48000.);
    let fresh = play(&direct, 2059, &[Event::new(0, on)]);
    for c in 0..2 {
        assert_eq!(before[c][cut], before[c][cut - 1]);
        assert!(after[c][240 - 11..] == fresh[c][240..]);
    }
}

#[test]
fn idle_preset_change_waits_for_a_valid_note_even_with_conversion() {
    let (switch, latency) = host("acid", 44100.5);
    let (direct, expected) = host("lead", 44100.5);
    assert_eq!(latency, expected);
    switch.set_mode(ProcessMode::Offline);
    select(&switch, "lead");
    let idle = play(
        &switch,
        4410,
        &[Event::new(0, Message::NoteOn(Note::new(0, 0, 1.)))],
    );
    assert!(idle.iter().flatten().all(|&x| x == 0.));
    let on = [Event::new(0, Message::NoteOn(KEY))];
    for h in [&switch, &direct] {
        knobs(h, 1.);
    }
    let fresh = play(&direct, 3072, &on);
    assert!(fresh[0].iter().any(|&v| v != 0.));
    assert!(play(&switch, 3072, &on) == fresh);
}

fn failed_switch(panic: bool) {
    for mode in [ProcessMode::Realtime, ProcessMode::Offline] {
        let play = |fail: bool| {
            let mut synth = Synth {
                loader: Loader::failing(panic),
                notifier: HostNotifier::default(),
                selected: None,
                held: Keys::new(),
                level: Smoothed::new(0.8, 0.005, 48000.),
            };
            let params = Parameters::new(AutoSynth::PARAMETERS);
            let process = |synth: &mut Synth, index: usize, n, mode, event| {
                params.set_plain(0usize, index as f64);
                let mut events = EventBuffer::new();
                if let Some(message) = event {
                    events.push(Event::new(37, message));
                }
                let mut audio = [vec![0.; n], vec![0.; n]];
                let [l, r] = &mut audio;
                let mut channels: [&mut [f32]; 2] = [l, r];
                let mut block = BlockBuilder::new(&mut channels, &params)
                    .with_mode(mode)
                    .with_events(events.events())
                    .build();
                synth.process(&mut block);
                audio
            };
            process(&mut synth, 0, 2048, mode, Some(Message::NoteOn(KEY)));
            // An offline failure during a fade must leave both clocks intact.
            let active = if mode == ProcessMode::Offline { 1 } else { 0 };
            let index = if fail { 2 } else { active };
            if mode == ProcessMode::Offline {
                process(&mut synth, 1, 91, mode, None);
            } else if fail {
                process(&mut synth, 2, 0, mode, None);
                let deadline = Instant::now() + Duration::from_secs(5);
                while !synth.loader.worker_responded() {
                    assert!(Instant::now() < deadline);
                    std::thread::yield_now();
                }
            }
            let audio = process(&mut synth, index, 4096, mode, Some(Message::NoteOff(KEY)));
            assert!(!synth.held.any());
            assert!(audio[0].iter().any(|x| x.abs() > 0.001));
            let tail = process(&mut synth, index, 2048, mode, None);
            if fail && !panic {
                process(&mut synth, 3, 2048, ProcessMode::Offline, None);
                assert!(synth.loader.settled(3));
            }
            (audio, tail)
        };
        assert!(play(true) == play(false));
    }
}

#[test]
fn build_failure_keeps_playing_and_delivers_note_off() {
    failed_switch(false);
}

#[test]
fn worker_panic_keeps_playing_and_delivers_note_off() {
    failed_switch(true);
}

#[test]
fn a_build_that_takes_the_shutdown_wake_does_not_hold_up_the_drop() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, mpsc};

    let limit = Duration::from_secs(10);
    let done = Arc::new(AtomicBool::new(false));
    let (woken, wakes) = mpsc::channel();
    let flag = done.clone();
    // Waits as `OnceLock` does on macOS.
    let mut loader = Loader::waiting(move || {
        woken.send(std::thread::current()).unwrap();
        while !flag.load(Ordering::Acquire) {
            std::thread::park();
            woken.send(std::thread::current()).unwrap();
        }
    });
    loader.get(2, [0.; MACROS], &Keys::new(), ProcessMode::Realtime);
    wakes.recv_timeout(limit).unwrap();
    let (dropped, end) = mpsc::channel();
    std::thread::spawn(move || {
        drop(loader);
        dropped.send(()).unwrap();
    });
    let worker = wakes.recv_timeout(limit).unwrap();
    // Parked again, it spends the last wake here too.
    std::thread::sleep(Duration::from_millis(100));
    done.store(true, Ordering::Release);
    worker.unpark();
    end.recv_timeout(limit).expect("the drop returns");
}

#[test]
fn program_names_match_the_patch_at_each_saved_index() {
    for (index, (id, _)) in PROGRAMS.iter().enumerate() {
        let preset = AutoSynth::PRESETS[index];
        let name = bank::preset(index).patch().unwrap().instrument.name;
        assert_eq!(preset.id(), *id);
        assert_eq!(preset.name(), name);
        assert_eq!(preset.value(&AutoSynth::PARAMETERS[0]), index as f64);
        assert_eq!(AutoSynth::PARAMETERS[0].text(index as f64), name);
    }
}

#[test]
fn silent_frames_still_advance_the_next_notes_beat() {
    let (host, _) = host("pulse_bass", 48000.);
    let hit = [
        Event::new(0, Message::NoteOn(KEY)),
        Event::new(512, Message::NoteOff(KEY)),
    ];
    let play_after = |extra| {
        host.reset();
        play(&host, 1024, &hit);
        for _ in 0..60 {
            play(&host, 8000, &[]);
        }
        let gap = play(&host, extra, &[]);
        assert!(gap.iter().flatten().all(|&x| x == 0.));
        play(&host, 4096, &hit)
    };
    assert!(play_after(4096) != play_after(8192));
}

fn bend(value: f32) -> Message<'static> {
    Message::PitchBend { channel: 1, value }
}

#[test]
fn wheels_follow_events_without_writing_automation() {
    let run = |events: &[Event<'_>], knob| {
        let (h, _) = host("acid", 48000.);
        h.parameters().set_plain(1usize, knob);
        let audio = play(&h, 4096, events);
        assert_eq!(h.parameters().plain(1usize), knob);
        audio
    };
    let on = Event::new(0, Message::NoteOn(KEY));
    let plain = run(&[on], 0.);
    for change in [bend(1.), cc(1, 1.)] {
        let late = run(&[on, Event::new(1213, change)], 0.);
        assert_ne!(late, plain);
        assert_eq!(&late[0][..1213], &plain[0][..1213]);
    }
    let full = run(&[on], 1.);
    assert_ne!(plain, full);
    assert_eq!(run(&[Event::new(0, cc(1, 1.)), on], -0.5), full);
    assert_eq!(
        run(
            &[Event::new(0, cc(1, 1.)), Event::new(0, cc(1, 0.)), on],
            -0.5
        ),
        run(&[on], -0.5)
    );
}

#[test]
fn wheels_survive_a_switch_and_reset_with_transport() {
    let on = Event::new(0, Message::NoteOn(KEY));
    let wheels = [Event::new(0, bend(-1.)), Event::new(0, cc(1, 1.))];
    let h = TestHost::<AutoSynth>::new();
    h.activate(48000., 8192, ProcessMode::Offline).unwrap();
    play(&h, 128, &wheels);
    select(&h, "pulse_bass");
    let switched = play(&h, 4096, &[on]);
    h.reset();
    let plain = play(&h, 4096, &[on]);
    assert_ne!(switched, plain);
    h.reset();
    assert_eq!(switched, play(&h, 4096, &[wheels[0], wheels[1], on]));
    h.reset();
    play(&h, 1, &wheels);
    h.reset();
    assert_eq!(plain, play(&h, 4096, &[on]));
}

#[test]
fn transport_sets_the_tempo_before_the_first_note_and_after_switching() {
    let run = |tempo, switched: bool| {
        let h = TestHost::<AutoSynth>::new();
        if !switched {
            select(&h, "pulse_bass");
        }
        h.activate(48000., 8192, ProcessMode::Offline).unwrap();
        let clock = Transport::default().with_tempo(tempo);
        let mut l = vec![0.; 32000];
        let mut r = vec![0.; 32000];
        if switched {
            h.process(&mut [&mut l[..128], &mut r[..128]], clock);
            select(&h, "pulse_bass");
        }
        let on = [Event::new(0, Message::NoteOn(KEY))];
        for (i, (a, b)) in l.chunks_mut(8000).zip(r.chunks_mut(8000)).enumerate() {
            h.process_events(
                8000,
                &mut [a, b],
                None,
                if i == 0 { &on } else { &[] },
                if switched {
                    Transport::default().with_tempo((i == 1).then_some(999.))
                } else {
                    clock
                },
            );
        }
        if switched {
            h.reset();
            let mut restored = Vec::new();
            for i in 0..4 {
                restored.extend_from_slice(&play(&h, 8000, if i == 0 { &on } else { &[] })[0]);
            }
            return (l, restored);
        }
        (l, Vec::new())
    };
    let original = run(None, false).0;
    assert!(original == run(Some(132.), false).0);
    assert!(original == run(Some(0.), false).0);
    let faster = run(Some(180.), false).0;
    assert!(original != faster);
    let (switched, restored) = run(Some(180.), true);
    assert!(faster == switched);
    assert!(restored == original);
}

const USER: &[u8] = br#"{"about":"web","instrument":{"name":"Pure","voice_nodes":[{"id":"osc","type":"osc","params":{"wave":"sine"}}],"voice_out":"osc","macros":[{"name":"Octave","default":0,"maps":[{"to":"osc.ratio","min":1,"max":2}]}]},"example":{"beats":1,"bpm":120}}"#;

#[test]
fn web_state_survives_reload_and_invalid_edits() {
    let a = TestHost::<AutoSynth>::new();
    let b = TestHost::<AutoSynth>::new();
    let on = [Event::new(0, Message::NoteOn(KEY))];
    a.activate(48000., 8192, ProcessMode::Offline).unwrap();
    let factory = play(&a, 4096, &on);
    a.reset();
    a.restore(USER, StateKind::Preset).unwrap();
    let user = play(&a, 4096, &on);
    assert!(user != factory);
    assert!(user[0].iter().any(|x| x.abs() > 0.01));
    assert_eq!(
        a.plugin().parameter_name(1, a.parameters()).unwrap(),
        "1 · Octave"
    );
    let saved = a.save(StateKind::Project);
    for broken in [b"{}".as_slice(), &USER[..100], &vec![b' '; (1 << 20) + 1]] {
        assert!(a.restore(broken, StateKind::Preset).is_err());
        assert_eq!(a.save(StateKind::Project), saved);
    }
    b.restore(&saved, StateKind::Project).unwrap();
    b.activate(48000., 8192, ProcessMode::Realtime).unwrap();
    assert!(user == play(&b, 4096, &on));
    assert_eq!(b.save(StateKind::Project), saved);
    a.reset();
    assert!(a.apply_preset(0));
    assert!(play(&a, 4096, &on) == factory);
}

#[test]
fn replacement_json_reaches_an_active_processor() {
    let h = TestHost::<AutoSynth>::new();
    let on = [Event::new(0, Message::NoteOn(KEY))];
    h.restore(USER, StateKind::Preset).unwrap();
    h.activate(48000., 8192, ProcessMode::Offline).unwrap();
    let before = play(&h, 4096, &on);
    h.reset();
    let replacement = std::str::from_utf8(USER)
        .unwrap()
        .replace("sine", "triangle")
        .replace("\"about\":\"web\",", "")
        .replace("example", "performance");
    h.restore(replacement.as_bytes(), StateKind::Preset)
        .unwrap();
    let after = play(&h, 4096, &on);
    assert!(before != after);
    h.reset();
    assert!(after == play(&h, 4096, &on));
}

#[test]
fn refuse_a_chain_that_would_fail_at_another_host_rate() {
    // At 48 kHz the three lookaheads round to 480 frames. At 44.1 kHz
    // they still need 480 and no longer fit our reported latency.
    let chain=br#"{"instrument":{"oversample":1,"voice_nodes":[{"id":"osc","type":"osc"}],"voice_out":"osc","shared_nodes":[
        {"id":"a","type":"limiter","inputs":{"in":"voices"},"params":{"lookahead_ms":3.3}},
        {"id":"b","type":"limiter","inputs":{"in":"a"},"params":{"lookahead_ms":3.3}},
        {"id":"c","type":"limiter","inputs":{"in":"b"},"params":{"lookahead_ms":3.3}}],"out":"c"},
        "performance":{"beats":1,"bpm":120}}"#;
    let h = TestHost::<AutoSynth>::new();
    h.restore(USER, StateKind::Preset).unwrap();
    let before = h.save(StateKind::Project);
    assert!(h.restore(chain, StateKind::Preset).is_err());
    assert_eq!(h.save(StateKind::Project), before);
    h.activate(44100., 1024, ProcessMode::Realtime).unwrap();
    let audio = play(&h, 1024, &[Event::new(0, Message::NoteOn(KEY))]);
    assert!(audio[0].iter().all(|v| v.is_finite()));
    assert!(audio[0].iter().any(|v| v.abs() > 0.001));
}

#[test]
fn imported_json_keeps_the_output_guard() {
    let h = TestHost::<AutoSynth>::new();
    let loud=br#"{"instrument":{"guard":"off","voice_nodes":[{"id":"osc","type":"osc"},{"id":"boost","type":"amp","params":{"level_db":12},"inputs":{"in":"osc"}}],"voice_out":"boost"},"performance":{"beats":1,"bpm":120}}"#;
    h.restore(loud, StateKind::Preset).unwrap();
    h.parameters().set_plain(MACROS + 1, 1.);
    h.activate(48000., 4096, ProcessMode::Realtime).unwrap();
    let audio = play(&h, 4096, &[Event::new(0, Message::NoteOn(KEY))]);
    assert!(audio[0].iter().all(|v| v.abs() < 1.));
    assert!(audio[0].iter().any(|v| v.abs() > 0.5));
}
