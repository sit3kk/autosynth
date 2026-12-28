//! A Sallen-Key filter with a clipper in its loop.
//!
//! The two-pole circuit of T. Stinchcombe, "A Study of the Korg MS10 & MS20
//! Filters" (2006), sections 2.2, 5 and 7: resistors 1:3 and capacitors 3:1,
//! an amplifier with diodes that feeds the first capacitor and is the output,
//! and a high-pass made by feeding the second one, so 6 dB an octave. The
//! transistors are taken as plain resistors, and the diodes as a smooth curve
//! that closes: the 1/58 of its gain that the amplifier keeps is left out.

use super::filters::{lowest, sweep_cost, tracked, Sweep, HOLD, SIXTY_DB};
use super::like_input;
use crate::dsp::{bend, db, prewarp, rest, OnePole, Oversampler};
use crate::registry::*;
use std::f64::consts::TAU;

/// How far the second stage loads the first.
const LOAD: f64 = 1.0 / 3.0;
/// The damping without feedback: as much feedback makes it sing.
const DAMPING: f64 = 2.0 + LOAD;

/// The feedback at a resonance of 1, against the one it sings from.
const MOST: f64 = 1.0375;
/// Where the output of `highpass` is coupled, in Hz.
const COUPLED: f64 = 8.0;

/// The amplifier, its gain taken as 1.
fn clip(v: f64) -> f64 {
    v * bend(v)
}

/// The feedback for a resonance.
fn feedback(resonance: f64) -> f64 {
    MOST * DAMPING * resonance
}

#[derive(Clone, Copy, Default)]
struct Circuit {
    /// The voltage of the first capacitor.
    first: f64,
    /// The voltage at the amplifier's input.
    second: f64,
    /// The input a sample ago, before the drive.
    x: f64,
}

impl Circuit {
    /// Follows a change of the drive, so what is heard keeps its level.
    fn scale(&mut self, by: f64) {
        self.first *= by;
        self.second *= by;
    }

    /// One trapezoidal step; the clipper is taken as its mean over the step,
    /// which keeps aliases down and is not late in the loop. `g` is the
    /// prewarped corner, `k` the feedback, `up` the drive.
    #[inline]
    fn tick<const HIGH: bool>(&mut self, x: f64, up: f64, g: f64, k: f64) -> f64 {
        let last = std::mem::replace(&mut self.x, x);
        let (low, high) = if HIGH {
            (0.0, up * (x - last))
        } else {
            (up * (x + last), 0.0)
        };
        let v0 = self.second;
        let root0 = (1.0 + v0 * v0).sqrt();
        // Sums over both ends of the step: `v + v0 = a + b * mean(v)`.
        let n = 1.0 / (1.0 + g * (1.0 + LOAD));
        let still = n * (2.0 * self.first + g * low);
        let m = 1.0 / (1.0 + g - g * g * LOAD * n);
        let a = m * (2.0 * v0 + high + g * still);
        let b = m * g * n * 2.0 * k;
        let mut v = v0;
        let mut mean = 0.0;
        for _ in 0..8 {
            let root = (1.0 + v * v).sqrt();
            let sum = 1.0 / (root + root0);
            mean = (v + v0) * sum;
            let slope = (1.0 - mean * v / root) * sum;
            let step = (v + v0 - a - b * mean) / (1.0 - b * slope);
            v -= step;
            mean -= slope * step;
            // The error left is about the square of the step.
            if step.abs() <= 1e-4 {
                break;
            }
        }
        let first = still + n * g * (LOAD * (v + v0) - (1.0 + LOAD) * 2.0 * k * mean);
        self.first = rest(first - self.first);
        self.second = rest(v);
        mean
    }
}

struct SallenKey {
    p: [usize; 4],
    high: bool,
    rate: f64,
    s: Vec<(Oversampler, Circuit)>,
    up: f64,
    k: f64,
    /// Takes off the rest that `highpass` gives to a sound that is not
    /// symmetric.
    dc: Vec<OnePole>,
    sweep: Sweep,
}

impl Module for SallenKey {
    fn restart(&mut self, _: u64, _: f64) -> bool {
        self.sweep.clear(self.rate);
        for (over, state) in &mut self.s {
            over.clear();
            *state = Default::default();
        }
        self.up = 1.0;
        self.k = 0.0;
        self.dc.fill(OnePole::default());
        true
    }

    fn run(&mut self, io: &mut Io) {
        let [cutoff, resonance, drive, track] = self.p;
        let track = io.params[track].at(0);
        let rate = self.rate * Oversampler::factor(self.rate) as f64;
        let audio = io.params[cutoff].audio();
        let hold = if audio { 1 } else { HOLD };
        let couple = OnePole::coef(COUPLED, self.rate);
        let mut i = 0;
        while i < io.n {
            let end = (i + hold).min(io.n);
            let j = end - 1;
            let hz = tracked(io.params[cutoff].at(j), track, io.note.hz[j]).min(0.45 * self.rate);
            let g = if audio {
                self.sweep.run(hz, self.rate).map(|hz| prewarp(hz, rate))
            } else {
                [prewarp(hz, rate); Oversampler::MOST]
            };
            let k = feedback(io.params[resonance].at(j));
            if k != self.k {
                // The voltage between the resistors stays, so a jump of the
                // resonance is not one of the sound.
                for (_, s) in &mut self.s {
                    s.first -= (k - self.k) * clip(s.second);
                }
                self.k = k;
            }
            let up = db(io.params[drive].at(j));
            // A sine at half scale keeps about its level.
            let down = clip(0.5) / clip(0.5 * up);
            if up != self.up {
                for (_, s) in &mut self.s {
                    s.scale(up / self.up);
                }
                self.up = up;
            }
            for (ch, (over, s)) in self.s.iter_mut().enumerate() {
                let x = io.ports[0].ch(ch);
                let o = io.out.ch_mut(ch);
                for j in i..end {
                    let mut g = g.iter();
                    let mut next = || *g.next().expect("one for each sample");
                    o[j] = if self.high {
                        let y = down * over.run(x[j], |x| s.tick::<true>(x, up, next(), k));
                        y - self.dc[ch].lp(y, couple)
                    } else {
                        down * over.run(x[j], |x| s.tick::<false>(x, up, next(), k))
                    };
                }
            }
            i = end;
        }
    }
}

/// How long it rings: until 60 dB down; infinite when it can sing by itself.
fn ring(r: &Reach) -> f64 {
    let k = feedback(r.bounds("resonance").1);
    if k < DAMPING {
        // Two real poles until the feedback brings them together.
        let d = 0.5 * (DAMPING - k);
        let slowest = d - (d * d - 1.0).max(0.0).sqrt();
        let coupled = if r.choice("mode") == 1 {
            SIXTY_DB / (TAU * COUPLED)
        } else {
            0.0
        };
        SIXTY_DB / (slowest * TAU * lowest(r, "cutoff_hz")) + coupled
    } else {
        f64::INFINITY
    }
}

pub(super) fn sallen_key() -> ModuleDef {
    ModuleDef {
        id: "sallen_key",
        group: "filter",
        scope: Scope::Both,
        summary: "a 12 dB low-pass or 6 dB high-pass that clips after the corner, so a driven sound stays bright under a low corner, and a loud one has less resonance",
        inputs: vec![PortDef::audio("in", "what is filtered")],
        params: vec![
            ParamDef::choice(
                "mode",
                &["lowpass", "highpass"],
                "lowpass",
                "what passes; highpass falls by 6 dB an octave",
            ),
            ParamDef::log("cutoff_hz", (20.0, 20000.0), 1000.0, "Hz", "the corner").audio_rate(),
            ParamDef::linear(
                "resonance",
                (0.0, 1.0),
                0.5,
                "",
                "a peak at the corner, smaller under a loud sound; from about 0.97 it sings by itself",
            ),
            ParamDef::linear(
                "drive_db",
                (0.0, 36.0),
                0.0,
                "dB",
                "how hard the input is pushed into the clipping",
            ),
            ParamDef::linear(
                "key_track",
                (0.0, 1.0),
                0.0,
                "",
                "how far the corner follows the note, against C4",
            ),
        ],
        channels: like_input,
        ends: Ends::After(ring),
        settles: |r| Some(ring(r)).filter(|t| t.is_finite()).unwrap_or(0.0).max(0.3),
        cost: |r| 10.0 + (75 * Oversampler::factor(r.rate) * like_input(r)) as f64 + sweep_cost(r),
        make: |s| {
            Box::new(SallenKey {
                p: ["cutoff_hz", "resonance", "drive_db", "key_track"].map(|p| s.param(p)),
                high: s.choice("mode") == 1,
                rate: s.rate,
                s: vec![(Oversampler::new(s.rate), Circuit::default()); s.channels],
                up: 1.0,
                k: 0.0,
                dc: vec![OnePole::default(); s.channels],
                sweep: Sweep::default(),
            })
        },
        ..ModuleDef::blank()
    }
}
