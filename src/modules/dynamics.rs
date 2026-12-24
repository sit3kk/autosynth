use super::like_input;
use crate::dsp::{db, decimator};
use crate::registry::*;
use std::collections::VecDeque;

struct Compressor {
    p: [usize; 6],
    rate: f64,
    /// Gain reduction in dB.
    down: f64,
    channels: usize,
}

impl Module for Compressor {
    fn run(&mut self, io: &mut Io) {
        let [threshold, ratio, attack, release, makeup, mix] =
            self.p.map(|p| io.params[p].at(io.n - 1));
        let coef = |ms: f64| 1.0 - (-1.0 / (ms * 0.001 * self.rate)).exp();
        let (a, r) = (coef(attack), coef(release));
        let up = db(makeup);
        for i in 0..io.n {
            let mut peak = io.ports[0].l[i].abs();
            if self.channels == 2 {
                peak = peak.max(io.ports[0].r[i].abs());
            }
            let over = 20.0 * peak.max(1e-7).log10() - threshold;
            // A knee 6 dB wide.
            let want = (1.0 - 1.0 / ratio)
                * if over <= -3.0 {
                    0.0
                } else if over >= 3.0 {
                    over
                } else {
                    (over + 3.0).powi(2) / 12.0
                };
            self.down += (want - self.down) * if want > self.down { a } else { r };
            let g = db(-self.down) * up;
            for c in 0..self.channels {
                let x = io.ports[0].ch(c)[i];
                io.out.ch_mut(c)[i] = x + (x * g - x) * mix;
            }
        }
    }
}

pub(super) fn compressor() -> ModuleDef {
    ModuleDef {
        id: "compressor",
        group: "dynamics",
        scope: Scope::Shared,
        summary: "evens out the level of this sound by its own peaks, both sides together",
        inputs: vec![PortDef::audio("in", "what is compressed")],
        params: vec![
            ParamDef::linear("threshold_db", (-60.0, 0.0), -18.0, "dB", "where it starts"),
            ParamDef::log(
                "ratio",
                (1.0, 20.0),
                3.0,
                "",
                "how many dB in make one dB out",
            ),
            ParamDef::log(
                "attack_ms",
                (0.05, 200.0),
                8.0,
                "ms",
                "how fast it turns down; slow lets the attack through",
            ),
            ParamDef::log(
                "release_ms",
                (5.0, 2000.0),
                120.0,
                "ms",
                "how fast it lets go",
            ),
            ParamDef::linear("makeup_db", (0.0, 24.0), 0.0, "dB", "level afterwards"),
            ParamDef::linear("mix", (0.0, 1.0), 1.0, "", "clean to compressed"),
        ],
        channels: like_input,
        ends: Ends::After(|_| 0.0),
        settles: |r| 0.008 * r.bounds("release_ms").1,
        cost: |_| 40.0,
        make: |s| {
            Box::new(Compressor {
                p: [
                    "threshold_db",
                    "ratio",
                    "attack_ms",
                    "release_ms",
                    "makeup_db",
                    "mix",
                ]
                .map(|p| s.param(p)),
                rate: s.rate,
                down: 0.0,
                channels: s.channels,
            })
        },
        ..ModuleDef::blank()
    }
}

/// Points between two samples of the output at which a peak is looked for.
const FINE: usize = 4;
/// Samples of the output that the filter of [`decimator`] looks ahead.
const HALF: usize = 32;
/// How far under the ceiling it aims, in dB: the filter down to the output
/// rate hears a gain that moves.
const SPARE: f64 = 0.03;

/// The last samples of a signal in one piece, the oldest first.
struct Recent {
    x: Vec<f64>,
    len: usize,
    at: usize,
}

impl Recent {
    fn new(len: usize, fill: f64) -> Self {
        Recent {
            x: vec![fill; 2 * len],
            len,
            at: 0,
        }
    }

    #[inline]
    fn push(&mut self, x: f64) {
        self.x[self.at] = x;
        self.x[self.at + self.len] = x;
        self.at = (self.at + 1) % self.len;
    }

    #[inline]
    fn all(&self) -> &[f64] {
        &self.x[self.at..self.at + self.len]
    }
}

/// The mean of the last samples.
struct Mean {
    last: Recent,
    sum: f64,
}

impl Mean {
    fn new(len: usize) -> Self {
        Mean {
            last: Recent::new(len, 1.0),
            sum: len as f64,
        }
    }

    #[inline]
    fn tick(&mut self, x: f64) -> f64 {
        self.sum += x - self.last.all()[0];
        self.last.push(x);
        self.sum / self.last.len as f64
    }
}

#[inline]
fn dot(a: &[f64], b: &[f64]) -> f64 {
    let mut s = [0.0; 8];
    let (a8, b8) = (a.chunks_exact(8), b.chunks_exact(8));
    let rest: f64 = (a8.remainder().iter().zip(b8.remainder()))
        .map(|(x, y)| x * y)
        .sum();
    for (x, y) in a8.zip(b8) {
        for k in 0..8 {
            s[k] += x[k] * y[k];
        }
    }
    s.iter().sum::<f64>() + rest
}

struct Limiter {
    gain: usize,
    release: usize,
    ceiling: f64,
    rate: f64,
    channels: usize,
    /// Whether its samples are those of the file.
    plain: bool,
    /// The filter that makes the file, at the points a peak is looked for.
    points: Vec<Vec<f64>>,
    /// Frames from the newest sample back to the middle of that filter.
    half: usize,
    x: [Recent; 2],
    /// Frames a peak holds the gain down for.
    span: u64,
    /// The lowest gains asked for in that time: frames and gains, both rising.
    low: VecDeque<(u64, f64)>,
    now: u64,
    held: f64,
    means: [Mean; 2],
}

impl Module for Limiter {
    fn run(&mut self, io: &mut Io) {
        let release = io.params[self.release].at(io.n - 1);
        let back = 1.0 - (-1.0 / (release * 0.001 * self.rate)).exp();
        let window = 2 * self.half + 1;
        for i in 0..io.n {
            let gain = db(io.params[self.gain].at(i));
            let mut peak = 0.0f64;
            for c in 0..self.channels {
                self.x[c].push(io.ports[0].ch(c)[i] * gain);
                let x = self.x[c].all();
                let x = &x[x.len() - window..];
                if self.plain {
                    peak = peak.max(x[self.half].abs());
                }
                for p in &self.points {
                    peak = peak.max(dot(x, p).abs());
                }
            }
            let want = self.ceiling / peak.max(self.ceiling);
            while self.low.back().is_some_and(|l| l.1 >= want) {
                self.low.pop_back();
            }
            self.low.push_back((self.now, want));
            if self.low[0].0 + self.span <= self.now {
                self.low.pop_front();
            }
            self.now += 1;
            let low = self.low[0].1;
            self.held = low.min(self.held + (low - self.held) * back);
            // Together the means are as long as `span`, so none of what they
            // hold is over what the sample that leaves now asks for.
            let [a, b] = &mut self.means;
            let g = b.tick(a.tick(self.held));
            for (c, x) in self.x.iter().enumerate().take(self.channels) {
                io.out.ch_mut(c)[i] = x.all()[0] * g;
            }
        }
    }
}

pub(super) fn limiter() -> ModuleDef {
    ModuleDef {
        id: "limiter",
        group: "dynamics",
        scope: Scope::Shared,
        summary: "keeps the peaks of the file under a ceiling, turned down before they come, both sides together; with `guard` at `soft`, which bends peaks over -3 dBFS, keep the ceiling under that",
        inputs: vec![PortDef::audio("in", "what is limited")],
        params: vec![
            ParamDef::linear("gain_db", (0.0, 36.0), 0.0, "dB", "level before the limiter: more is louder"),
            ParamDef::linear("ceiling_db", (-24.0, 0.0), -4.0, "dB", "the highest sample; between the samples, at 48 kHz, a tone passes it by up to 0.4 dB, noise by up to 1.2 (2 at `oversample` 1); the performance's `gain_db` comes after it").fixed(),
            ParamDef::log("release_ms", (5.0, 1000.0), 100.0, "ms", "how fast it lets go; short is louder and bends low notes"),
            ParamDef::linear("lookahead_ms", (3.0, 10.0), 5.0, "ms", "how long before a peak it turns down; the sound still starts on time").fixed(),
        ],
        channels: like_input,
        ends: Ends::After(|_| 0.0),
        settles: |r| 0.014 * r.bounds("release_ms").1 + 0.02,
        latency: |r| 0.001 * r.bounds("lookahead_ms").0,
        cost: |r| 10.0 + 70.0 * like_input(r) as f64,
        make: |s| {
            let over = s.oversample as usize;
            let half = HALF * over;
            let step = FINE / over;
            let taps = decimator(FINE);
            let points = (0..step)
                // Without oversampling the first point is the sample itself.
                .skip(usize::from(over == 1))
                .map(|q| {
                    (0..=2 * half)
                        .map(|j| taps.get(q + (2 * half - j) * step))
                        .map(|t| t.map_or(0.0, |t| t * step as f64))
                        .collect()
                })
                .collect();
            let span = s.latency - half + 1;
            let a = span.div_ceil(2);
            Box::new(Limiter {
                gain: s.param("gain_db"),
                release: s.param("release_ms"),
                ceiling: db(s.number("ceiling_db") - SPARE),
                rate: s.rate,
                channels: s.channels,
                plain: over == 1,
                points,
                half,
                x: [(); 2].map(|()| Recent::new((s.latency + 1).max(2 * half + 1), 0.0)),
                span: span as u64,
                low: VecDeque::new(),
                now: 0,
                held: 1.0,
                means: [Mean::new(a), Mean::new(span + 1 - a)],
            })
        },
        ..ModuleDef::blank()
    }
}

struct Duck {
    /// Event times in frames, in order.
    events: Vec<f64>,
    round: Option<f64>,
    p: [usize; 4],
    rate: f64,
    channels: usize,
}

impl Module for Duck {
    fn run(&mut self, io: &mut Io) {
        let [depth, attack, hold, release] = self.p;
        let ms = 0.001 * self.rate;
        let at = |p: usize| io.params[p].at(0) * ms;
        let (a, h, r) = (at(attack).max(1.0), at(hold), at(release).max(1.0));
        let shape = |t: f64| {
            if t < 0.0 {
                0.0
            } else if t < a {
                t / a
            } else if t < a + h {
                1.0
            } else if t < a + h + r {
                let x = (t - a - h) / r;
                1.0 - x * x * (3.0 - 2.0 * x)
            } else {
                0.0
            }
        };
        let n = self.events.len();
        for i in 0..io.n {
            let mut f = (io.frame + i as i64) as f64;
            if let Some(l) = self.round {
                f = f.rem_euclid(l);
            }
            // The last event and the one before it, round the loop.
            let k = self.events.partition_point(|e| *e <= f);
            let since = |back: usize| -> f64 {
                if k >= back {
                    f - self.events[k - back]
                } else {
                    match self.round {
                        Some(l) if n >= back - k => f + l - self.events[n + k - back],
                        _ => -1.0,
                    }
                }
            };
            let s = if n == 0 {
                0.0
            } else {
                shape(since(1)).max(shape(since(2)))
            };
            let g = db(-s * io.params[depth].at(i));
            for c in 0..self.channels {
                io.out.ch_mut(c)[i] = io.ports[0].ch(c)[i] * g;
            }
        }
    }
}

pub(super) fn duck() -> ModuleDef {
    ModuleDef {
        id: "duck",
        group: "dynamics",
        scope: Scope::Shared,
        summary: "turns down at given times, for rhythm or to leave room for a kick; driven by times, not by another part's audio (it is no sidechain)",
        inputs: vec![PortDef::audio("in", "what is turned down")],
        params: vec![
            ParamDef::choice("on", &["beats", "triggers"], "beats", "`beats`: every `every_beats`; `triggers`: the performance's `triggers`"),
            ParamDef::linear("every_beats", (0.125, 64.0), 1.0, "beats", "how often").fixed(),
            ParamDef::linear("offset_beats", (0.0, 64.0), 0.0, "beats", "where the first is").fixed(),
            ParamDef::linear("depth_db", (0.0, 48.0), 9.0, "dB", "how far down"),
            ParamDef::log("attack_ms", (0.1, 200.0), 4.0, "ms", "how fast it goes down"),
            ParamDef::linear("hold_ms", (0.0, 1000.0), 30.0, "ms", "how long it stays"),
            ParamDef::log("release_ms", (1.0, 4000.0), 180.0, "ms", "how fast it comes back"),
        ],
        channels: like_input,
        ends: Ends::After(|_| 0.0),
        cost: |_| 28.0,
        make: |s| {
            let events = if s.choice("on") == 1 {
                let mut t = s.triggers.to_vec();
                t.sort_by(f64::total_cmp);
                t
            } else {
                let (every, from) = (s.number("every_beats"), s.number("offset_beats"));
                (0..)
                    .map(|k| from + k as f64 * every)
                    .take_while(|b| *b < s.beats - 1e-9)
                    .map(|b| b * s.beat * s.rate)
                    .collect()
            };
            Box::new(Duck {
                events,
                round: s.loop_frames,
                p: ["depth_db", "attack_ms", "hold_ms", "release_ms"].map(|p| s.param(p)),
                rate: s.rate,
                channels: s.channels,
            })
        },
        ..ModuleDef::blank()
    }
}
