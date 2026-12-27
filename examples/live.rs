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

fn time(p: &Patch, voices: usize, runs: usize) -> String {
    let mut p = p.clone();
    p.instrument.voice.mode = VoiceMode::Poly;
    p.instrument.voice.polyphony = voices as u32;
    p.instrument.voice.legato = false;
    p.instrument.voice.glide_ms = 0.0;
    p.instrument.voice.glide = autosynth::patch::Glide::Overlap;
    let (mut l, mut r) = ([0.0; BLOCK], [0.0; BLOCK]);
    let (mut total, mut worst, mut late) = (Duration::ZERO, Duration::ZERO, 0);
    let (mut work, mut high) = (Duration::ZERO, Duration::ZERO);
    let (mut cpu_late, mut at_worst) = (0, Duration::ZERO);
    let blocks = 3 * RATE as usize / BLOCK;
    let mut samples = vec![vec![Duration::ZERO; runs]; blocks];
    let over = |d: Duration| d.as_secs_f64() * f64::from(RATE) > BLOCK as f64;
    for run in 0..runs {
        let mut live = Live::prepare(&Registry::standard(), &p, RATE).unwrap();
        for (i, times) in samples.iter_mut().enumerate() {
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
            times[run] = used;
            work += used;
            high = high.max(used);
            total += elapsed;
            if elapsed > worst {
                worst = elapsed;
                at_worst = used;
            }
            if over(elapsed) {
                late += 1;
                cpu_late += usize::from(over(used));
            }
            assert!(l.iter().chain(&r).all(|x| x.is_finite()));
        }
    }
    // A repeatable spike stays at the same point in the sound.
    let (index, median) = samples
        .iter_mut()
        .enumerate()
        .map(|(i, times)| {
            times.sort_unstable();
            (i, times[runs / 2])
        })
        .max_by_key(|&(_, t)| t)
        .unwrap();
    let always = samples.iter().filter(|t| over(t[0])).count();
    let count = (blocks * runs) as f64;
    let us = |d: Duration| d.as_secs_f64() * 1e6;
    let wall = format!("{:.2},{:.2},{late}", us(total) / count, us(worst));
    if work.is_zero() {
        return format!("NA,NA,{wall},NA,NA,NA,NA,NA");
    }
    format!(
        "{:.2},{:.2},{wall},{cpu_late},{:.2},{:.2},{index},{always}",
        us(work) / count,
        us(high),
        us(at_worst),
        us(median)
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
    let mut live = Live::prepare(&Registry::standard(), &p, RATE).unwrap();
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

// Sample the callbacks where a 16384-sample room partition would finish.
fn room(p: &Patch) {
    let stride = 16384 / (BLOCK * p.instrument.oversample as usize);
    let mut live = Live::prepare(&Registry::standard(), p, RATE).unwrap();
    let (mut l, mut r) = ([0.; BLOCK], [0.; BLOCK]);
    let mut times = Vec::with_capacity(stride * 24);
    for i in 0..stride * 24 {
        if i % stride == 0 {
            live.note_off(48);
            live.note_on(48, 0.8);
        }
        let start = Instant::now();
        let before = cpu();
        live.process(&mut l, &mut r);
        times.push((cpu() - before, start.elapsed()));
    }
    println!("block,boundary,cpu_us,wall_us");
    for (i, (work, wall)) in times.into_iter().enumerate() {
        let us = |d: Duration| d.as_secs_f64() * 1e6;
        println!(
            "{i},{},{:.2},{:.2}",
            (i + 1) % stride == 0,
            us(work),
            us(wall)
        );
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let id = args
        .next()
        .expect("give a preset and a WAV path, or --measure");
    if id == "--room" {
        let preset = args.next().ok_or("give a preset with a room")?;
        room(&get(&preset).ok_or("unknown preset")?.patch()?);
        return Ok(());
    }
    if id == "--measure" {
        let runs = args.next().map(|s| s.parse()).transpose()?.unwrap_or(1);
        if !(1..=99).contains(&runs) || runs % 2 == 0 {
            return Err("give an odd number of runs from 1 to 99".into());
        }
        let header = |n| {
            format!("cpu_{n}_us,cpu_max_{n}_us,wall_{n}_us,wall_max_{n}_us,late_{n},cpu_late_{n},cpu_at_wall_max_{n}_us,median_max_{n}_us,median_block_{n},always_{n}")
        };
        println!("preset,{},{},latency,rms,peak", header(1), header(8));
        for preset in PRESETS {
            let p = preset.patch().unwrap();
            let one = time(&p, 1, runs);
            let eight = time(&p, 8, runs);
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
    let mut live = Live::prepare(&Registry::standard(), &p, RATE)?;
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
