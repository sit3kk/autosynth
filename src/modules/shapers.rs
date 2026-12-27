use super::like_input;
use crate::dsp::{db, rest as calm, OnePole, Oversampler};
use crate::registry::*;
use std::f64::consts::{FRAC_PI_2, LN_2, TAU};

/// The shapes with a circuit round the curve.
const TUBE: usize = 4;
const DIODE: usize = 5;
const TAPE: usize = 6;

struct Drive {
    shape: usize,
    drive: usize,
    bias: usize,
    tone: usize,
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
    circuit: Option<Circuit>,
    tilt: OnePole,
}

/// A bend from slope 0 to slope 1 at 0, `soft` wide, its integral and the
/// integral of that.
#[inline]
fn knee(x: f64, soft: f64) -> f64 {
    0.5 * (x + (x * x + soft * soft).sqrt())
}

#[inline]
fn knee_integral(x: f64, soft: f64) -> f64 {
    let r = (x * x + soft * soft).sqrt();
    // `asinh`, faster than the standard one and as exact as is needed here.
    let asinh = ((x.abs() + r) / soft).ln().copysign(x);
    0.25 * (x * x + x * r + soft * soft * asinh)
}

/// Where a curve made of two knees stops, below and above, and how soft each is.
struct Knees {
    low: (f64, f64),
    high: (f64, f64),
}

impl Knees {
    fn of(kind: usize) -> Self {
        if kind == TUBE {
            Knees {
                low: (0.8, 0.3),
                high: (1.0, 1.2),
            }
        } else {
            Knees {
                low: (1.0, 0.2),
                high: (1.0, 0.2),
            }
        }
    }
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
        3 => (x * FRAC_PI_2).sin(),
        TAPE => {
            // Langevin's curve of a magnet.
            let z = 1.5 * x;
            if z.abs() < 0.1 {
                let q = z * z;
                z * (1.0 / 3.0 - q * (1.0 / 45.0 - q * (2.0 / 945.0 - q / 4725.0)))
            } else {
                1.0 / z.tanh() - 1.0 / z
            }
        }
        _ => {
            let Knees { low, high } = Knees::of(kind);
            let at = |x: f64| knee(x + low.0, low.1) - knee(x - high.0, high.1);
            at(x) - at(0.0)
        }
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
        3 => -(x * FRAC_PI_2).cos() / FRAC_PI_2,
        TAPE => {
            let z = 1.5 * x.abs();
            if z < 0.1 {
                let q = z * z;
                q * (1.0 / 6.0 - q * (1.0 / 180.0 - q / 2835.0)) / 1.5
            } else {
                (z + (-(-2.0 * z).exp()).ln_1p() - (2.0 * z).ln()) / 1.5
            }
        }
        _ => {
            let Knees { low, high } = Knees::of(kind);
            let zero = knee(low.0, low.1) - knee(-high.0, high.1);
            knee_integral(x + low.0, low.1) - knee_integral(x - high.0, high.1) - zero * x
        }
    }
}

/// A shape read as its mean between two samples, which makes far fewer
/// partials over the rate than its value at each (first-order antiderivative
/// anti-aliasing).
#[derive(Clone, Copy, Default)]
struct Smooth {
    x: f64,
    f: Option<f64>,
}

impl Smooth {
    #[inline]
    fn next(&mut self, kind: usize, x: f64) -> f64 {
        let last = std::mem::replace(&mut self.x, x);
        let step = x - last;
        if step.abs() < 1e-5 {
            // A run of small steps only needs the integral at its end.
            self.f = None;
            shape(kind, 0.5 * (x + last))
        } else {
            let f = integral(kind, x);
            let before = self.f.replace(f).unwrap_or_else(|| integral(kind, last));
            (f - before) / step
        }
    }
}

/// Turns what is over a corner up or down.
#[derive(Clone)]
struct Shelf {
    low: OnePole,
    a: f64,
    high: f64,
}

impl Shelf {
    /// One before the curve and one after that undoes it.
    fn pair(hz: f64, high: f64, rate: f64) -> [Self; 2] {
        [(hz, high), (hz / high, 1.0 / high)].map(|(hz, high)| Shelf {
            low: OnePole::default(),
            a: OnePole::coef(hz, rate),
            high,
        })
    }

    #[inline]
    fn next(&mut self, x: f64) -> f64 {
        let low = self.low.lp(x, self.a);
        low + self.high * (x - low)
    }
}

/// A curve that remembers how loud it was, between two shelves. A quiet sound
/// comes out flat.
#[derive(Clone)]
struct Circuit {
    kind: usize,
    wave: Smooth,
    /// The bias a sample ago, the load's part included.
    bias: f64,
    shelves: [Shelf; 2],
    /// The mean power of what comes out: 0 in silence, near 1 when all of it
    /// is clipped.
    load: f64,
    /// The speed of the load.
    a: f64,
    /// How far the load pushes the bias down.
    sag: f64,
    /// How much of the highs the load takes.
    loss: f64,
}

impl Circuit {
    fn new(kind: usize, rate: f64) -> Self {
        let (hz, high, sag, loss) = match kind {
            // A capacitor over the diodes: highs clip later.
            DIODE => (500.0, 0.6, 0.0, 0.0),
            // A loud tape wipes its own highs.
            TAPE => (2000.0, 1.0, 0.0, 0.8),
            // The current of a tube lifts its cathode.
            _ => (1000.0, 1.0, 0.6, 0.0),
        };
        Circuit {
            kind,
            wave: Smooth::default(),
            bias: 0.0,
            shelves: Shelf::pair(hz, high, rate),
            load: 0.0,
            a: 1.0 - (-TAU * 40.0 / rate).exp(),
            sag,
            loss,
        }
    }

    #[inline]
    fn bend(&mut self, x: f64, k: f64, bias: f64) -> f64 {
        let bias = bias - self.sag * self.load;
        let y = self
            .wave
            .next(self.kind, k * self.shelves[0].next(x) + bias);
        // Silence rests at the bias, a clipped wave round the middle. What
        // is left of the constant part is small, so a jump makes no thump.
        let last = std::mem::replace(&mut self.bias, bias);
        let rest = if (bias - last).abs() < 1e-3 {
            shape(self.kind, 0.5 * (bias + last))
        } else {
            (integral(self.kind, bias) - integral(self.kind, last)) / (bias - last)
        };
        let load = self.load;
        let power = (y - rest).powi(2) / (1.0 + rest * rest);
        self.load = calm(load + self.a * (power - load)).min(1.0);
        y - (1.0 - load) * rest
    }

    #[inline]
    fn finish(&mut self, y: f64) -> f64 {
        let after = &mut self.shelves[1];
        let low = after.low.lp(y, after.a);
        low + after.high * (1.0 - self.loss * self.load) * (y - low)
    }
}

impl Module for Drive {
    fn restart(&mut self, _: u64, _: f64) -> bool {
        for s in &mut self.s {
            s.over.clear();
            s.wave = Smooth::default();
            s.rest = s.wave;
            s.dc = OnePole::default();
            s.tilt = OnePole::default();
            if let Some(c) = &mut s.circuit {
                *c = Circuit::new(
                    self.shape,
                    self.rate * Oversampler::factor(self.rate) as f64,
                );
            }
        }
        true
    }

    fn run(&mut self, io: &mut Io) {
        let kind = self.shape;
        let d = &io.params[self.drive];
        let bias = io.params[self.bias].at(0);
        let tone = &io.params[self.tone];
        let tilted = tone.moving() || tone.at(0) != 0.0;
        let pivot = OnePole::coef(1000.0, self.rate * Oversampler::factor(self.rate) as f64);
        let dc = OnePole::coef(8.0, self.rate * Oversampler::factor(self.rate) as f64);
        let of = |i: usize| {
            let k = db(d.at(i));
            // A sine at half scale keeps about its level.
            let down = if kind == 3 {
                1.0 / (FRAC_PI_2 * k).min(2.0)
            } else if kind == TUBE {
                1.0 / (shape(kind, 0.5 * k) - shape(kind, -0.5 * k))
            } else {
                0.5 / shape(kind, 0.5 * k).max(1e-6)
            };
            (k, down)
        };
        for c in 0..self.channels {
            let s = &mut self.s[c];
            let (mut k, mut down) = of(0);
            for i in 0..io.n {
                if d.varies() {
                    (k, down) = of(i);
                }
                let m = io.params[self.mix].at(i);
                let x = io.ports[0].ch(c)[i];
                let up = if tilted { db(0.5 * tone.at(i)) } else { 1.0 };
                io.out.ch_mut(c)[i] = s.over.run(x, |x| {
                    let mut y;
                    if let Some(circuit) = &mut s.circuit {
                        y = circuit.bend(x, k, bias) * down;
                        y -= s.dc.lp(y, dc);
                        y = circuit.finish(y);
                    } else {
                        // Silence stays silence, whatever the bias.
                        let rest = s.rest.next(kind, bias);
                        y = (s.wave.next(kind, k * x + bias) - rest) * down;
                        if bias != 0.0 || kind == 1 {
                            y -= s.dc.lp(y, dc);
                        }
                    }
                    if tilted {
                        let low = s.tilt.lp(y, pivot);
                        y = low / up + (y - low) * up;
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
        summary: "distortion: warm, uneven, hard, a wavefolder, a tube, diodes or a tape, with a tone control; the level is held about even",
        inputs: vec![PortDef::audio("in", "what is distorted")],
        params: vec![
            ParamDef::choice("shape", &["tanh", "uneven", "hard", "fold", "tube", "diode", "tape"], "tanh", "tanh is warm; uneven adds even harmonics; hard clips; fold turns peaks back, metallic and moving; tube adds even harmonics that stay under hard drive; diode clips at a sharp edge, highs later; tape bends softest and loses highs when it is loud"),
            ParamDef::linear("drive_db", (0.0, 48.0), 6.0, "dB", "how hard it is pushed; on fold, how many folds"),
            ParamDef::linear("bias", (-1.0, 1.0), 0.0, "", "pushes the wave to one side for more even harmonics"),
            ParamDef::linear("tone_db", (-24.0, 24.0), 0.0, "dB", "tilts the distorted sound around 1 kHz, half of the value on each side; below 0 is darker"),
            ParamDef::linear("mix", (0.0, 1.0), 1.0, "", "clean to distorted; use it rather than a dry path beside the node, which the highs would cancel against"),
        ],
        channels: like_input,
        // The constant part takes this long to go.
        ends: Ends::After(|r| if r.choice("shape") < TUBE { 0.0 } else { 0.15 }),
        settles: |r| if r.choice("shape") < TUBE { 0.1 } else { 0.3 },
        cost: |r| {
            let curve = if r.choice("shape") < TUBE { 40 } else { 67 };
            let tone = if r.bounds("tone_db") == (0.0, 0.0) { 0 } else { 18 };
            let moving = if r.moves("drive_db") { 15.0 } else { 0.0 };
            10.0 + moving + ((curve + tone) * Oversampler::factor(r.rate) * like_input(r)) as f64
        },
        make: |s| {
            let kind = s.choice("shape");
            let side = Side {
                over: Oversampler::new(s.rate),
                wave: Smooth::default(),
                rest: Smooth::default(),
                dc: OnePole::default(),
                circuit: (kind >= TUBE)
                    .then(|| Circuit::new(kind, s.rate * Oversampler::factor(s.rate) as f64)),
                tilt: OnePole::default(),
            };
            Box::new(Drive {
                shape: kind,
                drive: s.param("drive_db"),
                bias: s.param("bias"),
                tone: s.param("tone_db"),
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
    fn restart(&mut self, _: u64, _: f64) -> bool {
        true
    }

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_circuit_comes_to_rest() {
        for kind in [TUBE, DIODE, TAPE] {
            let mut c = Circuit::new(kind, 384_000.0);
            let mut last = 1.0;
            for i in 0..384_000 {
                let x = if i < 1000 { 1.0 } else { 0.0 };
                let y = c.bend(x, 250.0, 0.0);
                last = c.finish(y);
            }

            assert_eq!((c.load, last), (0.0, 0.0), "{kind}");
        }
    }

    #[test]
    fn each_integral_belongs_to_its_curve() {
        for kind in 0..=TAPE {
            for i in -400..400 {
                let x = (f64::from(i) + 0.5) * 0.0201;
                let slope = (integral(kind, x + 1e-4) - integral(kind, x - 1e-4)) / 2e-4;

                assert!((slope - shape(kind, x)).abs() < 1e-6, "{kind} at {x}");
            }
        }
    }
}
