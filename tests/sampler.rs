//! The sampler: recordings made here in code, played back.

mod common;

use autosynth::sample::Sample;
use autosynth::variant::Patch;
use autosynth::{Options, Registry, Rejected, Rendered};
use common::{at_hz, cents, pitch, rms_db};
use serde_json::{json, Value};
use std::f64::consts::PI;
use std::path::PathBuf;

const RATE: u32 = 48_000;

/// A patch of one sampler heard as it is, two bars at 120.
fn plain(zones: Value, notes: Value) -> Value {
    json!({
        "instrument": {
            "voice": {"mode": "poly", "polyphony": 8},
            "voice_nodes": [{"id": "s", "type": "sampler", "params": {"zones": zones}}],
            "voice_out": "s", "out": "voices"
        },
        "performance": {"bpm": 120, "bars": 2, "loop": false, "notes": notes}
    })
}

/// The same behind an amp with an envelope that opens and closes in 5 ms.
fn held(zones: Value, notes: Value) -> Value {
    let mut v = plain(zones, notes);
    let nodes = v["instrument"]["voice_nodes"].as_array_mut().unwrap();
    nodes.push(json!({"id": "e", "type": "adsr", "params": {"attack_ms": 5, "sustain": 1, "release_ms": 5}}));
    nodes.push(json!({"id": "a", "type": "amp", "inputs": {"in": "s", "gain": "e"}}));
    v["instrument"]["voice_out"] = json!("a");
    v
}

fn note(name: &str, beat: f64, beats: f64) -> Value {
    json!({"bar": (beat / 4.0) as u32, "beat": beat % 4.0, "length_beats": beats, "note": name})
}

fn sine(hz: f64, rate: u32, seconds: f64) -> Vec<f32> {
    let n = (seconds * f64::from(rate)) as usize;
    let of = |i| (0.5 * (2.0 * PI * hz * i as f64 / f64::from(rate)).sin()) as f32;
    (0..n).map(of).collect()
}

/// Noise that begins and ends in silence, from -0.5 to 0.5.
fn noise(n: usize, key: u64) -> Vec<f32> {
    let mut x = key.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    let of = |i: usize| {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        if i == 0 || i + 1 == n {
            0.0
        } else {
            (x >> 40) as f32 / (1u32 << 24) as f32 - 0.5
        }
    };
    (0..n).map(of).collect()
}

fn with(samples: Vec<(&str, u32, Vec<Vec<f32>>)>) -> Registry {
    let mut r = Registry::standard();
    for (name, rate, x) in samples {
        r.add_sample(name, Sample::new(rate, x).unwrap()).unwrap();
    }
    r
}

fn try_play(v: &Value, r: &Registry, o: &Options) -> Result<Rendered, Rejected> {
    Patch::from_json(v)?.plan(r)?.render(o)
}

fn play(v: &Value, r: &Registry) -> Rendered {
    try_play(v, r, &Options::default()).unwrap_or_else(|e| panic!("{e}"))
}

/// The level of all that is not a sine of this pitch, in dB of a full tone of
/// 0.5; and what there is of the sine.
fn beside(x: &[f32], hz: f64) -> (f64, f64) {
    let w = 2.0 * PI * hz / f64::from(RATE);
    let (mut ss, mut cc, mut sc, mut xs, mut xc) = (0.0, 0.0, 0.0, 0.0, 0.0);
    for (i, x) in x.iter().enumerate() {
        let ((s, c), x) = ((w * i as f64).sin_cos(), f64::from(*x));
        ss += s * s;
        cc += c * c;
        sc += s * c;
        xs += x * s;
        xc += x * c;
    }
    let det = ss * cc - sc * sc;
    let (a, b) = ((xs * cc - xc * sc) / det, (xc * ss - xs * sc) / det);
    let left = x.iter().enumerate().map(|(i, x)| {
        let (s, c) = (w * i as f64).sin_cos();
        (f64::from(*x) - a * s - b * c).powi(2)
    });
    let left = left.sum::<f64>() / x.len() as f64;
    let db = |p: f64| 10.0 * (p.max(1e-30) / 0.125).log10();
    (db(left), db((a * a + b * b) / 2.0))
}

/// Plays a tone recorded on C4 so many semitones off; what is beside it, or
/// all there is when it goes over the output's band.
fn stray(st: i32, hz: f64, rate: u32) -> (f64, f64) {
    let ratio = f64::from(st).exp2().powf(1.0 / 12.0);
    let r = with(vec![(
        "t.wav",
        rate,
        vec![sine(hz, rate, 0.4 * ratio + 0.1)],
    )]);
    let mut v = plain(json!([{"sample": "t.wav"}]), json!([note("C4", 0.0, 1.0)]));
    v["instrument"]["voice_nodes"][0]["params"]["tune_st"] = json!(st);
    let x = play(&v, &r).left;
    let x = &x[4800..14_400];
    if hz * ratio > 0.5 * f64::from(RATE) {
        return (rms_db(x) + 9.03, f64::NEG_INFINITY);
    }
    beside(x, hz * ratio)
}

fn bare() -> Options {
    Options::default()
}

/// Without oversampling, so that nothing filters what comes out.
fn direct(mut v: Value) -> Value {
    v["instrument"]["oversample"] = json!(1);
    v
}

#[test]
fn at_its_root_and_rate_a_recording_comes_out_as_it_is() {
    let (l, r) = (noise(20_000, 1), noise(20_000, 2));
    let reg = with(vec![
        ("mono.wav", RATE, vec![l.clone()]),
        ("both.wav", RATE, vec![l.clone(), r.clone()]),
    ]);
    for (name, right) in [("mono.wav", &l), ("both.wav", &r)] {
        let zones = json!([{"sample": name, "root": "E2"}]);
        let x = play(&direct(plain(zones, json!([note("E2", 1.0, 0.1)]))), &reg);
        let at = 24_000;
        assert!(x.left[..at].iter().all(|x| *x == 0.0));
        assert!(x.left[at..at + 20_000] == l, "{name}: the left differs");
        assert!(x.right[at..at + 20_000] == **right, "{name}: the right");
        // The note was long over: without an envelope it plays to its end.
        assert!(x.left[at + 20_000..].iter().all(|x| *x == 0.0));
    }
}

#[test]
fn it_is_in_tune_from_any_root_and_rate() {
    for (rate, root, hz) in [
        (44_100, "A4", 440.0),
        (48_000, "A3", 220.0),
        (96_000, "F#5", 739.988_845),
    ] {
        let reg = with(vec![("t.wav", rate, vec![sine(hz, rate, 8.0)])]);
        for (key, tune, st, bend) in [
            ("A4", 0.0, 0.0, 0.0),
            ("D3", 0.0, 0.0, 0.0),
            ("C5", 37.0, -3.0, 0.0),
            ("A4", -20.0, 0.2, -7.5),
        ] {
            let zones = json!([{"sample": "t.wav", "root": root, "tune_cents": tune}]);
            let mut n = note(key, 0.0, 4.0);
            n["bend"] = json!([{"beat": 0, "value": bend}]);
            let mut v = plain(zones, json!([n]));
            v["instrument"]["voice_nodes"][0]["params"]["tune_st"] = json!(st);
            let midi = match key {
                "A4" => 69.0,
                "D3" => 50.0,
                _ => 72.0,
            };
            let due = 440.0 * f64::exp2((midi - 69.0 + st + tune / 100.0 + bend) / 12.0);
            let x = play(&v, &reg).left;
            let off = cents(pitch(&x[4800..52_800], RATE, due), due);
            assert!(off.abs() < 0.02, "{rate} {root} {key}: {off:.4} cents");
        }
    }
}

#[test]
fn a_glide_and_a_tied_note_keep_the_recording_going() {
    let reg = with(vec![
        ("low.wav", RATE, vec![sine(261.625_565, RATE, 8.0)]),
        ("high.wav", RATE, vec![sine(3000.0, RATE, 8.0)]),
    ]);
    let zones = json!([{"sample": "low.wav", "keys": ["C1", "F4"]}, {"sample": "high.wav", "keys": ["F#4", "C8"]}]);
    let mut v = held(zones, json!([note("C4", 0.0, 1.0), note("C5", 1.0, 1.0)]));
    v["instrument"]["voice"] =
        json!({"mode": "mono", "legato": true, "glide_ms": 50, "glide": "always"});
    v["performance"]["notes"][1]["slide"] = json!(true);
    let x = play(&v, &reg).left;
    let off = cents(pitch(&x[30_000..46_000], RATE, 523.251_131), 523.251_131);
    assert!(off.abs() < 0.1, "{off} cents");
    let step = |x: &[f32]| {
        x.windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0, f32::max)
    };
    assert!(
        step(&x[23_000..30_000]) < 0.036,
        "it clicks: {}",
        step(&x[23_000..30_000])
    );
}

#[test]
fn nothing_strays_from_two_octaves_down_to_one_up() {
    for rate in [44_100, 48_000] {
        for st in [-24, -7, 0, 5, 12, 24] {
            for part in [0.05, 0.3, 0.44] {
                // Over the output's band the engine's own filter speaks.
                let hz = part * f64::from(rate);
                let out = hz * f64::from(st).exp2().powf(1.0 / 12.0);
                if (20_000.0..28_000.0).contains(&out) {
                    continue;
                }
                let (stray, tone) = stray(st, hz, rate);
                assert!(stray < -80.0, "{rate} {st} {part}: {stray:.1} dB");
                assert!(
                    out > 20_000.0 || tone.abs() < 0.05,
                    "{rate} {st} {part}: {tone:.2} dB"
                );
            }
        }
    }
}

/// Up an octave without oversampling the kernel ends at the output's band.
#[test]
fn the_kernel_cuts_where_the_band_ends() {
    let r = |part: f64| {
        let hz = part * 12_000.0;
        let r = with(vec![("t.wav", RATE, vec![sine(hz, RATE, 1.0)])]);
        let mut v = direct(plain(
            json!([{"sample": "t.wav"}]),
            json!([note("C4", 0.0, 0.8)]),
        ));
        v["instrument"]["voice_nodes"][0]["params"]["tune_st"] = json!(12);
        rms_db(&play(&v, &r).left[4800..14_400]) + 9.03
    };
    let (within, over, gone) = (r(0.9), r(1.04), r(1.12));
    assert!(within.abs() < 0.1, "{within}");
    assert!((over + 16.9).abs() < 0.5, "{over}");
    assert!(gone < -84.0, "{gone}");
}

/// What a loop is, frame by frame.
fn unrolled(x: &[f32], start: usize, end: usize, fade: usize, n: usize) -> Vec<f32> {
    let at = |i: usize| {
        let k = if i < end {
            i
        } else {
            start + (i - start) % (end - start)
        };
        let mix = if k + fade >= end {
            (k + fade - end) as f32 / fade.max(1) as f32
        } else {
            0.0
        };
        if mix > 0.0 {
            x[k] * (1.0 - mix) + x[k + start - end] * mix
        } else {
            x[k]
        }
    };
    (0..n).map(at).collect()
}

#[test]
fn a_loop_is_its_frames_again_and_again() {
    let x = noise(9000, 3);
    let reg = with(vec![("n.wav", RATE, vec![x.clone()])]);
    for (start, end, fade) in [
        (3000, 8000, 0),
        (3000, 8000, 1500),
        (40, 47, 0),
        (0, 9000, 0),
        (5000, 5001, 0),
    ] {
        let zones =
            json!([{"sample": "n.wav", "loop": {"start": start, "end": end, "crossfade": fade}}]);
        let y = play(&direct(plain(zones, json!([note("C4", 0.0, 2.0)]))), &reg).left;
        let due = unrolled(&x, start, end, fade, 47_000);
        let off = y
            .iter()
            .zip(&due)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0, f32::max);
        assert!(off < 1e-6, "{start} to {end}: off by {off}");
        // Nothing else ends it, so it stops with the note.
        assert!(y[48_300..].iter().all(|x| *x == 0.0));
    }
}

#[test]
fn a_loop_has_no_seam_at_any_pitch() {
    // 100 whole cycles, then a loop that does not fit the wave.
    let x = sine(480.0, RATE, 1.0);
    let reg = with(vec![("s.wav", RATE, vec![x])]);
    for st in [-13.3, 0.7, 18.6] {
        let of = |start: u32, end: u32, fade: u32| {
            let zones = json!([{"sample": "s.wav", "loop": {"start": start, "end": end, "crossfade": fade}}]);
            let mut v = plain(zones, json!([note("C4", 0.0, 4.0)]));
            v["instrument"]["voice_nodes"][0]["params"]["tune_st"] = json!(st);
            play(&v, &reg).left[9600..90_000].to_vec()
        };
        let hz = 480.0 * f64::exp2(st / 12.0);
        let stray = beside(&of(5000, 15_000, 0), hz).0;
        assert!(stray < -80.0, "{st}: {stray:.1} dB beside the tone");
        // The step of the tone itself, and what a hard seam adds.
        let step = |x: &[f32]| {
            x.windows(2)
                .map(|w| (w[1] - w[0]).abs())
                .fold(0.0, f32::max)
        };
        let own = (0.5 * 2.0 * PI * hz / f64::from(RATE)) as f32;
        let (hard, soft) = (step(&of(5000, 15_025, 0)), step(&of(5000, 15_025, 4000)));
        assert!(hard > 3.0 * own, "{st}: {hard} for {own}");
        assert!(soft < 1.02 * own, "{st}: {soft} for {own}");
    }
}

/// However short a loop is and wherever it starts, it sounds as the same
/// frames written out, with what stands before it heard once.
#[test]
fn a_loop_sounds_as_one_written_out() {
    let mut quiet = vec![0.0; 700];
    quiet.extend(noise(40, 8));
    let long = noise(3000, 9);
    for (x, start, end) in [(quiet, 500, 532), (long, 2000, 2900)] {
        let mut x = x;
        if start == 500 {
            let tone = noise(32, 8);
            x[500..532].copy_from_slice(&tone);
        }
        let out = unrolled(&x, start, end, 0, 60_000);
        let r = with(vec![
            ("loop.wav", RATE, vec![x]),
            ("out.wav", RATE, vec![out]),
        ]);
        for st in [-5.3, 7.0, 24.0] {
            let of = |zone: Value| {
                let mut v = direct(plain(json!([zone]), json!([note("C4", 0.0, 1.0)])));
                v["instrument"]["voice_nodes"][0]["params"]["tune_st"] = json!(st);
                play(&v, &r).left[..12_000].to_vec()
            };
            let a = of(json!({"sample": "loop.wav", "loop": {"start": start, "end": end}}));
            let b = of(json!({"sample": "out.wav"}));
            let off = a.iter().zip(&b).map(|(a, b)| (a - b).abs());
            let off = off.fold(0.0, f32::max);
            assert!(off < 1e-5, "{start} to {end} at {st}: off by {off}");
        }
    }
}

/// A recording cut right at its attack keeps it: against the same one with a
/// silent frame ahead, and against its own peak.
#[test]
fn a_tight_cut_keeps_its_attack() {
    for rate in [22_050, 44_100, 48_000, 96_000] {
        let hit = |ahead: usize| -> Vec<f32> {
            let of = |i: u32| 0.4 * (-f64::from(i) / f64::from(rate) / 0.00125).exp() as f32;
            let silence = std::iter::repeat_n(0.0, ahead);
            silence.chain((0..rate / 5).map(of)).collect()
        };
        let r = with(vec![
            ("cut.wav", rate, vec![hit(0)]),
            ("ahead.wav", rate, vec![hit(1)]),
        ]);
        for st in [-24.0, -12.0, -5.3, 0.0, 3.0, 7.0, 12.0] {
            let peak = |name: &str| {
                let mut v = plain(json!([{"sample": name}]), json!([note("C4", 0.5, 0.2)]));
                v["instrument"]["voice_nodes"][0]["params"]["tune_st"] = json!(st);
                let x = play(&v, &r).left;
                f64::from(x.iter().fold(0.0f32, |a, x| a.max(x.abs())))
            };
            let (cut, ahead) = (peak("cut.wav"), peak("ahead.wav"));
            let lost = 20.0 * (ahead.max(0.4) / cut).log10();
            assert!(lost < 0.5, "{rate} at {st}: {lost:.2} dB of the attack");
        }
    }
}

/// Which of the tones at 1, 2, 3... kHz each half beat holds; 0 is silence.
fn heard(x: &[f32], count: usize) -> Vec<usize> {
    let part = |k: usize| &x[k * 12_000 + 1000..k * 12_000 + 9000];
    let of = |k: usize| {
        (1..=8)
            .find(|t| at_hz(part(k), RATE, *t as f64 * 1000.0) > -20.0)
            .unwrap_or(0)
    };
    (0..count).map(of).collect()
}

/// Eight tones, `1.wav` at 1 kHz and on.
fn tones() -> Registry {
    let mut r = Registry::standard();
    for k in 1..=8 {
        let s = Sample::new(RATE, vec![sine(1000.0 * f64::from(k), RATE, 0.2)]);
        r.add_sample(&format!("{k}.wav"), s.unwrap()).unwrap();
    }
    r
}

#[test]
fn the_key_and_the_velocity_choose_the_zone() {
    let zone = |k: u32, root: &str, low: &str, high: &str, from: f64, to: f64| json!({"sample": format!("{k}.wav"), "root": root, "keys": [low, high], "velocity": [from, to]});
    let zones = json!([
        // The upper one first, so that it would win if 0.5 were in it.
        zone(2, "C2", "C2", "C2", 0.5, 1.0),
        zone(1, "C2", "C2", "C2", 0.0, 0.5),
        zone(3, "D2", "C#2", "D2", 0.0, 1.0),
    ]);
    let play_at = |name: &str, beat: f64, velocity: f64| {
        let mut n = note(name, beat, 0.1);
        n["velocity"] = json!(velocity);
        n
    };
    let notes = json!([
        play_at("C2", 0.0, 0.5),
        play_at("C2", 0.5, 0.51),
        play_at("C2", 1.0, 0.01),
        play_at("D2", 1.5, 1.0),
        play_at("D#2", 2.0, 1.0),
        play_at("C2", 2.5, 1.0),
    ]);
    let v = plain(zones, notes);
    let r = tones();
    assert_eq!(heard(&play(&v, &r).left, 6), [1, 2, 1, 3, 0, 2]);
    let p = Patch::from_json(&v).unwrap();
    let plan = p.plan(&r).unwrap();
    let n = plan.notices();
    assert_eq!(n.len(), 1, "{n:?}");
    assert!(
        n[0].starts_with("s: no zone takes 1 of 6 notes, the first D#2"),
        "{n:?}"
    );
}

#[test]
fn several_zones_take_turns_or_are_drawn() {
    let zones: Vec<Value> = (1..=3)
        .map(|k| json!({"sample": format!("{k}.wav")}))
        .collect();
    // C4 plays them as they are; C5 between has a count of its own.
    let names = ["C4", "C4", "C5", "C4", "C5", "C4", "C4"];
    let notes = names.iter().enumerate();
    let notes: Vec<Value> = notes.map(|(k, n)| note(n, k as f64 * 0.5, 0.1)).collect();
    let mut v = plain(json!(zones), json!(notes));
    let r = tones();
    assert_eq!(heard(&play(&v, &r).left, 7), [1, 2, 2, 3, 4, 1, 2]);

    v["instrument"]["voice_nodes"][0]["params"]["repeat"] = json!("random");
    let notes: Vec<Value> = (0..16)
        .map(|k| note("C4", f64::from(k) * 0.5, 0.1))
        .collect();
    v["performance"]["notes"] = json!(notes);
    let a = heard(&play(&v, &r).left, 16);
    assert_eq!(a, heard(&play(&v, &r).left, 16));
    assert!((1..=3).all(|k| a.contains(&k)), "{a:?}");
    v["performance"]["seed"] = json!(5);
    assert_ne!(a, heard(&play(&v, &r).left, 16));

    let notes: Vec<Value> = (0..120)
        .map(|k| note("C4", f64::from(k) * 0.5, 0.1))
        .collect();
    v["performance"]["notes"] = json!(notes);
    v["performance"]["bars"] = json!(16);
    let a = heard(&play(&v, &r).left, 120);
    for z in 1..=3 {
        let n = a.iter().filter(|k| **k == z).count();
        assert!((25..=55).contains(&n), "zone {z}: {n} of 120");
    }
}

#[test]
fn a_part_is_the_same_as_in_the_whole() {
    let mut r = tones();
    let long = Sample::new(44_100, vec![noise(60_000, 7), noise(60_000, 8)]).unwrap();
    r.add_sample("long.wav", long).unwrap();
    let zones = json!([
        {"sample": "1.wav", "keys": ["C4", "C4"]}, {"sample": "2.wav", "keys": ["C4", "C4"]},
        {"sample": "long.wav", "keys": ["D4", "C8"], "loop": {"start": 9000, "end": 50_000, "crossfade": 3000}},
    ]);
    let mut notes: Vec<Value> = (0..7).map(|k| note("C4", f64::from(k), 0.5)).collect();
    notes.extend([note("A4", 0.5, 3.0), note("E4", 2.0, 4.0)]);
    let v = held(zones, json!(notes));
    let whole = play(&v, &r);
    let again = play(&v, &r);
    assert!(whole.left == again.left && whole.right == again.right);
    let o = Options {
        window: Some((3.0, 2.0)),
        ..bare()
    };
    let part = try_play(&v, &r, &o).unwrap();
    let n = part.left.len();
    assert!(n >= 48_000);
    assert!(part.left[..] == whole.left[72_000..72_000 + n]);
    assert!(part.right[..] == whole.right[72_000..72_000 + n]);
}

#[test]
fn nothing_clicks_at_a_start_an_end_or_a_new_note() {
    // At 100 Hz a tone moves by 0.0066 a sample; it is cut where it is loudest.
    let x = sine(100.0, RATE, 0.5025);
    let r = with(vec![
        ("t.wav", RATE, vec![x.clone()]),
        ("late.wav", RATE, vec![x[120..].to_vec()]),
    ]);
    let step = |x: &[f32]| {
        x.windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0, f32::max)
    };
    let start = |v: &mut Value, ms: f64| {
        v["instrument"]["voice_nodes"][0]["params"]["start_ms"] = json!(ms)
    };
    for (name, ms) in [
        ("t.wav", 0.0),
        ("t.wav", 2.5),
        ("late.wav", 0.5),
        ("t.wav", 400.0),
    ] {
        let mut v = plain(json!([{"sample": name}]), json!([note("C4", 0.5, 0.2)]));
        start(&mut v, ms);
        let y = play(&v, &r).left;
        assert!(rms_db(&y[12_100..14_000]) > -13.0);
        assert!(
            step(&y) < 0.02,
            "{name} from {ms} ms: a step of {}",
            step(&y)
        );
    }
    // One voice, struck again in the middle of the tone, twice within 4 ms.
    let mut v = plain(
        json!([{"sample": "t.wav"}]),
        json!([
            note("C4", 0.0, 0.1),
            note("C4", 0.2, 0.1),
            note("C4", 0.204, 0.1)
        ]),
    );
    v["instrument"]["voice"] = json!({"mode": "mono"});
    start(&mut v, 2.5);
    let y = play(&v, &r).left;
    assert!(step(&y) < 0.025, "struck again: a step of {}", step(&y));
    // The pitch jumps by an octave and back, the wave goes on.
    let mut v = plain(json!([{"sample": "t.wav"}]), json!([note("C4", 0.0, 4.0)]));
    v["instrument"]["voice_nodes"].as_array_mut().unwrap().push(
        json!({"id": "lfo", "type": "lfo", "params": {"shape": "square", "rate_hz": 9, "edge_ms": 0}}));
    v["instrument"]["modulation"] = json!([{"from": "lfo", "to": "s.tune_st", "amount": 6}]);
    let y = play(&v, &r).left;
    assert!(step(&y) < 0.012, "the pitch jumps: a step of {}", step(&y));
}

#[test]
fn an_envelope_ends_it_and_the_level_is_the_zones() {
    let r = with(vec![("t.wav", RATE, vec![sine(1000.0, RATE, 2.0)])]);
    let level = |db: f64| {
        let v = held(
            json!([{"sample": "t.wav", "level_db": db}]),
            json!([note("C4", 0.0, 1.0)]),
        );
        let x = play(&v, &r).left;
        assert!(rms_db(&x[24_500..]) < -200.0, "it goes on");
        rms_db(&x[4800..19_200])
    };
    assert!((level(-12.0) - level(0.0) + 12.0).abs() < 0.01);
}

/// A WAV file by hand.
fn wav(tag: u16, bits: u16, channels: u16, rate: u32, data: &[u8]) -> Vec<u8> {
    let frame = channels * bits / 8;
    let mut f = Vec::new();
    let long = tag == 0xFFFE;
    f.extend(b"RIFF");
    f.extend(0u32.to_le_bytes());
    f.extend(b"WAVEfmt ");
    f.extend(if long { 40u32 } else { 16 }.to_le_bytes());
    f.extend(tag.to_le_bytes());
    f.extend(channels.to_le_bytes());
    f.extend(rate.to_le_bytes());
    f.extend((rate * u32::from(frame)).to_le_bytes());
    f.extend(frame.to_le_bytes());
    f.extend(bits.to_le_bytes());
    if long {
        f.extend([22, 0, bits as u8, 0, 3, 0, 0, 0]);
        f.extend([
            1, 0, 0, 0, 0, 0, 0x10, 0, 0x80, 0, 0, 0xAA, 0, 0x38, 0x9B, 0x71,
        ]);
    }
    // A chunk of odd length before the sound.
    f.extend(b"LIST");
    f.extend(3u32.to_le_bytes());
    f.extend([1, 2, 3, 0]);
    f.extend(b"data");
    f.extend((data.len() as u32).to_le_bytes());
    f.extend(data);
    f
}

fn parse(f: &[u8]) -> Result<Sample, String> {
    Sample::from_wav(&mut std::io::Cursor::new(f))
}

#[test]
fn every_format_is_read_to_the_bit() {
    let x = [0.0f32, 0.5, -1.0, 0.25, -0.125, 0.75];
    let int = |bits: u32| -> Vec<u8> {
        let of = |x: &f32| ((f64::from(*x) * 2f64.powi(bits as i32 - 1)) as i32).to_le_bytes();
        x.iter()
            .flat_map(|x| of(x)[..bits as usize / 8].to_vec())
            .collect()
    };
    let float: Vec<u8> = x.iter().flat_map(|x| x.to_le_bytes()).collect();
    for (tag, bits, data) in [
        (1, 16, int(16)),
        (1, 24, int(24)),
        (1, 32, int(32)),
        (3, 32, float),
        (0xFFFE, 24, int(24)),
    ] {
        let s = parse(&wav(tag, bits, 1, 44_100, &data)).unwrap();
        assert_eq!(
            (s.rate(), s.channels()),
            (44_100, &[x.to_vec()][..]),
            "{tag} {bits}"
        );
        let s = parse(&wav(tag, bits, 2, 96_000, &data)).unwrap();
        let sides = [vec![0.0, -1.0, -0.125], vec![0.5, 0.25, 0.75]];
        assert_eq!(s.channels(), &sides[..], "{tag} {bits}");
    }
    // The last bit counts.
    let last = |bits: u16, data: &[u8]| {
        let s = parse(&wav(1, bits, 1, 48_000, data)).unwrap();
        f64::from(s.channels()[0][0]) * f64::from(bits - 1).exp2()
    };
    assert_eq!(last(16, &[2, 1]), 258.0);
    assert_eq!(last(24, &[3, 2, 1]), 66_051.0);
    assert_eq!(last(24, &[255, 255, 255]), -1.0);
    assert_eq!(last(32, &[4, 3, 2, 0]), 131_844.0);
}

#[test]
fn a_broken_file_is_refused_and_never_a_panic() {
    let good = wav(1, 16, 2, RATE, &[7; 64]);
    assert!(parse(&good).is_ok());
    for n in 0..good.len() {
        assert!(parse(&good[..n]).is_err(), "cut at {n}");
    }
    for at in 0..good.len() {
        for b in [0, 1, 0x7F, 0x80, 0xFF] {
            let mut f = good.clone();
            f[at] = b;
            let _ = parse(&f);
        }
    }
    let says = |f: &[u8], what: &str| {
        let e = parse(f).unwrap_err();
        assert!(e.contains(what), "{e}");
    };
    says(&wav(1, 8, 1, RATE, &[0; 8]), "8 bits");
    says(&wav(3, 64, 1, RATE, &[0; 8]), "64 bits");
    says(&wav(1, 16, 3, RATE, &[0; 12]), "3 channels");
    says(&wav(1, 16, 0, RATE, &[0; 12]), "0 channels");
    says(&wav(1, 16, 1, 4000, &[0; 12]), "4000 Hz");
    says(&wav(1, 16, 1, RATE, &[]), "empty");
    says(&wav(3, 32, 1, RATE, &f32::NAN.to_le_bytes()), "no number");
    says(&wav(3, 32, 1, RATE, &1e30f32.to_le_bytes()), "no number");
    // A header that promises more than there is allocates nothing.
    let mut f = good.clone();
    let at = f.len() - 68;
    f[at..at + 4].copy_from_slice(&u32::MAX.to_le_bytes());
    says(&f, "cut off");
    // Chunks without an end.
    let mut f = good[..12].to_vec();
    f.extend([0; 80_000]);
    says(&f, "no sound");
    assert!(Sample::new(RATE, vec![vec![0.0; 4], vec![0.0; 3]]).is_err());
}

fn folder(name: &str) -> PathBuf {
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join("sampler")
        .join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn refused(v: &Value, r: &Registry) -> autosynth::Issue {
    let e = try_play(v, r, &bare()).expect_err("it is refused");
    e.issues[0].clone()
}

#[test]
fn a_patch_reads_only_plain_files_of_the_folder() {
    let d = folder("plain");
    let good = wav(1, 16, 1, RATE, &[7; 64]);
    std::fs::write(d.join("a b#1.WAV"), &good).unwrap();
    std::fs::write(d.join("broken.wav"), b"RIFF").unwrap();
    std::fs::create_dir(d.join("dir.wav")).unwrap();
    std::fs::create_dir(d.join("in")).unwrap();
    std::fs::write(d.join("in/x.wav"), &good).unwrap();
    let outside = folder("outside").join("secret.wav");
    std::fs::write(&outside, &good).unwrap();
    let of = |name: &str| plain(json!([{"sample": name}]), json!([note("C4", 0.0, 1.0)]));
    let ask = |name: &str| {
        let v = of(name);
        let mut r = Registry::standard();
        let p = Patch::from_json(&v).unwrap();
        r.read_samples(&d, &p.instrument).unwrap();
        (v, r)
    };
    let (v, r) = ask("a b#1.WAV");
    play(&v, &r);

    let absolute = outside.to_str().unwrap();
    let long = format!("{}.wav", "a".repeat(100));
    for name in [
        "../outside/secret.wav",
        "..",
        ".wav",
        "in/x.wav",
        "in\\x.wav",
        absolute,
        "C:x.wav",
        "",
        "file:///x.wav",
        "https://a.b/x.wav",
        "./broken.wav",
        "x\n.wav",
        "x\0.wav",
        "x.txt",
        "NUL.wav",
        "com1.wav",
        "LPT².wav",
        &long,
    ] {
        let (v, r) = ask(name);
        let i = refused(&v, &r);
        assert_eq!(i.path, "instrument.voice_nodes[0].params.zones[0].sample");
        assert!(i.problem.contains("cannot name a sample"), "{name}: {i:?}");
        assert!(Registry::standard()
            .add_sample(name, Sample::new(RATE, vec![vec![0.0]]).unwrap())
            .is_err());
    }
    let some = Sample::new(RATE, vec![vec![0.0]]).unwrap();
    for name in ["comp.wav", "comb.wav", "com.wav", "com10.wav", "lpta.wav"] {
        let done = Registry::standard().add_sample(name, some.clone());
        assert_eq!(done, Ok(()), "{name}");
    }
    let says = |name: &str, what: &str| {
        let (v, r) = ask(name);
        let i = refused(&v, &r);
        assert_eq!(i.path, "instrument.voice_nodes[0].params.zones[0].sample");
        assert!(
            i.problem.contains(name) && i.problem.contains(what),
            "{i:?}"
        );
        i
    };
    says("broken.wav", "not a WAV file");
    says("dir.wav", "not a file");
    let i = says("brokn.wav", "did you mean broken.wav?");
    assert_eq!(
        i.allowed.as_deref(),
        Some("a b#1.WAV, broken.wav; not \"dir.wav\": it is not a file")
    );
    for (name, why) in [
        ("com1.wav", "Windows keeps it for a device"),
        ("a/b.wav", "it has a character"),
        ("kick", "it does not end in .wav"),
        (&long, "it is over 100 bytes"),
        (".a.wav", "it starts with a dot"),
    ] {
        let (v, r) = ask(name);
        let i = refused(&v, &r);
        assert!(i.problem.contains(why), "{i:?}");
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&outside, d.join("link.wav")).unwrap();
        says("link.wav", "links are not followed");
        std::os::unix::fs::symlink("nowhere", d.join("gone.wav")).unwrap();
        says("gone.wav", "links are not followed");
    }
    let i = refused(&of("a.wav"), &Registry::standard());
    assert!(
        i.problem.contains("a.wav") && i.problem.contains("no folder"),
        "{i:?}"
    );
    assert!(i.allowed.unwrap().contains("--samples DIR"));
}

#[test]
fn too_much_is_refused_before_it_is_read() {
    let d = folder("much");
    // Files with holes: long, and nothing on the disk.
    let make = |name: &str, channels: u16, frames: u32| {
        let bytes = frames * u32::from(channels) * 2;
        let mut head = wav(1, 16, channels, RATE, &[]);
        let at = head.len() - 4;
        head[at..].copy_from_slice(&bytes.to_le_bytes());
        std::fs::write(d.join(name), &head).unwrap();
        let f = std::fs::File::options()
            .write(true)
            .open(d.join(name))
            .unwrap();
        f.set_len(head.len() as u64 + u64::from(bytes)).unwrap();
    };
    make("long.wav", 1, 12_000_001);
    for k in 0..3 {
        make(&format!("{k}.wav"), 2, 11_000_000);
    }
    let ask = |names: &[&str]| {
        let zones: Vec<Value> = names.iter().map(|n| json!({"sample": n})).collect();
        let v = plain(json!(zones), json!([note("C4", 0.0, 1.0)]));
        let mut r = Registry::standard();
        r.read_samples(&d, &Patch::from_json(&v).unwrap().instrument)
            .unwrap();
        (v, r)
    };
    let (v, r) = ask(&["long.wav"]);
    assert!(refused(&v, &r).problem.contains("12000001 frames"));
    let (v, r) = ask(&["0.wav", "1.wav", "2.wav"]);
    let i = refused(&v, &r);
    assert!(
        i.path.contains("zones[2]") && i.problem.contains("over 256 MB"),
        "{i:?}"
    );
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn wrong_zones_are_refused_with_their_place() {
    let r = tones();
    let says = |zones: Value, path: &str| {
        let i = refused(&plain(zones, json!([note("C4", 0.0, 1.0)])), &r);
        assert_eq!(
            i.path,
            format!("instrument.voice_nodes[0].params.zones{path}"),
            "{i:?}"
        );
        i
    };
    let one = |field: &str, v: Value| {
        let mut z = json!({"sample": "1.wav"});
        z[field] = v;
        json!([{"sample": "2.wav"}, z])
    };
    says(json!([]), "");
    says(json!(vec![json!({"sample": "1.wav"}); 513]), "");
    says(json!([{}]), "[0].sample");
    says(one("root", json!("H4")), "[1].root");
    says(one("root", json!(60)), "[1].root");
    says(one("keys", json!(["D4", "C4"])), "[1].keys");
    says(one("velocity", json!([0.5, 0.5])), "[1].velocity");
    says(one("velocity", json!([0.5, 1.5])), "[1].velocity");
    says(one("tune_cents", json!(1201)), "[1].tune_cents");
    says(one("level_db", json!(25)), "[1].level_db");
    says(one("path", json!("x")), "[1].path");
    says(one("loop", json!({"start": 0, "end": 9601})), "[1].loop");
    says(one("loop", json!({"start": 5, "end": 5})), "[1].loop");
    says(
        one("loop", json!({"start": 100, "end": 9000, "crossfade": 101})),
        "[1].loop.crossfade",
    );
    says(
        one(
            "loop",
            json!({"start": 9000, "end": 9100, "crossfade": 101}),
        ),
        "[1].loop.crossfade",
    );
    let mut v = plain(json!([]), json!([note("C4", 0.0, 1.0)]));
    v["instrument"]["voice_nodes"][0]["params"] = json!({});
    assert!(refused(&v, &r).problem.contains("0 zones"));
}

#[test]
fn an_estimate_counts_a_recording_once_and_a_high_pitch() {
    let r = with(vec![("n.wav", RATE, vec![noise(1_000_000, 5); 2])]);
    let cost = |v: &Value| {
        let p = Patch::from_json(v).unwrap();
        let c = p.plan(&r).unwrap().cost(&bare()).unwrap();
        (c.memory_bytes as f64, c.estimated_seconds)
    };
    let zones = json!([{"sample": "n.wav"}, {"sample": "n.wav", "root": "C3"}]);
    let notes: Vec<Value> = (0..4).map(|k| note("C4", f64::from(k), 1.0)).collect();
    let empty = {
        let mut v = plain(zones.clone(), json!(notes));
        v["instrument"]["voice_nodes"][0] = json!({"id": "s", "type": "pluck"});
        cost(&v).0
    };
    let mut v = plain(zones, json!(notes));
    let (held, low) = cost(&v);
    assert!((held - empty - 8e6).abs() < 1e6, "{held} for {empty}");
    v["instrument"]["voice_nodes"][0]["params"]["tune_st"] = json!(36);
    // An eighth of the time, and wider by four.
    assert!(cost(&v).1 > 0.4 * low, "{} for {low}", cost(&v).1);
}

#[test]
fn an_audit_hears_it() {
    let reg = with(vec![("t.wav", RATE, vec![sine(261.625_565, RATE, 1.0)])]);
    let audit = |root: &str| {
        let zones = json!([{"sample": "t.wav", "root": root, "loop": {"start": 9600, "end": 45_600, "crossfade": 4800}}]);
        let notes = json!([
            note("C4", 0.0, 1.0),
            note("G4", 1.0, 1.0),
            note("E4", 2.0, 2.0)
        ]);
        let mut v = held(zones, notes);
        v["instrument"]["voice_nodes"][1]["params"]["release_ms"] = json!(200);
        v["instrument"]["voice_nodes"][2]["params"]["level_db"] = json!(-9);
        let p = Patch::from_json(&v).unwrap();
        autosynth::audit::audit(&p, &reg).unwrap()
    };
    let a = audit("C4");
    assert_eq!(a.pass, Some(true), "{a:?}");
    assert!(a.skipped.is_empty());
    let b = audit("C#4");
    assert_ne!(
        format!("{:?}", a.tuning),
        format!("{:?}", b.tuning),
        "{b:?}"
    );
}

/// The patch of the docs is right, and is what the text around it says.
#[test]
fn the_example_of_the_format_plays() {
    let text = autosynth::FORMAT;
    let from = text.find("## Samples").expect("the section");
    let text = &text[from..];
    let from = text.find("```json").unwrap() + 7;
    let v: Value =
        serde_json::from_str(&text[from..from + text[from..].find("```").unwrap()]).unwrap();
    let mut r = Registry::standard();
    let zones = v["instrument"]["voice_nodes"][0]["params"]["zones"]
        .as_array()
        .unwrap();
    for z in zones {
        let s = Sample::new(RATE, vec![noise(3 * RATE as usize, 4)]).unwrap();
        r.add_sample(z["sample"].as_str().unwrap(), s).unwrap();
    }
    let x = play(&v, &r);
    assert!(x.report.notices.is_empty(), "{:?}", x.report.notices);
    assert!(rms_db(&x.left) > -60.0);
}
