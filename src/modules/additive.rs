use super::oscillators::{phase_params, pitch_params, Pitch};
use crate::dsp::random_at;
use crate::patch::Partial;
use crate::registry::*;
use std::f64::consts::TAU;

/// Partials worked on together.
const LANE: usize = 8;
/// Where a partial begins to fade and where it is gone, in times the output
/// rate: above it, what oversampling leaves would fold back.
const FADE: (f64, f64) = (0.45, 0.49);
/// dB of a doubling.
const OCTAVE_DB: f64 = 6.020_599_913_279_624;
/// A partial that has decayed this far is over.
const OVER: f64 = 1e-6;
/// Seconds in which a new note of a sounding voice brings the partials back.
const RISE: f64 = 0.005;
/// How far the voice follows the last partial, in times its decay: to -90 dB.
const TAIL: f64 = 1.5;

/// One slow random line between -1 and 1.
struct Wander {
    key: u64,
    /// Where in its first stretch it starts.
    from: f64,
    stretch: i64,
    a: f64,
    b: f64,
}

impl Wander {
    fn new(key: u64) -> Self {
        Wander {
            key,
            from: random_at(key, -1) * 0.5 + 0.5,
            stretch: 0,
            a: random_at(key, 0),
            b: random_at(key, 1),
        }
    }

    fn at(&mut self, turns: f64) -> f64 {
        let t = turns + self.from;
        let k = t as i64;
        if k != self.stretch {
            self.stretch = k;
            self.a = random_at(self.key, k);
            self.b = random_at(self.key, k + 1);
        }
        let f = t - k as f64;
        self.a + (self.b - self.a) * f * f * (3.0 - 2.0 * f)
    }
}

/// What does not change of a partial, and where it stands.
struct Voice {
    /// Its ratio, in octaves.
    octave: f64,
    /// Its level before `tilt_db`, in doublings.
    level: f64,
    odd: bool,
    ratio: f64,
    own_decay: Option<f64>,
    detune: f64,
    wander: Wander,
    /// The ratio with `stretch` and `detune_cents`.
    tuned: f64,
    /// The level with all that sets it but the decay.
    gain: f64,
    /// Doublings of the level it loses a sample, and its factor for a block.
    fall: f64,
    fall_block: f64,
    env: f64,
}

/// The running sines of [`LANE`] partials: each a point on the unit circle
/// and its turn from one sample to the next.
#[derive(Clone, Copy)]
struct Lane {
    re: [f64; LANE],
    im: [f64; LANE],
    cos: [f64; LANE],
    sin: [f64; LANE],
    hz: [f64; LANE],
    amp: [f64; LANE],
}

impl Lane {
    const ZERO: Lane = Lane {
        re: [1.0; LANE],
        im: [0.0; LANE],
        cos: [1.0; LANE],
        sin: [0.0; LANE],
        hz: [0.0; LANE],
        amp: [0.0; LANE],
    };

    /// Adds `n` samples to `mix` on the way to `amp`. With `BEND`, the turn
    /// itself turns by `(c, s)` before each sample.
    fn run<const BEND: bool>(
        &mut self,
        mix: &mut [[f64; LANE]; BLOCK],
        n: usize,
        amp: &[f64; LANE],
        (c, s): (&[f64; LANE], &[f64; LANE]),
    ) {
        let mut x = *self;
        let mut step = [0.0; LANE];
        for j in 0..LANE {
            step[j] = (amp[j] - x.amp[j]) / n as f64;
        }
        for (i, mix) in mix.iter_mut().enumerate().take(n) {
            let t = (i + 1) as f64;
            for j in 0..LANE {
                mix[j] += x.im[j] * (x.amp[j] + step[j] * t);
                if BEND {
                    let cos = x.cos[j] * c[j] - x.sin[j] * s[j];
                    x.sin[j] = x.cos[j] * s[j] + x.sin[j] * c[j];
                    x.cos[j] = cos;
                }
                let re = x.re[j] * x.cos[j] - x.im[j] * x.sin[j];
                x.im[j] = x.re[j] * x.sin[j] + x.im[j] * x.cos[j];
                x.re[j] = re;
            }
        }
        // Rounding must not move them off the circle.
        for j in 0..LANE {
            let g = 1.5 - 0.5 * (x.re[j] * x.re[j] + x.im[j] * x.im[j]);
            self.re[j] = x.re[j] * g;
            self.im[j] = x.im[j] * g;
            if BEND {
                let g = 1.5 - 0.5 * (x.cos[j] * x.cos[j] + x.sin[j] * x.sin[j]);
                self.cos[j] = x.cos[j] * g;
                self.sin[j] = x.sin[j] * g;
            }
        }
        self.amp = *amp;
    }
}

struct Additive {
    pitch: Pitch,
    voices: Vec<Voice>,
    lanes: Vec<Lane>,
    tilt: usize,
    odd_even: usize,
    stretch: usize,
    detune: usize,
    decay: usize,
    damping: usize,
    motion: usize,
    motion_hz: usize,
    phase: f64,
    mode: usize,
    key: u64,
    rate: f64,
    /// The output rate.
    heard: f64,
    /// Stretches of the slow lines since the voice began.
    turns: f64,
    /// Samples until a new note has the partials back.
    rise: f64,
    /// The values the parts of `voices` were worked out from.
    tuned: [f64; 2],
    levels: [f64; 2],
    decays: [f64; 2],
}

/// The partials of a patch: its list, or a row of harmonics.
fn listed(list: &[Partial], count: usize) -> Vec<Partial> {
    if !list.is_empty() {
        return list.to_vec();
    }
    let row = (1..=count).map(|k| Partial {
        ratio: k as f64,
        level_db: -OCTAVE_DB * (k as f64).log2(),
        decay_s: None,
    });
    row.collect()
}

impl Additive {
    fn new(s: &Setup) -> Self {
        let list = listed(s.partials("partials"), s.number("count") as usize);
        let voices: Vec<Voice> = list
            .iter()
            .enumerate()
            .map(|(k, p)| Voice {
                octave: p.ratio.log2(),
                level: p.level_db / OCTAVE_DB,
                odd: k % 2 == 0,
                ratio: p.ratio,
                own_decay: p.decay_s,
                // The first keeps the note in tune.
                detune: if k == 0 {
                    0.0
                } else {
                    random_at(s.song_random ^ 0xDE7E, k as i64)
                },
                wander: Wander::new(s.random.wrapping_add((k as u64 + 1) * 0x9E37_79B9)),
                tuned: 0.0,
                gain: 0.0,
                fall: 0.0,
                fall_block: 1.0,
                env: 1.0,
            })
            .collect();
        Additive {
            pitch: Pitch::new(s),
            lanes: vec![Lane::ZERO; voices.len().div_ceil(LANE)],
            voices,
            tilt: s.param("tilt_db"),
            odd_even: s.param("odd_even"),
            stretch: s.param("stretch"),
            detune: s.param("detune_cents"),
            decay: s.param("decay_s"),
            damping: s.param("damping"),
            motion: s.param("motion_db"),
            motion_hz: s.param("motion_hz"),
            phase: s.number("phase"),
            mode: s.choice("phase_mode"),
            key: s.random,
            rate: s.rate,
            heard: s.rate / s.oversample,
            turns: 0.0,
            rise: 0.0,
            tuned: [f64::NAN; 2],
            levels: [f64::NAN; 2],
            decays: [f64::NAN; 2],
        }
    }

    /// Works out what the parameters at sample `i` make of each partial.
    fn follow(&mut self, io: &Io, i: usize) {
        let of = |p: usize| io.params[p].at(i);
        let now = [of(self.stretch), of(self.detune)];
        if now != self.tuned {
            self.tuned = now;
            for v in &mut self.voices {
                v.tuned = (v.octave * now[0] + v.detune * now[1] / 1200.0).exp2();
            }
        }
        let now = [of(self.tilt), of(self.odd_even)];
        let motion = of(self.motion);
        if now != self.levels || motion > 0.0 {
            // After the last block with motion they are worked out once more.
            self.levels = if motion > 0.0 { [f64::NAN; 2] } else { now };
            for v in &mut self.voices {
                let mut level = v.level + v.octave * now[0] / OCTAVE_DB;
                if motion > 0.0 {
                    level += v.wander.at(self.turns) * motion / OCTAVE_DB;
                }
                let left = if v.odd { 1.0 + now[1] } else { 1.0 - now[1] };
                v.gain = level.exp2() * left.min(1.0);
            }
        }
        let now = [of(self.decay), of(self.damping)];
        if now != self.decays {
            self.decays = now;
            for v in &mut self.voices {
                let mut t = v.own_decay.unwrap_or(now[0]);
                v.fall = 0.0;
                if !Partial::holds(t) {
                    if v.own_decay.is_none() {
                        t /= 1.0 + now[1] * 2.0 * (v.ratio - 1.0).max(0.0);
                    }
                    v.fall = 60.0 / OCTAVE_DB / (t * self.rate);
                }
                v.fall_block = (-v.fall * BLOCK as f64).exp2();
            }
        }
    }

    /// The frequency and the level of partial `k` at a pitch.
    fn aim(&self, k: usize, hz: f64) -> (f64, f64) {
        let v = &self.voices[k];
        let (hz, top) = (hz * v.tuned, FADE.1 * self.heard);
        if hz >= top {
            return (top, 0.0);
        }
        let x = (hz / self.heard - FADE.0) / (FADE.1 - FADE.0);
        let x = x.max(0.0);
        (hz, v.gain * v.env * (1.0 - x * x * (3.0 - 2.0 * x)))
    }

    fn start(&mut self, io: &Io, hz: f64) {
        self.follow(io, 0);
        for k in 0..self.voices.len() {
            let (f, amp) = self.aim(k, hz);
            let phase = match self.mode {
                1 => self.phase * self.voices[k].ratio + io.frame as f64 * f / self.rate,
                2 => random_at(self.key, k as i64) * 0.5 + 0.5,
                _ => self.phase * self.voices[k].ratio,
            };
            let l = &mut self.lanes[k / LANE];
            let j = k % LANE;
            (l.im[j], l.re[j]) = (TAU * phase.rem_euclid(1.0)).sin_cos();
            (l.sin[j], l.cos[j]) = (TAU * f / self.rate).sin_cos();
            l.hz[j] = f;
            l.amp[j] = amp;
        }
    }

    fn decay(&mut self, n: usize) {
        let back = (n as f64 / self.rise).min(1.0);
        let rising = self.rise > 0.0;
        self.rise = (self.rise - n as f64).max(0.0);
        for v in &mut self.voices {
            if rising {
                v.env += (1.0 - v.env) * back;
            } else if v.fall > 0.0 && v.env > 0.0 {
                v.env *= if n == BLOCK {
                    v.fall_block
                } else {
                    (-v.fall * n as f64).exp2()
                };
                if v.env < OVER {
                    v.env = 0.0;
                }
            }
        }
    }
}

impl Module for Additive {
    fn run(&mut self, io: &mut Io) {
        let n = io.n;
        let mut hz = [0.0; BLOCK];
        self.pitch.fill(io, &mut hz);
        if io.age == 0 {
            self.start(io, hz[0]);
        } else if io.note.on.is_some() {
            self.rise = RISE * self.rate;
        }
        self.turns += io.params[self.motion_hz].at(n - 1) * n as f64 / self.rate;
        self.follow(io, n - 1);
        self.decay(n);

        let mut mix = [[0.0; LANE]; BLOCK];
        for lane in 0..self.lanes.len() {
            let from = lane * LANE;
            let (mut to, mut amp) = ([0.0; LANE], [0.0; LANE]);
            for j in 0..LANE.min(self.voices.len() - from) {
                (to[j], amp[j]) = self.aim(from + j, hz[n - 1]);
            }
            let l = &mut self.lanes[lane];
            if to == l.hz {
                if amp != [0.0; LANE] || l.amp != amp {
                    l.run::<false>(&mut mix, n, &amp, (&amp, &amp));
                }
                continue;
            }
            // The frequency goes straight to where it is at the end.
            let mut bend = [0.0; LANE];
            for j in 0..LANE {
                bend[j] = TAU * (to[j] - l.hz[j]) / (self.rate * n as f64);
            }
            let (s, c) = turn(&bend);
            l.run::<true>(&mut mix, n, &amp, (&c, &s));
            l.hz = to;
        }
        for (o, m) in io.out.l.iter_mut().zip(&mix).take(n) {
            *o = m.iter().sum();
        }
    }
}

/// Sines and cosines of angles that are small unless the pitch jumps.
fn turn(x: &[f64; LANE]) -> ([f64; LANE], [f64; LANE]) {
    let (mut s, mut c) = ([0.0; LANE], [0.0; LANE]);
    if x.iter().all(|x| x.abs() < 0.01) {
        for j in 0..LANE {
            let q = x[j] * x[j];
            s[j] = x[j] * (1.0 - q / 6.0 * (1.0 - q / 20.0 * (1.0 - q / 42.0)));
            c[j] = 1.0 - q / 2.0 * (1.0 - q / 12.0 * (1.0 - q / 30.0));
        }
    } else {
        for j in 0..LANE {
            (s[j], c[j]) = x[j].sin_cos();
        }
    }
    (s, c)
}

pub(super) fn additive() -> ModuleDef {
    let mut params = vec![
        ParamDef {
            id: "partials",
            holds: Holds::Partials,
            audio_rate: false,
            moves: Moves::Fixed,
            help: "up to 64 sines, each a `ratio` to the pitch, a `level_db` (0 is as loud as a sine `osc`) and, if it needs one, a `decay_s` of its own; left out, a row of harmonics",
        },
        ParamDef::count("count", (1.0, 64.0), 32.0, "harmonics of the row, each at 1/n of the first as in a saw"),
        ParamDef::linear(
            "tilt_db",
            (-24.0, 6.0),
            0.0,
            "dB",
            "added to the level for every octave above the pitch",
        ),
        ParamDef::linear(
            "odd_even",
            (-1.0, 1.0),
            0.0,
            "",
            "at 1 only the odd partials are left, hollow; at -1 only the even; counted along the list",
        ),
        ParamDef::linear(
            "stretch",
            (0.7, 1.3),
            1.0,
            "",
            "the partials pushed together or apart: the power of their ratios",
        ),
        ParamDef::linear(
            "detune_cents",
            (0.0, 100.0),
            0.0,
            "cents",
            "how far the partials but the first are from their places, each its own way by the seed, alike in every note",
        ),
        ParamDef::log(
            "decay_s",
            Partial::DECAY_S,
            Partial::DECAY_S.1,
            "s",
            "how long the partial at the pitch rings, to -60 dB; at 100 all hold",
        ),
        ParamDef::linear(
            "damping",
            (0.0, 1.0),
            0.3,
            "",
            "how much faster the high partials die, as in `resonator`",
        ),
        ParamDef::linear(
            "motion_db",
            (0.0, 24.0),
            0.0,
            "dB",
            "how far the level of each partial wanders up and down by itself, by the seed",
        ),
        ParamDef::log("motion_hz", (0.01, 10.0), 0.3, "Hz", "how often it takes a new aim"),
    ];
    params.extend(pitch_params());
    params.extend(phase_params());
    ModuleDef {
        id: "additive",
        group: "source",
        summary: "up to 64 sines, listed or harmonic, with tilt, stretch, detune, and a decay and a slow motion of each",
        params,
        ends: Ends::At(|r, _| {
            let list = r.partials("partials");
            let own = list.iter().map(|p| p.decay_s.unwrap_or(r.bounds("decay_s").1));
            let longest = own.reduce(f64::max).unwrap_or(r.bounds("decay_s").1);
            if Partial::holds(longest) {
                f64::INFINITY
            } else {
                longest * TAIL
            }
        }),
        cost: |r| {
            let list = r.partials("partials").len();
            let n = if list > 0 { list as f64 } else { r.bounds("count").1 };
            let moves = |p| r.bounds(p).0 < r.bounds(p).1;
            let still = r.bounds("motion_db").1 <= 0.0
                && !["tilt_db", "odd_even", "stretch", "detune_cents", "tune_st", "fine_cents"]
                    .into_iter()
                    .any(moves);
            10.0 + n * if still { 1.3 } else { 3.0 }
        },
        make: |s| Box::new(Additive::new(s)),
        ..ModuleDef::blank()
    }
}
