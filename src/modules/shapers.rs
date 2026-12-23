use super::like_input;
use crate::dsp::{db, OnePole, Oversampler};
use crate::registry::*;
use std::f64::consts::{FRAC_PI_2, LN_2};

struct Drive {
    shape: usize,
    drive: usize,
    bias: usize,
    mix: usize,
    rate: f64,
    s: Vec<Side>,
    channels: usize,
}

/// What one channel remembers.
#[derive(Clone)]
struct Side {
    over: Oversampler,
    wave: Smooth,
    rest: Smooth,
    dc: OnePole,
}

/// The shape at `x`, about 1 at its highest.
#[inline]
fn shape(kind: usize, x: f64) -> f64 {
    match kind {
        0 => x.tanh(),
        1 => {
            // The two halves bend differently: even harmonics.
            if x > 0.0 {
                1.0 - (-x).exp()
            } else {
                (x * 0.6).tanh()
            }
        }
        2 => x.clamp(-1.5, 1.5) - x.clamp(-1.5, 1.5).powi(3) * 4.0 / 27.0,
        _ => (x * FRAC_PI_2).sin(),
    }
}

/// The integral of `shape`, from any constant.
#[inline]
fn integral(kind: usize, x: f64) -> f64 {
    let ln_2cosh = |x: f64| x.abs() + (-2.0 * x.abs()).exp().ln_1p();
    match kind {
        0 => ln_2cosh(x),
        1 => {
            if x > 0.0 {
                x + (-x).exp()
            } else {
                (ln_2cosh(x * 0.6) - LN_2) / 0.6 + 1.0
            }
        }
        2 => {
            let a = x.abs();
            if a < 1.5 {
                a * a / 2.0 - a.powi(4) / 27.0
            } else {
                a - 0.5625
            }
        }
        _ => -(x * FRAC_PI_2).cos() / FRAC_PI_2,
    }
}

/// A shape read as its mean between two samples, which makes far fewer
/// partials over the rate than its value at each (first-order antiderivative
/// anti-aliasing).
#[derive(Clone, Copy)]
struct Smooth {
    x: f64,
    f: f64,
}

impl Smooth {
    fn new(kind: usize, x: f64) -> Self {
        Smooth {
            x,
            f: integral(kind, x),
        }
    }

    #[inline]
    fn next(&mut self, kind: usize, x: f64) -> f64 {
        let last = std::mem::replace(self, Smooth::new(kind, x));
        let step = x - last.x;
        if step.abs() < 1e-5 {
            shape(kind, 0.5 * (x + last.x))
        } else {
            (self.f - last.f) / step
        }
    }
}

impl Module for Drive {
    fn run(&mut self, io: &mut Io) {
        let kind = self.shape;
        let d = &io.params[self.drive];
        let bias = io.params[self.bias].at(0);
        let dc = OnePole::coef(8.0, self.rate * Oversampler::factor(self.rate) as f64);
        let of = |i: usize| {
            let k = db(d.at(i));
            // A sine at half scale keeps about its level.
            let down = if kind == 3 {
                1.0 / (FRAC_PI_2 * k).min(2.0)
            } else {
                0.5 / shape(kind, 0.5 * k).max(1e-6)
            };
            (k, down)
        };
        for c in 0..self.channels {
            let s = &mut self.s[c];
            let (mut k, mut down) = of(0);
            for i in 0..io.n {
                if d.moving() {
                    (k, down) = of(i);
                }
                let m = io.params[self.mix].at(i);
                let x = io.ports[0].ch(c)[i];
                io.out.ch_mut(c)[i] = s.over.run(x, |x| {
                    // Silence stays silence, whatever the bias.
                    let rest = s.rest.next(kind, bias);
                    let mut y = (s.wave.next(kind, k * x + bias) - rest) * down;
                    if bias != 0.0 || kind == 1 {
                        y -= s.dc.lp(y, dc);
                    }
                    // The clean part takes the same way, so the two stay in phase.
                    x + (y - x) * m
                });
            }
        }
    }
}

pub(super) fn drive() -> ModuleDef {
    ModuleDef {
        id: "drive",
        group: "colour",
        scope: Scope::Both,
        summary: "distortion: warm, uneven, hard, or a wavefolder; the level is held about even",
        inputs: vec![PortDef::audio("in", "what is distorted")],
        params: vec![
            ParamDef::choice("shape", &["tanh", "uneven", "hard", "fold"], "tanh", "tanh is warm; uneven adds even harmonics; hard clips; fold turns peaks back, metallic and moving"),
            ParamDef::linear("drive_db", (0.0, 48.0), 6.0, "dB", "how hard it is pushed; on fold, how many folds"),
            ParamDef::linear("bias", (-1.0, 1.0), 0.0, "", "pushes the wave to one side for more even harmonics"),
            ParamDef::linear("mix", (0.0, 1.0), 1.0, "", "clean to distorted; use it rather than a dry path beside the node, which the highs would cancel against"),
        ],
        channels: like_input,
        ends: Ends::After(|_| 0.0),
        settles: |_| 0.1,
        cost: |r| 10.0 + (40 * Oversampler::factor(r.rate) * like_input(r)) as f64,
        make: |s| {
            let kind = s.choice("shape");
            let side = Side {
                over: Oversampler::new(s.rate),
                wave: Smooth::new(kind, 0.0),
                rest: Smooth::new(kind, 0.0),
                dc: OnePole::default(),
            };
            Box::new(Drive {
                shape: kind,
                drive: s.param("drive_db"),
                bias: s.param("bias"),
                mix: s.param("mix"),
                rate: s.rate,
                s: vec![side; s.channels],
                channels: s.channels,
            })
        },
        ..ModuleDef::blank()
    }
}

struct Ring {
    mix: usize,
    channels: usize,
}

impl Module for Ring {
    fn run(&mut self, io: &mut Io) {
        for c in 0..self.channels {
            for i in 0..io.n {
                let x = io.ports[0].ch(c)[i];
                let y = x * io.ports[1].l[i];
                io.out.ch_mut(c)[i] = x + (y - x) * io.params[self.mix].at(i);
            }
        }
    }
}

pub(super) fn ring() -> ModuleDef {
    ModuleDef {
        id: "ring",
        group: "colour",
        scope: Scope::Voice,
        summary: "one sound times another: metal, bells, tremolo",
        inputs: vec![
            PortDef::audio("in", "the sound"),
            PortDef::audio("by", "what it is multiplied by, usually an osc").one_channel(),
        ],
        params: vec![ParamDef::linear(
            "mix",
            (0.0, 1.0),
            1.0,
            "",
            "clean to multiplied",
        )],
        channels: like_input,
        ends: Ends::After(|_| 0.0),
        cost: |_| 5.0,
        make: |s| {
            Box::new(Ring {
                mix: s.param("mix"),
                channels: s.channels,
            })
        },
        ..ModuleDef::blank()
    }
}
