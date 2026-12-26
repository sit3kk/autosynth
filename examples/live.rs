//! Render from events, or measure every instrument on one thread.
use autosynth::patch::{Note, VoiceMode};
use autosynth::presets::{get, PRESETS};
use autosynth::variant::Patch;
use autosynth::{wav, Live, Options, Registry};
use std::time::{Duration, Instant};

const RATE: u32 = 48000;
const BLOCK: usize = 128;

// Include CPU time where the thread clock and timespec layout are known.
#[cfg(all(
    target_os = "linux",
    target_arch = "x86_64",
    target_pointer_width = "64"
))]
fn cpu() -> Duration {
    #[repr(C)]
    struct Timespec {
        sec: i64,
        nsec: i64,
    }
    extern "C" {
        fn clock_gettime(clock: i32, out: *mut Timespec) -> i32;
    }
    const CLOCK_THREAD_CPUTIME_ID: i32 = 3;
    let mut t = Timespec { sec: 0, nsec: 0 };
    // SAFETY: t is writable and has the Linux x86-64 timespec layout.
    assert_eq!(unsafe { clock_gettime(CLOCK_THREAD_CPUTIME_ID, &mut t) }, 0);
    Duration::new(t.sec as u64, t.nsec as u32)
}

#[cfg(not(all(
    target_os = "linux",
    target_arch = "x86_64",
    target_pointer_width = "64"
)))]
fn cpu() -> Duration {
    Duration::ZERO
}

fn time(p: &Patch, voices: usize) -> String {
    let mut p = p.clone();
    p.instrument.voice.mode = VoiceMode::Poly;
    p.instrument.voice.polyphony = voices as u32;
    p.instrument.voice.legato = false;
    p.instrument.voice.glide_ms = 0.0;
    p.instrument.voice.glide = autosynth::patch::Glide::Overlap;
    let mut live = Live::prepare(&p, RATE, BLOCK).unwrap();
    let (mut l, mut r) = ([0.0; BLOCK], [0.0; BLOCK]);
    let (mut total, mut worst, mut late) = (Duration::ZERO, Duration::ZERO, 0);
    let (mut work, mut high) = (Duration::ZERO, Duration::ZERO);
    let blocks = 3 * RATE as usize / BLOCK;
    for i in 0..blocks {
        let start = Instant::now();
        let before = cpu();
        if i == 0 {
            for &key in &[48, 52, 55, 59, 62, 65, 69, 72][..voices] {
                assert!(live.note_on(key, 0.8));
            }
        }
        live.process(&mut l, &mut r);
        let used = cpu() - before;
        let elapsed = start.elapsed();
        work += used;
        high = high.max(used);
        total += elapsed;
        worst = worst.max(elapsed);
        late += usize::from(elapsed.as_secs_f64() * f64::from(RATE) > BLOCK as f64);
        assert!(l.iter().chain(&r).all(|x| x.is_finite()));
    }
    let us = |d: Duration| d.as_secs_f64() * 1e6;
    let thread = if work.is_zero() {
        String::from("NA,NA")
    } else {
        format!("{:.2},{:.2}", us(work) / blocks as f64, us(high))
    };
    format!(
        "{thread},{:.2},{:.2},{late}",
        us(total) / blocks as f64,
        us(worst)
    )
}

fn difference(p: &Patch) -> (usize, f64, f64) {
    let mut p = p.clone();
    let perf = &mut p.performance;
    perf.bpm = 120.0;
    perf.bars = None;
    perf.beats = Some(2);
    perf.looped = Some(false);
    perf.automation.clear();
    perf.notes = vec![Note {
        bar: 0,
        beat: 0.0,
        length_beats: 0.5,
        note: Some("C3".into()),
        velocity: 0.8,
        accent: 0.0,
        slide: false,
        string: None,
        degree: None,
        octave: None,
        bend: vec![],
    }];
    let offline = p
        .plan(&Registry::standard())
        .unwrap()
        .render(&Options::default())
        .unwrap();
    let mut live = Live::prepare(&p, RATE, BLOCK).unwrap();
    let delay = live.latency();
    let frames = RATE as usize + delay;
    let (mut l, mut r) = (vec![0.0; frames], vec![0.0; frames]);
    live.note_on(48, 0.8);
    for (i, (l, r)) in l.chunks_mut(BLOCK).zip(r.chunks_mut(BLOCK)).enumerate() {
        if i * BLOCK <= 12000 && (i + 1) * BLOCK > 12000 {
            let n = 12000 - i * BLOCK;
            live.process(&mut l[..n], &mut r[..n]);
            live.note_off(48);
            live.process(&mut l[n..], &mut r[n..]);
        } else {
            live.process(l, r);
        }
    }
    let n = RATE as usize - 240;
    let (mut sum, mut peak) = (0.0, 0.0f64);
    for (x, y) in [(&offline.left, l), (&offline.right, r)] {
        for (a, b) in x.iter().zip(&y[delay..]).take(n) {
            let d = f64::from(*a) - f64::from(*b);
            sum += d * d;
            peak = peak.max(d.abs());
        }
    }
    (delay, (sum / (2 * n) as f64).sqrt(), peak)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let id = args
        .next()
        .expect("give a preset and a WAV path, or --measure");
    if id == "--measure" {
        println!("preset,cpu_1_us,cpu_max_1_us,wall_1_us,wall_max_1_us,late_1,cpu_8_us,cpu_max_8_us,wall_8_us,wall_max_8_us,late_8,latency,rms,peak");
        for preset in PRESETS {
            let p = preset.patch().unwrap();
            let one = time(&p, 1);
            let eight = time(&p, 8);
            let (delay, rms, peak) = difference(&p);
            println!("{},{one},{eight},{delay},{rms:.6e},{peak:.6e}", preset.id);
        }
        return Ok(());
    }
    let p = if let Some(preset) = get(&id) {
        preset.patch()?
    } else {
        let v: serde_json::Value = serde_json::from_slice(&std::fs::read(&id)?)?;
        if v.get("performance").is_none() && v.get("example").is_some() {
            Patch::from_json(
                &serde_json::json!({"instrument":v["instrument"],"performance":v["example"]}),
            )?
        } else {
            Patch::from_json(&v)?
        }
    };
    let mut live = Live::prepare(&p, RATE, BLOCK)?;
    let (mut l, mut r) = (vec![0.0; 144000], vec![0.0; 144000]);
    live.note_on(48, 0.8);
    for (i, (l, r)) in l.chunks_mut(BLOCK).zip(r.chunks_mut(BLOCK)).enumerate() {
        match i {
            160 => {
                if let Some(m) = p.instrument.macros.first() {
                    live.set_macro(&m.name, 0.95);
                }
            }
            300 => {
                live.note_on(55, 0.8);
            }
            520 => live.all_notes_off(),
            _ => {}
        }
        live.process(l, r);
    }
    std::fs::write(
        args.next().expect("give a WAV path"),
        wav::to_bytes(RATE, &l, &r),
    )?;
    Ok(())
}
