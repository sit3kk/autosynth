//! The phaser.

use crate::dsp::{prewarp, rest};
use crate::registry::*;
use std::f64::consts::{PI, TAU};

/// Samples between two sets of coefficients; between them they are lines.
const STEP: usize = 4;
/// Pairs of all-passes, the most there are.
const PAIRS: usize = 6;
/// The range the sweep is held to, in Hz.
const CENTER: (f64, f64) = (20.0, 20_000.0);

/// `N` equal first-order all-passes `A` with feedback `f` round them, mixed
/// half and half with what goes in, at a level where no tone is louder than
/// the input: `(1 - f) / 2 * (1 + A) / (1 - f A)`.
///
/// That is `1 / (1 + q Z)` with `q = (1 + f) / (1 - f)` and
/// `Z = (1 - A) / (1 + A) = j tan(N atan(w))`, `w` against the corner: a sum of
/// `N / 2` lossless resonators `c s / (s^2 + w^2)`, one at each notch
/// `w = tan(pi (2k + 1) / 2N)`, with `c = 2 (1 + w^2) / N`. In this form each
/// notch is warped by itself, so all are in place at any rate, and nothing can
/// add energy, however the parameters move.
#[derive(Clone, Copy, Default)]
struct Shape {
    /// The warped notch and the coupling of each resonator.
    notch: [f64; PAIRS],
    couple: [f64; PAIRS],
}

/// The notches against the corner, and `c / w^2` for each.
fn notches(pairs: usize) -> [(f64, f64); PAIRS] {
    std::array::from_fn(|k| {
        let w = (PI * (2 * k + 1) as f64 / (4 * pairs) as f64).tan();
        (w, (1.0 + w * w) / (pairs as f64 * w * w))
    })
}

#[derive(Clone, Copy, Default)]
struct Side {
    now: Option<Shape>,
    a: [f64; PAIRS],
    b: [f64; PAIRS],
}

impl Side {
    #[inline]
    fn tick(&mut self, x: f64, s: &Shape, pairs: usize) -> f64 {
        let (mut open, mut load) = (0.0, 1.0);
        let mut d = [0.0; PAIRS];
        for k in 0..pairs {
            d[k] = 1.0 / (1.0 + s.notch[k] * s.notch[k]);
            open += s.couple[k] * (self.a[k] - s.notch[k] * self.b[k]) * d[k];
            load += s.couple[k] * s.couple[k] * d[k];
        }
        let y = (x - open) / load;
        for k in 0..pairs {
            let a = (self.a[k] - s.notch[k] * self.b[k] + s.couple[k] * y) * d[k];
            let b = self.b[k] + s.notch[k] * a;
            self.a[k] = rest(2.0 * a - self.a[k]);
            self.b[k] = rest(2.0 * b - self.b[k]);
        }
        y
    }
}

struct Phaser {
    p: [usize; 5],
    pairs: usize,
    notches: [(f64, f64); PAIRS],
    sides: [Side; 2],
    channels: usize,
    stereo_in: bool,
    spread: f64,
    /// Cycles a sample when the rate does not move.
    step: Option<f64>,
    turns: Option<Turns>,
    phase: f64,
    rate: f64,
}

impl Phaser {
    fn shape(&self, io: &Io, i: usize, phase: f64) -> Shape {
        let [_, center, depth, feedback, _] = self.p.map(|p| io.params[p].at(i));
        // At rest it stands at the centre, on both sides.
        let sweep = if self.step == Some(0.0) {
            0.0
        } else {
            depth * (TAU * phase).sin()
        };
        let hz = (center * sweep.exp2()).clamp(CENTER.0, CENTER.1);
        let q = (1.0 + feedback) / (1.0 - feedback);
        let mut s = Shape::default();
        for (k, (w, c)) in self.notches.iter().enumerate().take(self.pairs) {
            // A notch over the band waits at its edge.
            s.notch[k] = prewarp(hz * w, self.rate);
            s.couple[k] = s.notch[k] * (q * c * self.rate / (PI * hz)).sqrt();
        }
        s
    }
}

impl Module for Phaser {
    fn restart(&mut self, _: u64, phase: f64) -> bool {
        self.phase = phase;
        self.sides = Default::default();
        true
    }

    fn run(&mut self, io: &mut Io) {
        let [hz, .., mix] = self.p;
        if let Some(s) = self.step {
            self.phase = (io.frame as f64 * s).rem_euclid(1.0);
        }
        let mut i = 0;
        while i < io.n {
            let end = (i + STEP).min(io.n);
            let mut phase = [0.0; 2];
            for j in i..end {
                if let Some(p) = self.turns.as_ref().and_then(|t| t.phase(io, j)) {
                    self.phase = p;
                }
                if j == i {
                    phase[0] = self.phase;
                }
                phase[1] = self.phase;
                self.phase += self.step.unwrap_or(io.params[hz].at(j) / self.rate);
            }
            for ch in 0..self.channels {
                let off = ch as f64 * self.spread;
                let to = self.shape(io, end - 1, phase[1] + off);
                let from = match self.sides[ch].now {
                    Some(s) => s,
                    None => self.shape(io, i, phase[0] + off),
                };
                let side = &mut self.sides[ch];
                let x = io.ports[0].ch(if self.stereo_in { ch } else { 0 });
                let out = io.out.ch_mut(ch);
                for j in i..end {
                    let t = (j - i + 1) as f64 / (end - i) as f64;
                    let line = |a: f64, b: f64| a + (b - a) * t;
                    let s = Shape {
                        notch: std::array::from_fn(|k| line(from.notch[k], to.notch[k])),
                        couple: std::array::from_fn(|k| line(from.couple[k], to.couple[k])),
                    };
                    let y = side.tick(x[j], &s, self.pairs);
                    out[j] = x[j] + (y - x[j]) * io.params[mix].at(j);
                }
                side.now = Some(to);
            }
            i = end;
        }
    }
}

fn channels(r: &Reach) -> usize {
    if r.bounds("spread").1 > 0.0 {
        2
    } else {
        super::like_input(r)
    }
}

fn pairs(option: usize) -> usize {
    option + 2
}

/// How long it rings: until 60 dB down. The slowest part is the lowest peak,
/// at 0 Hz, where a round through the chain takes longest.
fn ring(r: &Reach) -> f64 {
    let depth = if r.bounds("rate_hz").1 > 0.0 {
        r.bounds("depth_oct").1
    } else {
        0.0
    };
    let low = r.bounds("center_hz").0 * (-depth).exp2();
    let f = r.bounds("feedback").1;
    let n = 2.0 * pairs(r.choice("stages")) as f64;
    // The pole where the chain comes back as strong as it left.
    let pole = 1.0 - 2.0 / (1.0 + f.max(1e-6).powf(-1.0 / n));
    let pole = if f > 0.0 { pole } else { 1.0 };
    // Without feedback all the poles fall together, which takes longer.
    (6.91 / pole + n) / (TAU * low.max(CENTER.0))
}

pub(super) fn phaser() -> ModuleDef {
    ModuleDef {
        id: "phaser",
        group: "space",
        scope: Scope::Both,
        summary: "notches that sweep through the sound, with peaks between them",
        inputs: vec![PortDef::audio("in", "what is phased")],
        params: vec![
            ParamDef::choice(
                "stages",
                &["4", "6", "8", "10", "12"],
                "4",
                "all-passes in the chain; every two make a notch",
            ),
            ParamDef::linear(
                "rate_hz",
                (0.0, 10.0),
                0.3,
                "Hz",
                "speed of the sweep; in a loop, the nearest that fits it; 0 stands still at `center_hz`, for an envelope or `lfo` to move; one that moves to 0 stops the sweep where it is",
            ),
            ParamDef::log(
                "center_hz",
                (20.0, 20000.0),
                800.0,
                "Hz",
                "the middle of the notches and of the sweep",
            ),
            ParamDef::linear(
                "depth_oct",
                (0.0, 4.0),
                1.5,
                "octaves",
                "how far it sweeps up and down",
            ),
            ParamDef::linear(
                "feedback",
                (0.0, 0.95),
                0.3,
                "",
                "how sharp the peaks between the notches are; what lies between gets quieter",
            ),
            ParamDef::linear(
                "spread",
                (0.0, 0.5),
                0.0,
                "cycles",
                "how far the sweep of the right side is ahead; above 0 the output is stereo",
            )
            .fixed(),
            ParamDef::linear("mix", (0.0, 1.0), 1.0, "", "clean to phased"),
        ],
        channels,
        ends: Ends::After(ring),
        settles: |r| 1.2 * ring(r) + 0.05,
        turns: |_| Some("rate_hz"),
        cost: |r| (channels(r) * (28 + 6 * pairs(r.choice("stages")))) as f64,
        make: |s| {
            let hz = s.number("rate_hz");
            let pairs = pairs(s.choice("stages"));
            Box::new(Phaser {
                p: ["rate_hz", "center_hz", "depth_oct", "feedback", "mix"].map(|p| s.param(p)),
                pairs,
                notches: notches(pairs),
                sides: Default::default(),
                channels: s.channels,
                stereo_in: s.inputs[0] == 2,
                spread: s.number("spread"),
                step: (!s.moves("rate_hz")).then(|| match s.loop_frames {
                    Some(l) if hz > 0.0 => (hz * l / s.rate).round().max(1.0) / l,
                    _ => hz / s.rate,
                }),
                turns: s.turns.cloned(),
                phase: 0.0,
                rate: s.rate,
            })
        },
        ..ModuleDef::blank()
    }
}
