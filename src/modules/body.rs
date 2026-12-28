use super::filters::{HOLD, SIXTY_DB};
use super::like_input;
use crate::dsp::{db, prewarp, rest, Delay, OnePole, Svf};
use crate::patch::midi_hz;
use crate::registry::*;
use std::f64::consts::{PI, SQRT_2, TAU};
use std::sync::OnceLock;

/// A box: the modes of its plates and its air, beside what the bridge passes
/// on directly.
struct Model {
    /// Under this corner, in Hz, nothing is passed on directly.
    low: f64,
    direct: f64,
    /// Hz, Q, and the level at the peak; under 0 it works against the rest.
    modes: &'static [(f64, f64, f64)],
}

const MODELS: [Model; 4] = [
    // Up to 3431 Hz fitted to the levels of the partials of a steel-string
    // guitar against those of plucked strings without a body. The last four
    // are not measured: they keep the top near +7 dB, where the plucked
    // strings have too little left to compare.
    Model {
        low: 55.0,
        direct: 0.857,
        modes: &[
            (106.0, 6.6, 1.77),
            (156.0, 5.1, 5.87),
            (212.0, 9.3, 2.45),
            (280.0, 11.4, 0.39),
            (303.0, 12.4, 0.25),
            (386.0, 13.0, 0.31),
            (419.0, 9.0, -0.41),
            (472.0, 10.5, -0.46),
            (478.0, 10.1, 0.48),
            (542.0, 9.8, -0.19),
            (623.0, 9.0, -0.19),
            (679.0, 11.4, -0.13),
            (777.0, 8.8, 0.22),
            (883.0, 9.8, -0.14),
            (1026.0, 13.6, 0.22),
            (1090.0, 13.4, 0.25),
            (1204.0, 7.6, -0.27),
            (1320.0, 11.1, -0.12),
            (1552.0, 7.7, -0.18),
            (1790.0, 14.0, 0.30),
            (2084.0, 9.3, -0.21),
            (2295.0, 7.5, -0.31),
            (2566.0, 9.0, -0.20),
            (2780.0, 7.9, -0.35),
            (3160.0, 7.3, -0.53),
            (3431.0, 12.0, -0.51),
            (4073.0, 3.0, 0.89),
            (5165.0, 2.7, 0.86),
            (6519.0, 2.7, 0.79),
            (8448.0, 2.5, 1.14),
        ],
    },
    // 96, 196 and 294 Hz are the first coupled modes of one classical guitar,
    // 395 and 580 Hz the air modes of another: both from search extracts, the
    // first most likely of PMC11360423, the papers not read. The rest is made
    // up, at the density and Q typical of guitars (Richardson & Brooke, "Modes
    // of vibration and radiation fields of guitars", from an extract). All
    // levels are ours.
    Model {
        low: 70.0,
        direct: 0.7,
        modes: &[
            (96.0, 24.0, 4.00),
            (196.0, 26.0, 4.20),
            (294.0, 30.0, 1.80),
            (395.0, 34.0, 0.90),
            (427.0, 39.1, -0.51),
            (483.0, 38.8, 0.69),
            (563.0, 33.0, 0.54),
            (580.0, 34.0, 0.80),
            (620.0, 34.6, -0.63),
            (669.0, 35.8, 0.62),
            (767.0, 30.4, -0.69),
            (862.0, 29.7, 0.57),
            (941.0, 24.0, -0.90),
            (1099.0, 28.7, -0.79),
            (1174.0, 29.8, 0.57),
            (1341.0, 27.8, 0.55),
            (1515.0, 27.8, -0.78),
            (1684.0, 23.6, 0.91),
            (1906.0, 24.2, -0.74),
            (2156.0, 17.2, 0.50),
            (2453.0, 16.8, 0.38),
            (2609.0, 17.5, -0.62),
            (3000.0, 16.1, 0.37),
            (3368.0, 18.3, 0.52),
            (3656.0, 21.3, 0.45),
            (4002.0, 15.5, 0.37),
            (4816.0, 18.0, -0.20),
            (5122.0, 17.6, 0.27),
        ],
    },
    // The first five lie in the ranges that strad3d.org/st_4.html gives for A0,
    // CBR, B1-, A1 and B1+. The hill at 2 to 3 kHz and the Q of 25 to 50 are
    // typical values from search extracts (Jansson, Woodhouse; Gough 2016). The
    // other places and all levels are made up.
    Model {
        low: 190.0,
        direct: 0.5,
        modes: &[
            (280.0, 28.0, 2.60),
            (400.0, 32.0, 1.00),
            (455.0, 36.0, 2.40),
            (470.0, 34.0, -0.50),
            (545.0, 38.0, 3.00),
            (694.0, 32.9, -0.36),
            (770.0, 25.5, 0.61),
            (836.0, 25.7, 0.57),
            (912.0, 28.3, -0.61),
            (994.0, 27.9, 0.61),
            (1127.0, 28.5, 0.37),
            (1251.0, 29.6, -0.59),
            (1352.0, 28.3, 0.58),
            (1498.0, 22.7, -0.87),
            (1772.0, 20.4, 1.60),
            (1917.0, 25.0, -1.60),
            (2064.0, 26.0, -1.62),
            (2319.0, 21.5, -3.17),
            (2667.0, 20.6, 3.03),
            (2939.0, 22.0, -3.07),
            (3245.0, 24.6, -2.12),
            (3486.0, 22.7, 1.04),
            (3889.0, 21.3, -1.26),
            (4364.0, 18.3, 0.71),
            (4636.0, 18.7, -0.40),
            (5314.0, 16.9, -0.17),
            (5775.0, 14.3, 0.15),
            (6672.0, 18.3, 0.21),
        ],
    },
    // Computed: a box of 48 x 30 x 30 cm with a front of 3 mm plywood, held at
    // its edges, and a hole of 12 cm.
    Model {
        low: 45.0,
        direct: 0.4,
        modes: &[
            (77.0, 14.0, 3.50),
            (87.0, 12.0, 2.50),
            (142.0, 14.0, 0.64),
            (244.0, 14.0, 0.64),
            (251.0, 14.0, -2.02),
            (309.0, 14.0, -0.45),
            (357.0, 20.0, 0.60),
            (403.0, 14.0, -0.45),
            (418.0, 14.0, -0.37),
            (522.0, 14.0, -2.02),
            (570.0, 14.0, 0.32),
            (572.0, 20.0, 0.50),
            (587.0, 14.0, -0.37),
            (598.0, 14.0, 1.57),
            (674.0, 20.0, 0.40),
            (696.0, 14.0, 1.17),
            (765.0, 14.0, 0.28),
            (837.0, 14.0, 0.37),
            (848.0, 14.0, 0.26),
            (911.0, 14.0, -0.45),
            (976.0, 14.0, 0.32),
            (1004.0, 14.0, -0.26),
            (1043.0, 14.0, -0.90),
            (1085.0, 14.0, 0.26),
            (1120.0, 14.0, -1.32),
            (1237.0, 14.0, -0.23),
        ],
    },
];

/// Open strings, as MIDI notes.
const TUNINGS: [&[f64]; 3] = [
    &[40.0, 45.0, 50.0, 55.0, 59.0, 64.0],
    &[38.0, 45.0, 50.0, 54.0, 57.0, 62.0],
    &[55.0, 62.0, 69.0, 76.0],
];

/// How long an open string rings, to -60 dB.
const RING_S: f64 = 4.0;
/// The corner of the tilt.
const TILT_HZ: f64 = 1000.0;

/// Modes under this stay in the middle, whatever the spread.
const CENTRED_HZ: f64 = 250.0;

/// How much longer and louder the modes ring than in the table.
fn ringing(resonance: f64) -> (f64, f64) {
    let x = 2.0 * resonance - 1.0;
    (3f64.powf(x), 2f64.powf(x))
}

/// The gains under and over the corner of the tilt.
fn tilt(brightness: f64) -> (f64, f64) {
    let up = db(18.0 * (brightness - 0.5));
    (1.0 / up, up)
}

/// Steps of `resonance` and `brightness` in [`Levels`].
const GRID: usize = 8;

/// For pink noise from 60 Hz to 8 kHz, the gain that keeps the level, and how
/// alike the body then is to its input.
type Levels = [[(f64, f64); GRID + 1]; GRID + 1];

fn levels(model: usize) -> &'static Levels {
    static ALL: [OnceLock<Levels>; MODELS.len()] = [const { OnceLock::new() }; MODELS.len()];
    ALL[model].get_or_init(|| {
        const POINTS: usize = 1000;
        let m = &MODELS[model];
        let mut out = [[(1.0, 1.0); GRID + 1]; GRID + 1];
        for (i, row) in out.iter_mut().enumerate() {
            let (longer, louder) = ringing(i as f64 / GRID as f64);
            let mut sums = [(0.0, 0.0); GRID + 1];
            for k in 0..POINTS {
                let f = 60.0 * (8000.0f64 / 60.0).powf((k as f64 + 0.5) / POINTS as f64);
                let u = f / m.low;
                let n = u * u / ((1.0 - u * u).powi(2) + 2.0 * u * u);
                let (mut re, mut im) = (m.direct * n * (u * u - 1.0), m.direct * n * SQRT_2 * u);
                for &(hz, q, gain) in m.modes {
                    let r = f / hz;
                    let (b, d) = (r / (q * longer), 1.0 - r * r);
                    let g = gain * louder * b / (d * d + b * b);
                    re += g * b;
                    im += g * d;
                }
                let v = f / TILT_HZ;
                let (lp_re, lp_im) = (1.0 / (1.0 + v * v), -v / (1.0 + v * v));
                for (j, sum) in sums.iter_mut().enumerate() {
                    let (under, over) = tilt(j as f64 / GRID as f64);
                    let (a, b) = (over + (under - over) * lp_re, (under - over) * lp_im);
                    let (x, y) = (re * a - im * b, re * b + im * a);
                    sum.0 += x * x + y * y;
                    sum.1 += x;
                }
            }
            for (to, (power, along)) in row.iter_mut().zip(sums) {
                let gain = (POINTS as f64 / power).sqrt();
                *to = (gain, along / POINTS as f64 * gain);
            }
        }
        out
    })
}

fn level_at(t: &Levels, resonance: f64, brightness: f64) -> (f64, f64) {
    let place = |x: f64| {
        let x = x.clamp(0.0, 1.0) * GRID as f64;
        let i = (x as usize).min(GRID - 1);
        (i, x - i as f64)
    };
    let ((i, a), (j, b)) = (place(resonance), place(brightness));
    let mix = |p: (f64, f64), q: (f64, f64), t: f64| (p.0 + (q.0 - p.0) * t, p.1 + (q.1 - p.1) * t);
    mix(
        mix(t[i][j], t[i][j + 1], b),
        mix(t[i + 1][j], t[i + 1][j + 1], b),
        a,
    )
}

/// Modes that are computed side by side.
const LANES: usize = 4;
type Lanes = [f64; LANES];

/// The coefficients of four modes: band-passes as in [`Svf`].
#[derive(Clone, Copy, Default)]
struct Tuned {
    g: Lanes,
    a: Lanes,
    /// The level in each channel of the output.
    to: [Lanes; 2],
}

#[derive(Clone, Copy, Default)]
struct State {
    s1: Lanes,
    s2: Lanes,
}

impl State {
    /// Adds the four to the wet sound: to both channels, or to `side` alone.
    #[inline]
    fn run<const BOTH: bool>(&mut self, t: &Tuned, side: usize, x: &[f64], wet: &mut Wet) {
        let State { mut s1, mut s2 } = *self;
        for (i, x) in x.iter().enumerate() {
            let mut v = [0.0; LANES];
            for k in 0..LANES {
                v[k] = t.a[k] * (s1[k] + t.g[k] * (x - s2[k]));
                let low = s2[k] + t.g[k] * v[k];
                s1[k] = 2.0 * v[k] - s1[k];
                s2[k] = 2.0 * low - s2[k];
            }
            let sum = |to: &Lanes| (v[0] * to[0] + v[1] * to[1]) + (v[2] * to[2] + v[3] * to[3]);
            wet[side][i] += sum(&t.to[side]);
            if BOTH {
                wet[1][i] += sum(&t.to[1]);
            }
        }
        self.s1 = s1.map(rest);
        self.s2 = s2.map(rest);
    }

    fn rests(&self) -> bool {
        self.s1.iter().chain(&self.s2).all(|s| *s == 0.0)
    }
}

/// What the box gives in a few samples, for each channel.
type Wet = [[f64; HOLD]; 2];

/// An open string that nobody plays.
struct Open {
    line: Delay,
    delay: f64,
    loop_a: f64,
    gain: f64,
    lp: f64,
}

impl Open {
    fn new(hz: f64, rate: f64) -> Self {
        let w = TAU * hz / rate;
        let loop_a = 1.0 - (-(w * 80.0).min(TAU * 0.45)).exp();
        let b = 1.0 - loop_a;
        let (s, c) = w.sin_cos();
        let mag = loop_a / ((1.0 - b * c).powi(2) + (b * s).powi(2)).sqrt();
        let late = (b * s).atan2(1.0 - b * c) / w;
        Open {
            line: Delay::new((rate / hz) as usize + 2),
            delay: rate / hz - late,
            loop_a,
            gain: (10f64.powf(-3.0 / (hz * RING_S)) / mag).min(0.999_995),
            lp: 0.0,
        }
    }

    /// One sample. At its own pitch it comes to the level of the input, and
    /// it is never louder.
    #[inline]
    fn tick(&mut self, x: f64) -> f64 {
        let back = self.line.read(self.delay - 1.0);
        self.lp += self.loop_a * (back - self.lp);
        let y = x * (1.0 - self.gain) + self.lp * self.gain;
        self.line.push(y);
        y
    }
}

/// The open strings together. They hear the note and not each other.
struct Strings {
    all: Vec<Open>,
    dc: OnePole,
    dc_a: f64,
    /// Samples in a row in which nothing stirred, and how many it takes until
    /// every line is empty.
    still: usize,
    empty: usize,
}

impl Strings {
    fn new(notes: &[f64], rate: f64) -> Self {
        let all: Vec<Open> = notes.iter().map(|n| Open::new(midi_hz(*n), rate)).collect();
        let empty = all.iter().map(|s| s.delay as usize + 4).max().unwrap_or(0);
        Strings {
            all,
            dc: OnePole::default(),
            dc_a: OnePole::coef(30.0, rate),
            still: empty,
            empty,
        }
    }

    #[inline]
    fn tick(&mut self, x: f64) -> f64 {
        const STILL: f64 = 1e-12;
        let x = x - self.dc.lp(x, self.dc_a);
        if self.still >= self.empty && x.abs() < STILL {
            return 0.0;
        }
        let (mut y, mut stirs) = (0.0, x.abs() >= STILL);
        for s in &mut self.all {
            let v = s.tick(x);
            stirs |= v.abs() >= STILL;
            y += v;
        }
        self.still = if stirs { 0 } else { self.still + 1 };
        if self.still >= self.empty {
            for s in &mut self.all {
                s.lp = 0.0;
                s.line.clear();
            }
        }
        y
    }
}

struct Body {
    model: &'static Model,
    levels: &'static Levels,
    rate: f64,
    p: [usize; 5],
    spread: f64,
    tuned: Vec<Tuned>,
    low: f64,
    /// The size and the resonance that `tuned` is for.
    tuned_to: Option<[f64; 2]>,
    /// For each channel of the input.
    modes: Vec<(Vec<State>, Svf)>,
    tilt: [OnePole; 2],
    tilt_a: f64,
    strings: Option<Strings>,
    channels: usize,
}

impl Body {
    fn tune(&mut self, size: f64, resonance: f64) {
        let (longer, louder) = ringing(resonance);
        self.low = prewarp(self.model.low / size, self.rate);
        let centred = self.model.modes.partition_point(|m| m.0 < CENTRED_HZ);
        for (k, &(hz, q, gain)) in self.model.modes.iter().enumerate() {
            let hz = hz / size;
            let g = prewarp(hz, self.rate);
            let damp = 1.0 / (q * longer);
            // Those too high for the rate leave before it folds them.
            let fits = ((0.45 - hz / self.rate) * 20.0).clamp(0.0, 1.0);
            let gain = gain * louder * damp * fits;
            // Right, left, left, right: so the sides stay about even.
            let side = match k.checked_sub(centred) {
                None => 0.0,
                Some(k) if matches!(k % 4, 0 | 3) => self.spread,
                Some(_) => -self.spread,
            };
            let (t, k) = (&mut self.tuned[k / LANES], k % LANES);
            t.g[k] = g;
            t.a[k] = 1.0 / (1.0 + g * (g + damp));
            t.to[0][k] = gain * (1.0 - side);
            t.to[1][k] = gain * (1.0 + side);
        }
    }
}

impl Module for Body {
    fn restart(&mut self, _: u64, _: f64) -> bool {
        for (modes, filter) in &mut self.modes {
            modes.fill(State::default());
            *filter = Svf::default();
        }
        self.tilt = Default::default();
        if let Some(strings) = &mut self.strings {
            strings.dc = OnePole::default();
            strings.still = strings.empty;
            for s in &mut strings.all {
                s.line.clear();
                s.lp = 0.0;
            }
        }
        true
    }

    fn run(&mut self, io: &mut Io) {
        let both = self.modes.len() < self.channels;
        let mut i = 0;
        while i < io.n {
            let end = (i + HOLD).min(io.n);
            let [size, resonance, brightness, strings, mix] =
                self.p.map(|p| io.params[p].at(end - 1));
            if self.tuned_to != Some([size, resonance]) {
                self.tune(size, resonance);
                self.tuned_to = Some([size, resonance]);
            }
            let (gain, alike) = level_at(self.levels, resonance, brightness);
            let (under, over) = tilt(brightness);
            let dry = 1.0 - mix;
            let even = 1.0 / (dry * dry + mix * mix + 2.0 * dry * mix * alike).sqrt();
            let n = end - i;

            let mut rung = [0.0; HOLD];
            if let Some(s) = &mut self.strings {
                for (j, rung) in rung[..n].iter_mut().enumerate() {
                    let x = (0..self.modes.len()).map(|c| io.ports[0].ch(c)[i + j]);
                    *rung = strings * s.tick(x.sum::<f64>() / self.modes.len() as f64);
                }
            }
            let mut wet: Wet = [[0.0; HOLD]; 2];
            for (c, (modes, low)) in self.modes.iter_mut().enumerate() {
                let mut x = rung;
                for (x, input) in x.iter_mut().zip(&io.ports[0].ch(c)[i..end]) {
                    *x += input;
                }
                let x = &x[..n];
                let silent = x.iter().all(|x| *x == 0.0);
                for (s, t) in modes.iter_mut().zip(&self.tuned) {
                    if silent && s.rests() {
                    } else if both {
                        s.run::<true>(t, c, x, &mut wet);
                    } else {
                        s.run::<false>(t, c, x, &mut wet);
                    }
                }
                for (j, x) in x.iter().enumerate() {
                    let on = self.model.direct * low.tick(*x, self.low, SQRT_2).2;
                    wet[c][j] += on;
                    if both {
                        wet[1][j] += on;
                    }
                }
            }
            for c in 0..self.channels {
                let x = io.ports[0].ch(if both { 0 } else { c });
                let y = io.out.ch_mut(c);
                for j in 0..n {
                    let w = wet[c][j];
                    let lows = self.tilt[c].lp(w, self.tilt_a);
                    let w = over * w + (under - over) * lows;
                    y[i + j] = even * (dry * x[i + j] + mix * gain * w);
                }
            }
            i = end;
        }
    }
}

/// How long the slowest mode rings, or an open string.
fn ring(r: &Reach) -> f64 {
    let longer = ringing(r.bounds("resonance").1).0 * r.bounds("size").1;
    let slowest = MODELS[r.choice("model")]
        .modes
        .iter()
        .map(|(hz, q, _)| SIXTY_DB * q * longer / (PI * hz))
        .fold(0.0, f64::max);
    if r.bounds("strings").1 > 0.0 {
        slowest + RING_S
    } else {
        slowest
    }
}

pub(super) fn buffers(r: &Reach) -> f64 {
    if r.bounds("strings").1 <= 0.0 {
        return 0.0;
    }
    TUNINGS[r.choice("tuning")]
        .iter()
        .map(|n| Delay::memory((r.rate / midi_hz(*n)) as usize + 2))
        .sum()
}

pub(super) fn body() -> ModuleDef {
    ModuleDef {
        id: "body",
        group: "filter",
        scope: Scope::Both,
        summary: "the wooden box of an instrument: the modes of its plates and its air, and open strings that ring along",
        inputs: vec![PortDef::audio("in", "the string, or what else drives the box")],
        params: vec![
            ParamDef::choice(
                "model",
                &["guitar", "classical", "violin", "drum_box"],
                "guitar",
                "the box: `guitar` is fitted to one recorded steel-string guitar up to 3.4 kHz; `classical` and `violin` have their lowest modes at typical places and made-up ones above; `drum_box`, with a plywood front, is computed",
            ),
            ParamDef::log(
                "size",
                (0.5, 2.0),
                1.0,
                "",
                "how large the box is; at 2 all its modes are an octave lower",
            ),
            ParamDef::linear(
                "resonance",
                (0.0, 1.0),
                0.5,
                "",
                "how strong the modes are and how long they ring; 0.5 is the model as it stands",
            ),
            ParamDef::linear(
                "brightness",
                (0.0, 1.0),
                0.5,
                "",
                "tilts what the box radiates around 1 kHz, by up to 9 dB each way; 0.5 is flat",
            ),
            ParamDef::linear(
                "strings",
                (0.0, 1.0),
                0.0,
                "",
                "the level of open strings that ring along; for one set of strings put the node in shared_nodes",
            ),
            ParamDef::choice(
                "tuning",
                &["guitar", "open_d", "violin"],
                "guitar",
                "the open strings: E2 A2 D3 G3 B3 E4, D2 A2 D3 F#3 A3 D4, or G3 D4 A4 E5",
            ),
            ParamDef::linear(
                "spread",
                (0.0, 1.0),
                0.0,
                "",
                "pans the modes over 250 Hz apart; above 0 the output is stereo",
            )
            .fixed(),
            ParamDef::linear(
                "mix",
                (0.0, 1.0),
                1.0,
                "",
                "0 is the input, 1 the box; the level stays about the same",
            ),
        ],
        channels: |r| {
            if r.bounds("spread").1 > 0.0 {
                2
            } else {
                like_input(r)
            }
        },
        ends: Ends::After(ring),
        settles: ring,
        cost: |r| {
            let mut ns = 75.0 * like_input(r) as f64;
            if r.moves("size") || r.moves("resonance") {
                ns += 115.0;
            }
            if r.bounds("strings").1 > 0.0 {
                ns += 80.0;
            }
            ns
        },
        make: |s| {
            let model = &MODELS[s.choice("model")];
            let inputs = s.inputs[0].max(1);
            let quads = model.modes.len().div_ceil(LANES);
            let p = ["size", "resonance", "brightness", "strings", "mix"];
            Box::new(Body {
                model,
                levels: levels(s.choice("model")),
                rate: s.rate,
                p: p.map(|p| s.param(p)),
                spread: s.number("spread"),
                tuned: vec![Tuned::default(); quads],
                low: 0.0,
                tuned_to: None,
                modes: vec![(vec![State::default(); quads], Svf::default()); inputs],
                tilt: Default::default(),
                tilt_a: OnePole::coef(TILT_HZ, s.rate),
                strings: (s.highest("strings") > 0.0)
                    .then(|| Strings::new(TUNINGS[s.choice("tuning")], s.rate)),
                channels: s.channels,
            })
        },
        ..ModuleDef::blank()
    }
}
