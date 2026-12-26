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
            let mut live = autosynth::Live::prepare(&patch, 48000, 512).unwrap();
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
        loader: Loader::new(0, Rate::new(48000.), 128).unwrap(),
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
