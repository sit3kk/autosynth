use super::blend;
use crate::dsp::{prewarp, random_at, Delay, OnePole};
use crate::registry::*;
use std::f64::consts::{FRAC_1_SQRT_2, FRAC_PI_2, PI, SQRT_2, TAU};
use std::sync::OnceLock;

const HALF_ROOT_3: f64 = 0.866_025_403_784_438_6;
const FRAC_1_SQRT_3: f64 = 0.577_350_269_189_625_8;

struct Chorus {
    lines: [Delay; 2],
    p: [usize; 4],
    step: Option<f64>,
    turns: Option<Turns>,
    phase: f64,
    /// Cycles a sample of the fast movement; an ensemble has one.
    fast: Option<f64>,
    rate: f64,
    stereo_in: bool,
}

/// The fast movement of an ensemble in Hz, and its part of the depth. The
/// Roland RS-202 runs 0.66 and 6.25 Hz over three lines a third of a cycle
/// apart (F. Anwander, "Roland String Choruses"). The part is chosen: at a
/// `rate_hz` of 0.67 both movements bend the pitch alike.
const FAST: (f64, f64) = (6.0, 0.1);

impl Chorus {
    /// Three readings a side, a third of a cycle apart in both movements; the
    /// right side stands half a step between those of the left.
    #[inline]
    fn ensemble(&self, fast: f64, base: f64, depth: f64) -> [f64; 2] {
        // No reading catches up with the input.
        let base = base.max(depth + 3.0);
        let (s, c) = (TAU * self.phase).sin_cos();
        let (fs, fc) = (TAU * fast).sin_cos();
        let (s, c) = (
            depth * (s + (fs - s) * FAST.1),
            depth * (c + (fc - c) * FAST.1),
        );
        // The sine and cosine of 0, 1/3 and 2/3 of a cycle, less 1/2 on the right.
        const THIRDS: [(f64, f64); 3] = [(0.0, 1.0), (HALF_ROOT_3, -0.5), (-HALF_ROOT_3, -0.5)];
        [1.0, -1.0].map(|side| {
            let line = &self.lines[usize::from(side < 0.0)];
            let tap = |(a, b): (f64, f64)| line.read_fine(base + side * (s * b + c * a));
            THIRDS.map(tap).iter().sum()
        })
    }
}

impl Module for Chorus {
    fn restart(&mut self, _: u64, _: f64) -> bool {
        self.lines.iter_mut().for_each(Delay::clear);
        self.phase = 0.0;
        true
    }

    fn run(&mut self, io: &mut Io) {
        let [hz, depth, delay, mix] = self.p;
        if let Some(s) = self.step {
            self.phase = (io.frame as f64 * s).rem_euclid(1.0);
        }
        for i in 0..io.n {
            if let Some(phase) = self.turns.as_ref().and_then(|t| t.phase(io, i)) {
                self.phase = phase;
            }
            let l = io.ports[0].l[i];
            let r = if self.stereo_in { io.ports[0].r[i] } else { l };
            self.lines[0].push(l);
            self.lines[1].push(r);
            let ms = self.rate * 0.001;
            let (base, dep) = (io.params[delay].at(i) * ms, io.params[depth].at(i) * ms);
            let tap = |line: &Delay, p: f64| {
                line.read((base + dep * (TAU * (self.phase + p)).sin()).max(1.0))
            };
            // A pair has two readings a side, a quarter of a cycle between
            // the sides. They add up in step at depth 0 and like noise when far apart; the
            // curve between holds pink noise at its level.
            let far = io.params[depth].at(i);
            let far = |half: f64| (far / (far + half)).sqrt();
            let [wl, wr] = if let Some(step) = self.fast {
                let fast = ((io.frame + i as i64) as f64 * step).rem_euclid(1.0);
                let gain = 1.0 / 3.0 + (FRAC_1_SQRT_3 - 1.0 / 3.0) * far(4.0);
                self.ensemble(fast, base, dep).map(|w| gain * w)
            } else {
                let gain = 0.5 + (FRAC_1_SQRT_2 - 0.5) * far(1.0);
                [
                    gain * (tap(&self.lines[0], 0.0) + tap(&self.lines[0], 0.5)),
                    gain * (tap(&self.lines[1], 0.25) + tap(&self.lines[1], 0.75)),
                ]
            };
            let m = io.params[mix].at(i);
            io.out.l[i] = blend(l, wl, m);
            io.out.r[i] = blend(r, wr, m);
            self.phase += self.step.unwrap_or(io.params[hz].at(i) / self.rate);
        }
    }
}

pub(super) fn chorus() -> ModuleDef {
    ModuleDef {
        id: "chorus",
        group: "space",
        scope: Scope::Shared,
        summary: "wavering copies: width and shimmer; stereo out",
        inputs: vec![PortDef::audio("in", "what is doubled")],
        params: vec![
            ParamDef::log(
                "rate_hz",
                (0.02, 10.0),
                0.4,
                "Hz",
                "speed; in a loop, the nearest that fits it",
            ),
            ParamDef::linear(
                "depth_ms",
                (0.0, 15.0),
                3.0,
                "ms",
                "how far the copies waver",
            ),
            ParamDef::linear(
                "delay_ms",
                (1.0, 40.0),
                12.0,
                "ms",
                "how late the copies are; an ensemble holds it at `depth_ms` or more",
            ),
            ParamDef::linear("mix", (0.0, 1.0), 0.4, "", "dry to wet"),
            ParamDef::choice(
                "character",
                &["pair", "ensemble"],
                "pair",
                "`pair`: two copies a side; `ensemble`: a string machine, three a side that also tremble at 6 Hz by a tenth of the depth",
            ),
        ],
        channels: |_| 2,
        ends: Ends::After(|_| 0.05),
        settles: |_| 0.06,
        turns: |_| Some("rate_hz"),
        cost: |r| [75.0, 120.0][r.choice("character")],
        make: |s| {
            let line = || Delay::new((0.06 * s.rate) as usize);
            let hz = s.number("rate_hz");
            // A whole number of cycles in a loop.
            let step = |hz: f64| match s.loop_frames {
                Some(l) => (hz * l / s.rate).round().max(1.0) / l,
                None => hz / s.rate,
            };
            Box::new(Chorus {
                lines: [line(), line()],
                p: ["rate_hz", "depth_ms", "delay_ms", "mix"].map(|p| s.param(p)),
                step: (!s.moves("rate_hz")).then(|| step(hz)),
                fast: (s.choice("character") == 1).then(|| step(FAST.0)),
                turns: s.turns.cloned(),
                phase: 0.0,
                rate: s.rate,
                stereo_in: s.inputs[0] == 2,
            })
        },
        ..ModuleDef::blank()
    }
}

/// The longest delay in seconds.
const LONGEST: f64 = 4.0;

fn delay_seconds(beats: f64, ms: f64, beat: f64) -> f64 {
    if beats > 0.0 {
        beats * beat
    } else {
        ms * 0.001
    }
    .clamp(0.001, LONGEST)
}

/// The time of the right: as the left where neither setting is above 0.
fn right_seconds(beats: f64, ms: f64, beat: f64, left: f64) -> f64 {
    if beats > 0.0 || ms > 0.0 {
        delay_seconds(beats, ms, beat)
    } else {
        left
    }
}

struct Echo {
    beats: [f64; 2],
    target: [f64; 2],
    remaining: usize,
    started: bool,
    lines: [Delay; 2],
    filters: [[OnePole; 2]; 2],
    p: [usize; 5],
    late: [f64; 2],
    rate: f64,
    ping_pong: bool,
    stereo_in: bool,
}

impl Module for Echo {
    fn tempo(&mut self, beat: f64, _: f64) {
        for (c, beats) in self.beats.iter().enumerate() {
            if *beats > 0.0 {
                self.target[c] = delay_seconds(*beats, 0.0, beat / self.rate) * self.rate;
            }
        }
        if self.started {
            self.remaining = (self.rate * 0.01).ceil() as usize;
        } else {
            self.late = self.target;
        }
    }

    fn restart(&mut self, _: u64, _: f64) -> bool {
        self.lines.iter_mut().for_each(Delay::clear);
        self.filters = Default::default();
        self.late = self.target;
        self.remaining = 0;
        self.started = false;
        true
    }

    fn run(&mut self, io: &mut Io) {
        self.started = true;
        let [feedback, low, high, mix, cross] = self.p;
        let lo = OnePole::coef(io.params[low].at(0), self.rate);
        let hi = OnePole::coef(io.params[high].at(0), self.rate);
        for i in 0..io.n {
            let l = io.ports[0].l[i];
            let r = if self.stereo_in { io.ports[0].r[i] } else { l };
            let fb = io.params[feedback].at(i);
            if self.remaining > 0 {
                for (late, target) in self.late.iter_mut().zip(self.target) {
                    *late += (target - *late) / self.remaining as f64;
                }
                self.remaining -= 1;
            }
            // Read one sample early: this sample is written after.
            let mut w = [0.0; 2];
            for (c, w) in w.iter_mut().enumerate() {
                let x = self.lines[c].read(self.late[c] - 1.0);
                let x = x - self.filters[c][0].lp(x, lo);
                *w = self.filters[c][1].lp(x, hi);
            }
            if self.ping_pong {
                self.lines[0].push(0.5 * (l + r) + fb * w[1]);
                self.lines[1].push(w[0]);
            } else {
                let c = io.params[cross].at(i);
                self.lines[0].push(l + fb * ((1.0 - c) * w[0] + c * w[1]));
                self.lines[1].push(r + fb * ((1.0 - c) * w[1] + c * w[0]));
            }
            let m = io.params[mix].at(i);
            io.out.l[i] = blend(l, w[0], m);
            io.out.r[i] = blend(r, w[1], m);
        }
    }
}

/// The times of both sides, from the settings.
fn echo_seconds(p: impl Fn(&str) -> f64, beat: f64) -> [f64; 2] {
    let left = delay_seconds(p("time_beats"), p("time_ms"), beat);
    [
        left,
        right_seconds(p("right_beats"), p("right_ms"), beat, left),
    ]
}

/// How far back the line of a side is read.
fn echo_samples(late: f64) -> usize {
    late as usize + 4
}

pub(super) fn delay() -> ModuleDef {
    ModuleDef {
        id: "delay",
        group: "space",
        scope: Scope::Shared,
        summary: "echoes in beats or milliseconds, darker each time, with a time for each side, straight or from side to side; stereo out",
        inputs: vec![PortDef::audio("in", "what is echoed")],
        params: vec![
            ParamDef::linear("time_beats", (0.0, 8.0), 0.75, "beats", "the time between echoes; 0 uses time_ms; at most 4 s").fixed(),
            ParamDef::linear("time_ms", (1.0, 4000.0), 250.0, "ms", "the same without the tempo").fixed(),
            ParamDef::linear("right_beats", (0.0, 8.0), 0.0, "beats", "the time of the right; 0 uses right_ms; at most 4 s").fixed(),
            ParamDef::linear("right_ms", (0.0, 4000.0), 0.0, "ms", "the same without the tempo; 0 is as the left").fixed(),
            ParamDef::linear("feedback", (0.0, 0.95), 0.4, "", "how much of an echo comes back"),
            ParamDef::log("lowcut_hz", (10.0, 4000.0), 150.0, "Hz", "each echo loses what is below"),
            ParamDef::log("highcut_hz", (200.0, 20000.0), 5000.0, "Hz", "each echo loses what is above"),
            ParamDef::linear("mix", (0.0, 1.0), 0.3, "", "dry to wet"),
            ParamDef::switch("ping_pong", false, "echoes go from left to right and back"),
            ParamDef::linear("cross", (0.0, 1.0), 0.0, "", "how much of what comes back changes sides; not with ping_pong"),
        ],
        channels: |_| 2,
        ends: Ends::After(|_| LONGEST),
        settles: |r| {
            let [left, right] = echo_seconds(|p| r.bounds(p).1, r.beat);
            let fb = r.bounds("feedback").1;
            let lap = if r.switch("ping_pong") { left + right } else { left.max(right) };
            // Until the echoes are 70 dB down.
            let n = if fb > 0.0 { (3.2e-4f64).ln() / fb.ln() } else { 0.0 };
            lap * (n + 1.0)
        },
        cost: |_| 30.0,
        memory: |r| {
            let late = echo_seconds(|p| r.bounds(p).1, r.beat);
            late.map(|t| Delay::memory(echo_samples(t * r.rate))).iter().sum()
        },
        make: |s| {
            let late = echo_seconds(|p| s.number(p), s.beat).map(|t| t * s.rate);
            let longest = if s.live {
                echo_seconds(|p| s.number(p), 60.0 / crate::patch::limits::BPM.0).map(|t| t * s.rate)
            } else {
                late
            };
            let left = s.number("time_beats");
            let right = if s.number("right_beats") == 0.0 && s.number("right_ms") == 0.0 {
                left
            } else {
                s.number("right_beats")
            };
            Box::new(Echo {
                beats: [left, right],
                target: late,
                remaining: 0,
                started: false,
                lines: longest.map(|t| Delay::new(echo_samples(t))),
                filters: Default::default(),
                p: ["feedback", "lowcut_hz", "highcut_hz", "mix", "cross"].map(|p| s.param(p)),
                late,
                rate: s.rate,
                ping_pong: s.switch("ping_pong"),
                stereo_in: s.inputs[0] == 2,
            })
        },
        ..ModuleDef::blank()
    }
}

/// Lines of the reverb.
const N: usize = 16;
type Lanes = [f64; N];
/// The same in single precision, in which everything from the diffusers to the
/// shelves runs: twice as many at once, and the error is 140 dB down.
type Fast = [f32; N];

fn fast(x: Lanes) -> Fast {
    x.map(|x| x as f32)
}

/// Sign patterns that the matrix of [`mix_all`] spreads evenly (bent
/// functions). The two sides hear every line alike and share nothing; either
/// meets the way in as a random pattern would, so that lows, which no short
/// delay takes apart, come out as loud as the rest.
const ENTRY: Lanes = signs(&[(0, 1), (2, 3)], 0);
const LEFT: Lanes = signs(&[(0, 2), (1, 3), (2, 3)], 0);
const RIGHT: Lanes = signs(&[(0, 2), (1, 3), (2, 3)], 0b0101);

/// The sign of a sum of products of the index's bits, and of the bits in `row`.
const fn signs(pairs: &[(usize, usize)], row: usize) -> Lanes {
    let mut s = [1.0; N];
    let mut k = 0;
    while k < N {
        let mut odd = (k & row).count_ones() as usize;
        let mut p = 0;
        while p < pairs.len() {
            odd += (k >> pairs[p].0) & (k >> pairs[p].1) & 1;
            p += 1;
        }
        if odd % 2 == 1 {
            s[k] = -1.0;
        }
        k += 1;
    }
    s
}

/// Of the shuffles 0 to 99 one of the most even between the sides, in four
/// bands of nine rooms, whose short decays are true in the lows too.
const SHUFFLE: u64 = 56;

/// Nothing in place of what is too small to hear and slow to work with.
#[inline]
fn calm(x: f32) -> f32 {
    if x.abs() < 1e-15 {
        0.0
    } else {
        x
    }
}

/// A block of every line.
type Block = [[f32; BLOCK]; N];

/// The Hadamard matrix: orthogonal, times 4.
#[inline]
fn mix_all(x: &mut Block) {
    for half in [1, 2, 4, 8] {
        for k in (0..N).filter(|k| k & half == 0) {
            let (a, b) = x.split_at_mut(k + half);
            for (a, b) in a[k].iter_mut().zip(&mut b[0]) {
                (*a, *b) = (*a + *b, *a - *b);
            }
        }
    }
}

/// What makes one kind of room another, in ms at size 1.
struct Kind {
    /// The shortest and the longest line.
    lines: (f64, f64),
    /// How far each stage of diffusion spreads a click.
    spread: &'static [f64],
    /// The level of the separate first reflections.
    early: f64,
}

const KINDS: [&str; 3] = ["hall", "room", "plate"];
const KIND: [Kind; 3] = [
    Kind {
        lines: (23.0, 137.0),
        spread: &[7.0, 19.0, 41.0],
        early: 0.4,
    },
    Kind {
        lines: (17.0, 107.0),
        spread: &[23.0, 14.5],
        early: 1.0,
    },
    Kind {
        lines: (13.0, 127.0),
        spread: &[3.1, 7.9, 21.0],
        early: 0.0,
    },
];

/// Points of a fractional reading and how finely its place is divided.
const TAPS: usize = 8;
const PLACES: usize = 128;

/// Kaiser-windowed sinc curves for a place past the fourth point. A line is
/// read some twenty times a second for as long as the tail lasts, so the loss of a
/// short curve would shorten the highs; this one is flat to 0.012 dB up to a
/// quarter of the rate.
fn readings() -> &'static [[f32; TAPS]] {
    static T: OnceLock<Vec<[f32; TAPS]>> = OnceLock::new();
    T.get_or_init(|| {
        let bessel = |x: f64| {
            let (mut sum, mut term) = (1.0, 1.0);
            for k in 1..24 {
                term *= (0.5 * x / f64::from(k)).powi(2);
                sum += term;
            }
            sum
        };
        (0..=PLACES)
            .map(|p| {
                let w: [f64; TAPS] = std::array::from_fn(|k| {
                    let x = k as f64 - 3.0 - p as f64 / PLACES as f64;
                    let sinc = if x == 0.0 {
                        1.0
                    } else {
                        (PI * x).sin() / (PI * x)
                    };
                    sinc * bessel(6.0 * (1.0 - (x / 4.0).powi(2)).max(0.0).sqrt())
                });
                let sum: f64 = w.iter().sum();
                w.map(|w| (w / sum) as f32)
            })
            .collect()
    })
}

/// Samples between two curves worked out for a reading that moves.
const HOP: usize = 8;
/// The most points a block reads from a line past the ones it fills.
const PAST: usize = TAPS + 2;

/// The curve for a place between two points.
#[inline]
fn reading(place: f64) -> [f32; TAPS] {
    let place = place * PLACES as f64;
    let p = (place as usize).min(PLACES - 1);
    let (a, b) = (&readings()[p], &readings()[p + 1]);
    let part = (place - p as f64) as f32;
    std::array::from_fn(|k| a[k] + part * (b[k] - a[k]))
}

/// A ring whose first points are repeated after its end, so that what a block
/// reads is one slice.
struct Line {
    buf: Vec<f32>,
    at: usize,
    len: usize,
}

impl Line {
    fn new(longest: f64) -> Self {
        let len = longest as usize + 2 * (BLOCK + PAST);
        Line {
            buf: vec![0.0; len + BLOCK + PAST],
            at: 0,
            len,
        }
    }

    #[inline]
    fn push(&mut self, x: &[f32]) {
        let end = self.at + x.len();
        if self.at >= BLOCK + PAST && end < self.len {
            self.buf[self.at..end].copy_from_slice(x);
            self.at = end;
            return;
        }
        for x in x {
            self.buf[self.at] = *x;
            if self.at < BLOCK + PAST {
                self.buf[self.at + self.len] = *x;
            }
            self.at += 1;
            if self.at == self.len {
                self.at = 0;
            }
        }
    }

    /// The samples from `d` before the one that is pushed next.
    #[inline]
    fn from(&self, d: usize) -> &[f32] {
        let at = if self.at >= d {
            self.at - d
        } else {
            self.at + self.len - d
        };
        &self.buf[at..at + BLOCK + PAST]
    }

    /// The next `n` samples at a distance that goes from `d` to `d + n * by`,
    /// much less than one further.
    #[inline]
    fn read(&self, d: f64, by: f64, n: usize, out: &mut [f32; BLOCK]) {
        let back = d as usize + 5;
        let x = self.from(back);
        let place = |i: usize| (back - 3) as f64 - (d + by * i as f64);
        let mut at = place(0);
        let mut points = reading(at.fract());
        for i in (0..n).step_by(HOP) {
            // Between two hops the curve is blended from one to the next.
            let next = place(i + HOP);
            let after = reading(next.fract());
            let whole = at.min(next) as usize;
            let (mut a, mut b) = ([0.0; TAPS + 1], [0.0; TAPS + 1]);
            a[at as usize - whole..][..TAPS].copy_from_slice(&points);
            b[next as usize - whole..][..TAPS].copy_from_slice(&after);
            let x: &[f32; TAPS + HOP] = x[whole + i..][..TAPS + HOP].try_into().expect("as long");
            let mut sum = [0.0; HOP];
            for k in 0..=TAPS {
                for (j, sum) in sum.iter_mut().enumerate() {
                    *sum += x[k + j] * (a[k] + (b[k] - a[k]) * j as f32 * (1.0 / HOP as f32));
                }
            }
            out[i..i + HOP].copy_from_slice(&sum);
            (at, points) = (next, after);
        }
    }
}

/// A second-order shelf in each line. A loss in dB in proportion to the
/// length of the line makes one decay time of all of them.
struct Shelves {
    /// The corner of each against the common one.
    lean: Lanes,
    m: [Fast; 3],
    a: [Fast; 3],
    s: [Fast; 2],
}

impl Shelves {
    /// `gain` far above the corner (`high`) or far below it, times `all`.
    fn new(high: bool, gain: Lanes, all: Lanes) -> Self {
        let root = gain.map(f64::sqrt);
        let mut m = [[0.0; N]; 3];
        for k in 0..N {
            let (g, r) = (gain[k], root[k]);
            let shelf = if high {
                [g, SQRT_2 * (1.0 - r) * r, 1.0 - g]
            } else {
                [1.0, SQRT_2 * (r - 1.0), g - 1.0]
            };
            for (m, x) in m.iter_mut().zip(shelf) {
                m[k] = (x * all[k]) as f32;
            }
        }
        Shelves {
            lean: root.map(|r| if high { r.sqrt() } else { 1.0 / r.sqrt() }),
            m,
            a: [[0.0; N]; 3],
            s: [[0.0; N]; 2],
        }
    }

    /// Puts the corner at a prewarped frequency.
    #[inline]
    fn corner(&mut self, g: f64) {
        let [a1, a2, a3] = &mut self.a;
        for k in 0..N {
            let g = g * self.lean[k];
            let a = 1.0 / (1.0 + g * (g + SQRT_2));
            (a1[k], a2[k], a3[k]) = (a as f32, (g * a) as f32, (g * g * a) as f32);
        }
    }

    #[inline]
    fn run(&mut self, x: &mut Fast) {
        let ([a1, a2, a3], [m0, m1, m2], [s1, s2]) = (&self.a, &self.m, &mut self.s);
        for k in 0..N {
            let v3 = x[k] - s2[k];
            let v1 = a1[k] * s1[k] + a2[k] * v3;
            let v2 = s2[k] + a2[k] * s1[k] + a3[k] * v3;
            s1[k] = calm(2.0 * v1 - s1[k]);
            s2[k] = calm(2.0 * v2 - s2[k]);
            x[k] = m0[k] * x[k] + m1[k] * v1 + m2[k] * v2;
        }
    }
}

/// Delays and the matrix, no feedback: after two or three of these a click is
/// a dense burst that ends, with no ring of its own.
struct Diffuser {
    lines: [(Line, usize); N],
    /// Each arrival as loud as the decay has it at its time, and a quarter
    /// for the matrix that follows.
    fade: Fast,
}

/// A feedback delay network (Jot 1991) after a diffuser without feedback.
struct Reverb {
    before: [Delay; 2],
    wait: usize,
    spread: Vec<Diffuser>,
    early: f32,
    level: f64,
    lines: Vec<Line>,
    length: Lanes,
    /// How far each line wavers, its cycles a frame and where it starts.
    waver: [Lanes; 3],
    late: Lanes,
    high: Shelves,
    /// Only where the bass has a decay of its own.
    low: Option<Shelves>,
    cut: [OnePole; 2],
    corner: f64,
    cut_at: f64,
    p: [usize; 3],
    rate: f64,
    stereo_in: bool,
}

impl Reverb {
    fn lengths(&self, frame: i64) -> Lanes {
        let [depth, step, start] = &self.waver;
        std::array::from_fn(|k| {
            let turn = (frame as f64 * step[k] + start[k]).rem_euclid(1.0);
            self.length[k] + depth[k] * (TAU * turn).sin()
        })
    }
}

impl Module for Reverb {
    fn restart(&mut self, _: u64, _: f64) -> bool {
        self.before.iter_mut().for_each(Delay::clear);
        let early = self
            .spread
            .iter_mut()
            .flat_map(|d| d.lines.iter_mut().map(|(line, _)| line));
        for line in self.lines.iter_mut().chain(early) {
            line.buf.fill(0.0);
            line.at = 0;
        }
        self.high.s = Default::default();
        if let Some(low) = &mut self.low {
            low.s = Default::default();
        }
        self.cut = Default::default();
        true
    }

    fn run(&mut self, io: &mut Io) {
        let [damping, lowcut, mix] = self.p;
        let n = io.n;
        let corner = prewarp(io.params[damping].at(n - 1), self.rate);
        let cut_at = OnePole::coef(io.params[lowcut].at(n - 1), self.rate);
        if io.age == 0 {
            (self.corner, self.cut_at) = (corner, cut_at);
            self.high.corner(corner);
            self.late = self.lengths(io.frame);
        }
        let part = 1.0 / n as f64;
        let moves = corner != self.corner;
        let turn = (corner - self.corner) * part;
        let cut_turn = (cut_at - self.cut_at) * part;
        let next = self.lengths(io.frame + n as i64);

        let l = io.ports[0].l;
        let r = if self.stereo_in { io.ports[0].r } else { l };
        let mut sides = [[0.0; BLOCK]; 2];
        for i in 0..n {
            for (c, x) in [l[i], r[i]].into_iter().enumerate() {
                self.before[c].push(x);
                sides[c][i] = self.before[c].back(self.wait);
            }
        }
        let mut x: Block = std::array::from_fn(|k| sides[k % 2].map(|x| (x * ENTRY[k]) as f32));
        let mut wet = [[0.0f32; BLOCK]; 2];
        for (stage, d) in self.spread.iter_mut().enumerate() {
            for (k, ((line, len), x)) in d.lines.iter_mut().zip(&mut x).enumerate() {
                line.push(&x[..n]);
                for (x, v) in x.iter_mut().zip(line.from(*len + n)) {
                    *x = v * d.fade[k];
                }
                if stage == 0 {
                    for (w, x) in wet[k % 2].iter_mut().zip(x) {
                        *w += *x * self.early;
                    }
                }
            }
            mix_all(&mut x);
        }
        // Every line is longer than a block, so a block of all of them can be
        // read before any of it is written.
        let mut y: Block = [[0.0; BLOCK]; N];
        for (k, line) in self.lines.iter().enumerate() {
            let by = (next[k] - self.late[k]) * part;
            line.read(self.late[k], by, n, &mut y[k]);
        }
        for i in 0..n {
            if moves {
                self.corner += turn;
                self.high.corner(self.corner);
            }
            let mut now: Fast = std::array::from_fn(|k| y[k][i]);
            self.high.run(&mut now);
            if let Some(low) = &mut self.low {
                low.run(&mut now);
            }
            for (y, now) in y.iter_mut().zip(now) {
                y[i] = now;
            }
        }
        mix_all(&mut y);
        let [left, right] = &mut wet;
        for (k, line) in self.lines.iter_mut().enumerate() {
            let (l, r) = (LEFT[k] as f32, RIGHT[k] as f32);
            for (((x, y), left), right) in
                x[k].iter_mut().zip(&y[k]).zip(&mut *left).zip(&mut *right)
            {
                let heard = y + FIRST * *x;
                *left += l * heard;
                *right += r * heard;
                *x = calm(*x + y);
            }
            line.push(&x[k][..n]);
        }
        let mut share = (0.0, 1.0);
        for i in 0..n {
            let mut w = [wet[0][i], wet[1][i]].map(f64::from);
            self.cut_at += cut_turn;
            for (w, s) in w.iter_mut().zip(&mut self.cut) {
                *w = (*w - s.lp(*w, self.cut_at)) * self.level;
            }
            if i == 0 || io.params[mix].moving() {
                share = (io.params[mix].at(i) * FRAC_PI_2).sin_cos();
            }
            io.out.l[i] = l[i] * share.1 + w[0] * share.0;
            io.out.r[i] = r[i] * share.1 + w[1] * share.0;
        }
        // Exactly there: no error adds up from block to block.
        (self.corner, self.cut_at, self.late) = (corner, cut_at, next);
        if moves {
            self.high.corner(corner);
        }
    }
}

/// The wet level at size 1; a smaller room is louder.
const LEVEL: f64 = 0.17;
/// The level of the first pass, before any line: that of the tail it runs into.
const FIRST: f32 = 0.6;
/// Where the bass begins, in Hz.
const BASS: f64 = 250.0;
/// The most a line bends the pitch in one pass, as a ratio at `motion` 1.
const BEND: f64 = 0.004;

fn make_reverb(s: &Setup) -> Reverb {
    readings();
    let kind = &KIND[s.choice("character")];
    let (size, decay) = (s.number("size"), s.number("decay_s"));
    let ms = 0.001 * s.rate;
    // What is left after so many samples when 60 dB take so many seconds.
    let left = |n: f64, seconds: f64| 10f64.powf(-3.0 * n / (seconds * s.rate));
    // The rooms are the same in every patch; only the motion has a seed.
    let shake = |k: usize, of: usize| random_at(SHUFFLE, (of * N + k) as i64);
    // A shuffled 0 to 15, moved a little, over 16: an order would add up to a
    // side with the signs.
    let places = |of: usize| -> Lanes {
        std::array::from_fn(|k| {
            let ahead = (0..N).filter(|j| shake(*j, 2 * of) < shake(k, 2 * of));
            (ahead.count() as f64 + 0.5 + 0.45 * shake(k, 2 * of + 1)) / N as f64
        })
    };

    let spread = kind.spread.iter().enumerate().map(|(stage, span)| {
        // One arrival in each sixteenth of the span.
        let lines = places(stage + 1).map(|at| {
            let n = (at * span * size.min(1.2) * ms).round() as usize;
            (Line::new(n as f64), n)
        });
        let fade = std::array::from_fn(|k| 0.25 * left(lines[k].1 as f64, decay));
        Diffuser {
            lines,
            fade: fast(fade),
        }
    });
    let (short, long) = kind.lines;
    // No line takes much of the shortest decay: that would fall in steps.
    let [treble, bass] = ["treble", "bass"].map(|p| s.number(p));
    let most = 250.0 * decay * treble.min(bass).min(1.0) / long;
    let scale = size.cbrt().min(most.max(0.35));
    let length = places(0).map(|at| (short + (long - short) * at) * scale * ms);
    let step: Lanes = std::array::from_fn(|k| {
        let hz = 0.15 * 4f64.powf(((k * 7) % N) as f64 / (N - 1) as f64);
        match s.loop_frames {
            Some(l) => (hz * l / s.rate).round().max(1.0) / l,
            None => hz / s.rate,
        }
    });
    let depth = std::array::from_fn(|k| {
        (s.number("motion") * BEND / (TAU * step[k])).min(0.15 * length[k])
    });
    let start = std::array::from_fn(|k| random_at(s.random, k as i64));
    let mid = length.map(|n| left(n, decay));
    let band = |ratio: f64| std::array::from_fn(|k| left(length[k], decay * ratio) / mid[k]);
    let low = (bass != 1.0).then(|| {
        let mut low = Shelves::new(false, band(bass), [1.0; N]);
        low.corner(prewarp(BASS, s.rate));
        low
    });
    let wait = s.number("predelay_ms") * ms;
    Reverb {
        before: [0, 1].map(|_| Delay::new(wait as usize + 1)),
        wait: wait.round() as usize,
        spread: spread.collect(),
        early: (4.0 * kind.early) as f32,
        level: LEVEL * (scale / size).sqrt(),
        lines: length.iter().map(|n| Line::new(1.15 * n)).collect(),
        length,
        waver: [depth, step, start],
        late: length,
        high: Shelves::new(true, band(treble), mid.map(|g| 0.25 * g)),
        low,
        cut: Default::default(),
        corner: 0.0,
        cut_at: 0.0,
        p: ["damping_hz", "lowcut_hz", "mix"].map(|p| s.param(p)),
        rate: s.rate,
        stereo_in: s.inputs[0] == 2,
    }
}

/// The longest decay of the three bands.
fn longest(r: &Reach) -> f64 {
    r.bounds("decay_s").1 * r.bounds("bass").1.max(1.0)
}

pub(super) fn reverb() -> ModuleDef {
    ModuleDef {
        id: "reverb",
        group: "space",
        scope: Scope::Shared,
        summary: "a hall, a room or a plate, dense and slowly moving; stereo in and out",
        inputs: vec![PortDef::audio("in", "what is put in the room")],
        params: vec![
            ParamDef::choice(
                "character",
                &KINDS,
                "hall",
                "hall: smooth; room: short, with first reflections of its own; plate: dense at once",
            ),
            ParamDef::log(
                "decay_s",
                (0.1, 12.0),
                1.8,
                "s",
                "how long it takes to fall 60 dB",
            )
            .fixed(),
            ParamDef::linear("size", (0.2, 2.0), 1.0, "", "small and dense to large").fixed(),
            ParamDef::linear(
                "predelay_ms",
                (0.0, 250.0),
                10.0,
                "ms",
                "how late the room answers; keeps the attack clear",
            )
            .fixed(),
            ParamDef::log(
                "damping_hz",
                (300.0, 20000.0),
                6000.0,
                "Hz",
                "the room swallows what is above, as fast as treble says",
            ),
            ParamDef::linear(
                "treble",
                (0.1, 1.0),
                0.3,
                "",
                "the decay well above damping_hz, as a part of decay_s",
            )
            .fixed(),
            ParamDef::linear(
                "bass",
                (0.3, 2.0),
                1.0,
                "",
                "the decay well below 250 Hz, as a part of decay_s",
            )
            .fixed(),
            ParamDef::linear("motion", (0.0, 1.0), 0.5, "", "how much the tail wavers").fixed(),
            ParamDef::log(
                "lowcut_hz",
                (10.0, 2000.0),
                180.0,
                "Hz",
                "no reverb below this",
            ),
            ParamDef::linear("mix", (0.0, 1.0), 0.25, "", "dry to wet"),
        ],
        channels: |_| 2,
        ends: Ends::After(longest),
        settles: |r| 1.2 * longest(r) + 0.4,
        cost: |_| 220.0,
        make: |s| Box::new(make_reverb(s)),
        ..ModuleDef::blank()
    }
}
