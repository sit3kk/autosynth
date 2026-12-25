//! Plays recordings across the keys.

use crate::registry::{Buf, Ends, Io, Module, ModuleDef, ParamDef, Placed, Reach, Scope, Signal};
use std::f64::consts::PI;
use std::sync::{Arc, OnceLock};

/// Zero crossings of the kernel on a side.
const HALF: usize = 24;
const TAPS: usize = 2 * HALF;
/// Steps of the tables between two frames.
const PHASES: usize = 512;
/// The kernel's window (Kaiser), for about 80 dB.
const BETA: f64 = 8.0;
/// Where the kernel stops growing: 6 octaves over the engine's rate.
const WIDEST: f64 = 64.0;
/// How long a start inside the sound takes to come in.
const IN_SECONDS: f64 = 0.001;
/// The fade before the end of a recording that is cut off.
const OUT_SECONDS: f64 = 0.002;
/// The fade of what a new note of the same voice replaces.
const OVER_SECONDS: f64 = 0.004;
/// The voice outlasts the recording by this, so that its last fade, 2 ms, and
/// the ring of the kernel are after it.
const TAIL_SECONDS: f64 = 0.003;
/// Above it a last frame would click: -60 dBFS.
const LOUD: f32 = 0.001;

struct Kernel {
    /// For each step between two frames, and one more, its weight on the
    /// `TAPS` frames around.
    rows: Vec<[f32; TAPS]>,
    /// One side of it, `PHASES` steps a zero crossing.
    side: Vec<f64>,
}

/// A windowed sinc that is 1 on a frame and 0 on the others, so what is read
/// at the recording's own rate is the recording.
fn kernel() -> &'static Kernel {
    static KERNEL: OnceLock<Kernel> = OnceLock::new();
    KERNEL.get_or_init(|| {
        let bessel = |x: f64| {
            let (mut sum, mut term, mut k) = (1.0, 1.0, 1.0);
            while term > 1e-14 * sum {
                term *= (x / (2.0 * k)).powi(2);
                sum += term;
                k += 1.0;
            }
            sum
        };
        let side: Vec<f64> = (0..=HALF * PHASES + 1)
            .map(|i| {
                let x = i as f64 / PHASES as f64;
                let r = 1.0 - (x / HALF as f64).powi(2);
                match i {
                    0 => 1.0,
                    _ if i % PHASES == 0 || r <= 0.0 => 0.0,
                    _ => (PI * x).sin() / (PI * x) * bessel(BETA * r.sqrt()) / bessel(BETA),
                }
            })
            .collect();
        let rows = (0..=PHASES)
            .map(|p| {
                let of = |k: usize| {
                    let at = k as i64 - (HALF as i64 - 1);
                    side[(at * PHASES as i64 - p as i64).unsigned_abs() as usize]
                };
                let sum: f64 = (0..TAPS).map(of).sum();
                std::array::from_fn(|k| (of(k) / sum) as f32)
            })
            .collect();
        Kernel { rows, side }
    })
}

/// Room to work in.
#[derive(Default)]
struct Room {
    /// Frames that are not heard as they are stored.
    frames: Vec<f32>,
    /// The weights of a kernel that is wider.
    weights: Vec<f32>,
}

/// A recording as it is being played.
struct Player {
    placed: Placed,
    level: f64,
    /// The frame it is at.
    at: f64,
    /// Whether it has been round the loop.
    round: bool,
    /// Samples since it started.
    age: f64,
    /// Whether it fades in, and out before its end.
    fades: (bool, bool),
    /// The samples left of its fade when another took its place.
    left: Option<f64>,
}

impl Player {
    fn new(placed: &Placed, start_s: f64) -> Self {
        let loud = |i: usize| {
            let mut c = placed.sample.channels().iter();
            c.any(|c| c[i].abs() > LOUD)
        };
        let at = start_s * f64::from(placed.sample.rate());
        Player {
            level: 10f64.powf(placed.zone.level_db / 20.0),
            at,
            round: false,
            age: 0.0,
            // Its own first frame is its attack, however loud.
            fades: (
                at > 0.0,
                placed.zone.looped.is_none() && loud(placed.sample.frames() - 1),
            ),
            left: None,
            placed: placed.clone(),
        }
    }

    /// A frame as it is heard: the loop unrolled, silence outside.
    fn frame(&self, c: &[f32], mut i: i64) -> f32 {
        let mut mix = 0.0;
        let mut long = 0;
        if let Some(l) = self.placed.zone.looped {
            let (start, end) = (i64::from(l.start), i64::from(l.end));
            long = end - start;
            if i >= end || (self.round && i < start) {
                i = start + (i - start).rem_euclid(long);
            }
            let fade = i64::from(l.crossfade);
            if i >= end - fade {
                mix = (i - end + fade) as f32 / fade as f32;
            }
        }
        let read = |i: i64| usize::try_from(i).map_or(0.0, |i| c.get(i).copied().unwrap_or(0.0));
        if mix > 0.0 {
            read(i) * (1.0 - mix) + read(i - long) * mix
        } else {
            read(i)
        }
    }

    /// Whether the frames from `lo` up to `hi` are heard as they are stored.
    fn straight(&self, lo: i64, hi: i64) -> bool {
        let looped = self.placed.zone.looped.is_none_or(|l| {
            hi <= i64::from(l.end - l.crossfade) && (!self.round || lo >= i64::from(l.start))
        });
        looped && lo >= 0 && hi <= self.placed.sample.frames() as i64
    }

    /// The sound where it is, going `step` frames a sample.
    fn read(&self, step: f64, room: &mut Room) -> [f64; 2] {
        let k = kernel();
        let base = self.at.floor();
        let part = self.at - base;
        let base = base as i64;
        let channels = self.placed.sample.channels();
        let mut out = [0.0; 2];
        if step <= 1.0 {
            let lo = base - (HALF as i64 - 1);
            let hi = lo + TAPS as i64;
            let p = part * PHASES as f64;
            let row = p as usize;
            let t = (p - row as f64) as f32;
            let (a, b) = (&k.rows[row], &k.rows[row + 1]);
            let weights: [f32; TAPS] = std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t);
            let straight = self.straight(lo, hi);
            for (o, c) in out.iter_mut().zip(channels) {
                *o = if straight {
                    dot(&weights, &c[lo as usize..hi as usize])
                } else {
                    room.frames.clear();
                    room.frames.extend((lo..hi).map(|i| self.frame(c, i)));
                    dot(&weights, &room.frames)
                };
            }
        } else {
            // Wider, so that it lets through what the engine's rate holds.
            let wide = step.min(WIDEST);
            let reach = HALF as f64 * wide;
            let lo = (self.at - reach).ceil() as i64;
            let hi = (self.at + reach).floor() as i64 + 1;
            let per = PHASES as f64 / wide;
            room.weights.clear();
            room.weights.extend((lo..hi).map(|i| {
                let p = ((i - base) as f64 - part).abs() * per;
                let at = p as usize;
                let t = p - at as f64;
                let (a, b) = (k.side[at], k.side[at + 1]);
                ((a + (b - a) * t) / wide) as f32
            }));
            let straight = self.straight(lo, hi);
            for (o, c) in out.iter_mut().zip(channels) {
                *o = if straight {
                    dot(&room.weights, &c[lo as usize..hi as usize])
                } else {
                    room.frames.clear();
                    room.frames.extend((lo..hi).map(|i| self.frame(c, i)));
                    dot(&room.weights, &room.frames)
                };
            }
        }
        if channels.len() == 1 {
            out[1] = out[0];
        }
        out
    }

    /// One sample, and on by `step`; `None` when it is over.
    fn next(&mut self, step: f64, rate: f64, room: &mut Room) -> Option<[f64; 2]> {
        let end = self.placed.sample.frames() as f64;
        let mut gain = self.level;
        match self.placed.zone.looped {
            Some(l) => {
                let (start, end) = (f64::from(l.start), f64::from(l.end));
                // Only when the widest kernel reaches no frame before the loop.
                if self.at >= end && (self.round || self.at - HALF as f64 * WIDEST >= start) {
                    self.at = start + (self.at - start) % (end - start);
                    self.round = true;
                }
            }
            None if self.fades.1 => {
                let left = (end - self.at) / step;
                if left <= 0.0 {
                    return None;
                }
                gain *= (left / (OUT_SECONDS * rate)).min(1.0);
            }
            None if self.at >= end + HALF as f64 * step.max(1.0) => return None,
            None => {}
        }
        if self.fades.0 && self.age < IN_SECONDS * rate {
            gain *= 0.5 - 0.5 * (PI * self.age / (IN_SECONDS * rate)).cos();
        }
        if let Some(left) = &mut self.left {
            if *left <= 0.0 {
                return None;
            }
            gain *= *left / (OVER_SECONDS * rate);
            *left -= 1.0;
        }
        let x = self.read(step, room);
        self.at += step;
        self.age += 1.0;
        Some(x.map(|x| x * gain))
    }
}

/// The sum of the products, in eight lanes.
#[inline]
fn dot(w: &[f32], x: &[f32]) -> f64 {
    let mut lanes = [0.0f32; 8];
    let (w, x) = (w.chunks_exact(8), x.chunks_exact(8));
    let mut sum = 0.0;
    for (w, x) in w.remainder().iter().zip(x.remainder()) {
        sum += f64::from(w * x);
    }
    for (w, x) in w.zip(x) {
        for k in 0..8 {
            lanes[k] += w[k] * x[k];
        }
    }
    sum + lanes.iter().map(|x| f64::from(*x)).sum::<f64>()
}

struct Sampler {
    zones: Arc<[Placed]>,
    /// Whether the note's random number chooses, not its count.
    random: bool,
    tune: usize,
    start: usize,
    rate: f64,
    now: Option<Player>,
    /// Those that a later note of the voice replaced.
    before: Vec<Player>,
    room: Room,
}

impl Sampler {
    fn strike(&mut self, io: &Io) {
        if let Some(mut p) = self.now.take() {
            p.left = Some(OVER_SECONDS * self.rate);
            self.before.push(p);
        }
        let n = io.note;
        let takes = |z: &&Placed| z.zone.takes(n.midi, n.velocity);
        let count = self.zones.iter().filter(takes).count();
        if count == 0 {
            return;
        }
        let k = if self.random {
            ((n.random * count as f64) as usize).min(count - 1)
        } else {
            n.nth as usize % count
        };
        let start = io.params[self.start].at(0) * 0.001;
        let placed = self.zones.iter().filter(takes).nth(k);
        self.now = placed.map(|z| Player::new(z, start));
    }
}

impl Module for Sampler {
    fn run(&mut self, io: &mut Io) {
        if io.note.on.is_some() {
            self.strike(io);
        }
        io.out.l[..io.n].fill(0.0);
        io.out.r[..io.n].fill(0.0);
        let mut run = |p: &mut Player, out: &mut Buf| {
            let mut last = (0.0, 0.0, 0.0);
            for i in 0..io.n {
                let (hz, tune) = (io.note.hz[i], io.params[self.tune].at(i));
                if (hz, tune) != (last.0, last.1) {
                    let rate = f64::from(p.placed.sample.rate());
                    last = (hz, tune, p.placed.zone.speed(rate, hz, tune) / self.rate);
                }
                let Some([l, r]) = p.next(last.2, self.rate, &mut self.room) else {
                    return false;
                };
                out.l[i] += l;
                out.r[i] += r;
            }
            true
        };
        if self.now.as_mut().is_some_and(|p| !run(p, io.out)) {
            self.now = None;
        }
        self.before.retain_mut(|p| run(p, io.out));
    }
}

/// The highest step of a zone, in frames a sample.
fn fastest(r: &Reach, z: &Placed) -> f64 {
    let mut hz = r.hz.1;
    if !r.wanders {
        // Its own keys, as far as the bends take them.
        if let Some([_, top]) = z.zone.keys {
            hz = hz.min(crate::patch::midi_hz(f64::from(top.0)) * r.bent.1);
        }
    }
    let rate = f64::from(z.sample.rate());
    z.zone.speed(rate, hz, r.bounds("tune_st").1) / r.rate
}

pub(crate) fn sampler() -> ModuleDef {
    ModuleDef {
        id: "sampler",
        group: "source",
        scope: Scope::Voice,
        output: Signal::Audio,
        summary: "plays recordings (WAV files the renderer is given with --samples DIR) across the keys; one zone a note",
        params: vec![
            ParamDef::zones("zones", "each a recording and the keys and velocities that play it; when several take a note, `repeat` chooses. Without a loop it plays to its end however short the note is, unless an amp with an adsr ends it. The velocity only chooses: put it on an amp for loudness"),
            ParamDef::choice("repeat", &["round", "random"], "round", "which of several zones a note plays: each in turn, counted for each key; or by note.random"),
            ParamDef::linear("tune_st", (-60.0, 60.0), 0.0, "semitones", "pitch against the note; modulate it for vibrato or a pitch envelope"),
            ParamDef::linear("start_ms", (0.0, 60000.0), 0.0, "ms", "where in the recording a note starts, in the recording's own time").per_note(),
        ],
        channels: |r| {
            let all = r.zones("zones").iter();
            all.map(|z| z.sample.channels().len()).max().unwrap_or(1)
        },
        ends: Ends::At(|r, _| {
            let of = |z: &Placed| {
                if z.zone.looped.is_some() {
                    return f64::INFINITY;
                }
                let rate = f64::from(z.sample.rate());
                let skipped = r.bounds("start_ms").0 * 0.001 * rate;
                let frames = (z.sample.frames() as f64 - skipped).max(0.0) + HALF as f64;
                frames / z.zone.speed(rate, r.hz.0, r.bounds("tune_st").0) + TAIL_SECONDS
            };
            let zones = r.zones("zones").iter();
            let mine = zones.filter(|z| r.key.is_none_or(|k| z.zone.on(k)));
            mine.map(of).fold(0.0, f64::max)
        }),
        cost: |r| {
            let of = |z: &Placed| {
                let channels = z.sample.channels().len() as f64;
                let step = fastest(r, z).min(WIDEST);
                // The part of the time it reads frames one by one.
                let slow = z.zone.looped.map_or(0.0, |l| {
                    let near = f64::from(l.crossfade) + 2.0 * TAPS as f64 * step.max(1.0);
                    (near / f64::from(l.end - l.start)).min(1.0)
                });
                let taps = TAPS as f64 * step.max(1.0);
                let one_by_one = 7.0 * slow * channels * taps;
                if step <= 1.0 {
                    25.0 + 8.0 * channels + one_by_one
                } else {
                    20.0 + taps * (6.0 + 0.7 * channels) + one_by_one
                }
            };
            r.zones("zones").iter().map(of).fold(0.0, f64::max)
        },
        make: |s| {
            Box::new(Sampler {
                zones: s.zones("zones"),
                random: s.choice("repeat") == 1,
                tune: s.param("tune_st"),
                start: s.param("start_ms"),
                rate: s.rate,
                now: None,
                before: Vec::new(),
                room: Room::default(),
            })
        },
        ..ModuleDef::blank()
    }
}
