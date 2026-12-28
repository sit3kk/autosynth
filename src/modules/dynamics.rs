use super::like_input;
use crate::dsp::{db, decimator, prewarp, rest, Svf};
use crate::registry::*;
use std::collections::VecDeque;
use std::f64::consts::SQRT_2;

/// How far over a threshold a level counts, in dB: a knee 6 dB wide.
#[inline]
fn knee(over: f64) -> f64 {
    if over <= -3.0 {
        0.0
    } else if over >= 3.0 {
        over
    } else {
        (over + 3.0).powi(2) / 12.0
    }
}

/// The part of the way that a smoother goes in one sample.
fn coef(ms: f64, rate: f64) -> f64 {
    1.0 - (-1.0 / (ms * 0.001 * rate)).exp()
}

struct Compressor {
    p: [usize; 6],
    rate: f64,
    /// Gain reduction in dB.
    down: f64,
    channels: usize,
}

impl Module for Compressor {
    fn restart(&mut self, _: u64, _: f64) -> bool {
        self.down = 0.0;
        true
    }

    fn run(&mut self, io: &mut Io) {
        let [threshold, ratio, attack, release, makeup, mix] =
            self.p.map(|p| io.params[p].at(io.n - 1));
        let (a, r) = (coef(attack, self.rate), coef(release, self.rate));
        let up = db(makeup);
        for i in 0..io.n {
            let mut peak = io.ports[0].l[i].abs();
            if self.channels == 2 {
                peak = peak.max(io.ports[0].r[i].abs());
            }
            let over = 20.0 * peak.max(1e-7).log10() - threshold;
            let want = (1.0 - 1.0 / ratio) * knee(over);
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

/// Where raising ends, in dBFS: what is quieter is noise or a tail's end.
const FLOOR: f64 = -90.0;
/// How long each band takes, against `time_ms`.
const PACE: [f64; 3] = [2.0, 1.0, 0.5];

/// A low-pass and a high-pass of 24 dB an octave (Linkwitz and Riley: two
/// equal Butterworths each) that add up to an allpass.
#[derive(Default, Clone, Copy)]
struct Crossover {
    first: Svf,
    second: [Svf; 2],
}

impl Crossover {
    #[inline]
    fn tick(&mut self, x: f64, g: f64) -> (f64, f64) {
        let (lp, _, hp) = self.first.tick(x, g, SQRT_2);
        let (low, _, _) = self.second[0].tick(lp, g, SQRT_2);
        let (_, _, high) = self.second[1].tick(hp, g, SQRT_2);
        (low, high)
    }
}

/// The three bands of one channel. They add up to the input with its phase
/// turned by an allpass at each crossover.
#[derive(Default, Clone, Copy)]
struct Bands {
    cross: [Crossover; 2],
    turn: Svf,
}

impl Bands {
    #[inline]
    fn tick(&mut self, x: f64, g: [f64; 2]) -> [f64; 3] {
        let (low, over) = self.cross[0].tick(x, g[0]);
        let (mid, high) = self.cross[1].tick(over, g[1]);
        // The low band turns like the sum of the other two.
        let (_, bp, _) = self.turn.tick(low, g[1], SQRT_2);
        [low - 2.0 * SQRT_2 * bp, mid, high]
    }
}

/// The peak level and the gain of one band.
#[derive(Default, Clone, Copy)]
struct Follower {
    peak: f64,
    /// In dB.
    gain: f64,
}

struct Multiband {
    p: [usize; 6],
    levels: [usize; 3],
    g: [f64; 2],
    rate: f64,
    bands: [Bands; 2],
    followers: [Follower; 3],
    channels: usize,
}

impl Module for Multiband {
    fn restart(&mut self, _: u64, _: f64) -> bool {
        self.bands = Default::default();
        self.followers = Default::default();
        true
    }

    fn run(&mut self, io: &mut Io) {
        let [amount, level, up, down, limit, time] = self.p.map(|p| &io.params[p]);
        let time = time.at(io.n - 1);
        let attack = PACE.map(|p| coef(0.1 * p * time, self.rate));
        let fall = PACE.map(|p| 1.0 - coef(p * time, self.rate));
        for i in 0..io.n {
            let mut x = [[0.0; 3]; 2];
            for c in 0..self.channels {
                x[c] = self.bands[c].tick(io.ports[0].ch(c)[i], self.g);
            }
            let mut y = [0.0; 2];
            for (b, h) in self.followers.iter_mut().enumerate() {
                h.peak = rest((h.peak * fall[b]).max(x[0][b].abs()).max(x[1][b].abs()));
                let now = 20.0 * h.peak.max(1e-7).log10();
                let over = now - level.at(i);
                let raise = (up.at(i) * knee(-over))
                    .min(limit.at(i))
                    .min((now - FLOOR).max(0.0));
                let want = raise - down.at(i) * knee(over);
                h.gain = rest(h.gain + (want - h.gain) * attack[b]);
                let g = db(amount.at(i) * (h.gain + io.params[self.levels[b]].at(i)));
                y[0] += x[0][b] * g;
                y[1] += x[1][b] * g;
            }
            for (c, y) in y.iter().enumerate().take(self.channels) {
                io.out.ch_mut(c)[i] = *y;
            }
        }
    }
}

/// What a module with nothing to do gives.
struct Pass(usize);

impl Module for Pass {
    fn restart(&mut self, _: u64, _: f64) -> bool {
        true
    }

    fn run(&mut self, io: &mut Io) {
        for c in 0..self.0 {
            *io.out.ch_mut(c) = *io.ports[0].ch(c);
        }
    }
}

pub(super) fn multiband() -> ModuleDef {
    ModuleDef {
        id: "multiband",
        group: "dynamics",
        scope: Scope::Shared,
        summary: "pulls the low, the mid and the high band each towards one level, loud parts down and quiet ones up, both sides together; it turns the phase around the crossovers, so a dry path beside it cancels there. After a gap the raised gain lands on the next attack: put a `limiter` after it",
        inputs: vec![PortDef::audio("in", "what is compressed")],
        params: vec![
            ParamDef::linear("amount", (0.0, 1.0), 1.0, "", "scales every gain below, in dB; at 0 for the whole render the input passes untouched, at 0 on the way elsewhere only its phase is turned"),
            ParamDef::linear("level_db", (-60.0, 0.0), -24.0, "dB", "the peak level each band is pulled towards"),
            ParamDef::linear("up", (0.0, 1.0), 0.5, "", "how much of the way a band under the level is raised"),
            ParamDef::linear("down", (0.0, 1.0), 0.5, "", "how much of the way a band over the level is turned down; 0.5 is a ratio of 2, 0.75 of 4, 1 a flat top"),
            ParamDef::linear("up_limit_db", (0.0, 36.0), 18.0, "dB", "the most a band is raised; it is also raised by no more than it lies over -90 dBFS, so silence stays silent"),
            ParamDef::log("time_ms", (10.0, 500.0), 100.0, "ms", "how fast the mid band lets go; it takes hold ten times as fast. The low band takes twice as long, the high one half; short distorts low notes: a sine of 40 Hz at -6 dBFS gets 0.08 % of harmonics at 100 ms and 4 % at 10"),
            ParamDef::log("low_hz", (40.0, 1000.0), 120.0, "Hz", "where the low band ends").fixed(),
            ParamDef::log("high_hz", (1000.0, 16000.0), 2500.0, "Hz", "where the high band starts").fixed(),
            ParamDef::linear("low_db", (-24.0, 24.0), 0.0, "dB", "level of the low band afterwards"),
            ParamDef::linear("mid_db", (-24.0, 24.0), 0.0, "dB", "level of the mid band afterwards"),
            ParamDef::linear("high_db", (-24.0, 24.0), 0.0, "dB", "level of the high band afterwards"),
        ],
        channels: like_input,
        ends: Ends::After(|_| 0.0),
        // The low band from 20 dB over full scale to the floor.
        settles: |r| 0.03 * r.bounds("time_ms").1 + 0.2,
        cost: |r| 100.0 + 40.0 * like_input(r) as f64,
        make: |s| {
            if s.highest("amount") <= 0.0 {
                return Box::new(Pass(s.channels));
            }
            Box::new(Multiband {
                p: ["amount", "level_db", "up", "down", "up_limit_db", "time_ms"]
                    .map(|p| s.param(p)),
                levels: ["low_db", "mid_db", "high_db"].map(|p| s.param(p)),
                g: ["low_hz", "high_hz"].map(|p| prewarp(s.number(p), s.rate)),
                rate: s.rate,
                bands: Default::default(),
                followers: Default::default(),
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
    zeros: [usize; 2],
    /// Frames a peak holds the gain down for.
    span: u64,
    /// The lowest gains asked for in that time: frames and gains, both rising.
    low: VecDeque<(u64, f64)>,
    now: u64,
    held: f64,
    means: [Mean; 2],
}

impl Module for Limiter {
    fn restart(&mut self, _: u64, _: f64) -> bool {
        for x in &mut self.x {
            x.x.fill(0.0);
            x.at = 0;
        }
        self.zeros = [0; 2];
        self.low.clear();
        self.now = 0;
        self.held = 1.0;
        for m in &mut self.means {
            m.last.x.fill(1.0);
            m.last.at = 0;
            m.sum = m.last.len as f64;
        }
        true
    }

    fn run(&mut self, io: &mut Io) {
        let release = io.params[self.release].at(io.n - 1);
        let back = 1.0 - (-1.0 / (release * 0.001 * self.rate)).exp();
        let window = 2 * self.half + 1;
        for i in 0..io.n {
            let gain = db(io.params[self.gain].at(i));
            let mut peak = 0.0f64;
            for c in 0..self.channels {
                let sample = io.ports[0].ch(c)[i] * gain;
                self.x[c].push(sample);
                if sample == 0.0 {
                    self.zeros[c] = self.zeros[c].saturating_add(1);
                    if self.zeros[c] >= window {
                        continue;
                    }
                } else {
                    self.zeros[c] = 0;
                }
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
            ParamDef::log("release_ms", (5.0, 1000.0), 100.0, "ms", "how fast it lets go; short is louder and distorts low notes"),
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
                zeros: [0; 2],
                span: span as u64,
                low: VecDeque::with_capacity(span + 1),
                now: 0,
                held: 1.0,
                means: [Mean::new(a), Mean::new(span + 1 - a)],
            })
        },
        ..ModuleDef::blank()
    }
}

struct Duck {
    beats: (f64, f64),
    count: f64,
    recent: [f64; 2],
    /// Event times in frames, in order.
    events: Vec<f64>,
    periodic: Option<(f64, f64)>,
    round: Option<f64>,
    p: [usize; 4],
    rate: f64,
    channels: usize,
}

impl Module for Duck {
    fn tempo(&mut self, beat: f64, origin: f64) {
        self.periodic = Some((origin + self.beats.0 * beat, self.beats.1 * beat));
    }

    fn restart(&mut self, _: u64, _: f64) -> bool {
        self.count = 0.0;
        self.recent = [f64::NEG_INFINITY; 2];
        true
    }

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
            let s = if let Some((first, every)) = self.periodic {
                // Only future hits move with the beat. Attack, hold and
                // release run in milliseconds from the actual hit.
                let next = first + self.count * every;
                if f >= next {
                    self.recent = [next, self.recent[0]];
                    self.count += 1.0;
                }
                shape(f - self.recent[0]).max(shape(f - self.recent[1]))
            } else if n == 0 {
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
        summary: "turns down at given times, for rhythm or to leave room for a kick; driven by times, not by another part's audio (not a sidechain)",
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
                count: 0.0,
                recent: [f64::NEG_INFINITY; 2],
                beats: (s.number("offset_beats"), s.number("every_beats")),
                periodic: s.live.then(|| {
                    let frames = s.beat * s.rate;
                    (s.number("offset_beats") * frames, s.number("every_beats") * frames)
                }),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bands_come_to_rest() {
        // Silence after a loud start, and DC, which leaves two bands empty.
        for (after, low) in [(0.0, 0.0), (0.5, 0.5)] {
            let mut m = Multiband {
                p: [0, 1, 2, 3, 4, 5],
                levels: [6; 3],
                g: [120.0, 2500.0].map(|hz| prewarp(hz, 48_000.0)),
                rate: 48_000.0,
                bands: Default::default(),
                followers: Default::default(),
                channels: 1,
            };
            let params = [1.0, -24.0, 0.5, 0.5, 18.0, 10.0, 0.0].map(|x| Track {
                v: [x; BLOCK],
                moving: false,
                rests: false,
                audio: false,
            });
            let note = NoteNow {
                hz: [440.0; BLOCK],
                gate: true,
                on: None,
                starts: false,
                velocity: 1.0,
                accent: 0.0,
                midi: 69,
                random: 0.0,
                nth: 0,
            };
            // Four seconds; the slowest gain has a time constant of 2 ms.
            for block in 0..6000 {
                let (mut x, mut out) = (Buf::ZERO, Buf::ZERO);
                x.l = [if block < 100 { 1.0 } else { after }; BLOCK];
                m.run(&mut Io {
                    n: BLOCK,
                    frame: block * BLOCK as i64,
                    age: block as u64 * BLOCK as u64,
                    ports: &[x],
                    params: &params,
                    note: &note,
                    out: &mut out,
                });
            }
            let [a, b, c] = m.followers.map(|f| (f.peak, f.gain));
            assert!((a.0 - low).abs() < 1e-9 && (a.1 == 0.0) == (low == 0.0));
            assert_eq!([b, c], [(0.0, 0.0); 2], "after {after}");
        }
    }
}
