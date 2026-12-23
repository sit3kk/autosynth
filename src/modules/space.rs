use super::blend;
use crate::dsp::{Delay, OnePole};
use crate::registry::*;
use std::f64::consts::{FRAC_1_SQRT_2, TAU};

struct Chorus {
    lines: [Delay; 2],
    p: [usize; 4],
    step: Option<f64>,
    phase: f64,
    rate: f64,
    stereo_in: bool,
}

impl Module for Chorus {
    fn run(&mut self, io: &mut Io) {
        let [hz, depth, delay, mix] = self.p;
        if let Some(s) = self.step {
            self.phase = (io.frame as f64 * s).rem_euclid(1.0);
        }
        for i in 0..io.n {
            let l = io.ports[0].l[i];
            let r = if self.stereo_in { io.ports[0].r[i] } else { l };
            self.lines[0].push(l);
            self.lines[1].push(r);
            let ms = self.rate * 0.001;
            let (base, dep) = (io.params[delay].at(i) * ms, io.params[depth].at(i) * ms);
            let tap = |line: &Delay, p: f64| {
                line.read((base + dep * (TAU * (self.phase + p)).sin()).max(1.0))
            };
            // Two readings a side, a quarter of a cycle between the sides.
            // They add up in step at depth 0 and like noise when far apart; the
            // curve between holds pink noise at its level.
            let far = io.params[depth].at(i);
            let gain = 0.5 + (FRAC_1_SQRT_2 - 0.5) * (far / (far + 1.0)).sqrt();
            let wl = gain * (tap(&self.lines[0], 0.0) + tap(&self.lines[0], 0.5));
            let wr = gain * (tap(&self.lines[1], 0.25) + tap(&self.lines[1], 0.75));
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
                "how late the copies are",
            ),
            ParamDef::linear("mix", (0.0, 1.0), 0.4, "", "dry to wet"),
        ],
        channels: |_| 2,
        ends: Ends::After(|_| 0.05),
        settles: |_| 0.06,
        cost: |_| 75.0,
        make: |s| {
            let line = || Delay::new((0.06 * s.rate) as usize);
            let hz = s.number("rate_hz");
            Box::new(Chorus {
                lines: [line(), line()],
                p: ["rate_hz", "depth_ms", "delay_ms", "mix"].map(|p| s.param(p)),
                step: (!s.moves("rate_hz")).then(|| match s.loop_frames {
                    Some(l) => (hz * l / s.rate).round().max(1.0) / l,
                    None => hz / s.rate,
                }),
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

struct Echo {
    lines: [Delay; 2],
    filters: [[OnePole; 2]; 2],
    p: [usize; 4],
    late: f64,
    rate: f64,
    cross: bool,
    stereo_in: bool,
}

impl Module for Echo {
    fn run(&mut self, io: &mut Io) {
        let [feedback, low, high, mix] = self.p;
        let lo = OnePole::coef(io.params[low].at(0), self.rate);
        let hi = OnePole::coef(io.params[high].at(0), self.rate);
        for i in 0..io.n {
            let l = io.ports[0].l[i];
            let r = if self.stereo_in { io.ports[0].r[i] } else { l };
            let fb = io.params[feedback].at(i);
            // Read one sample early: this sample is written after.
            let mut w = [0.0; 2];
            for (c, w) in w.iter_mut().enumerate() {
                let x = self.lines[c].read(self.late - 1.0);
                let x = x - self.filters[c][0].lp(x, lo);
                *w = self.filters[c][1].lp(x, hi);
            }
            if self.cross {
                self.lines[0].push(0.5 * (l + r) + fb * w[1]);
                self.lines[1].push(w[0]);
            } else {
                self.lines[0].push(l + fb * w[0]);
                self.lines[1].push(r + fb * w[1]);
            }
            let m = io.params[mix].at(i);
            io.out.l[i] = blend(l, w[0], m);
            io.out.r[i] = blend(r, w[1], m);
        }
    }
}

pub(super) fn delay() -> ModuleDef {
    ModuleDef {
        id: "delay",
        group: "space",
        scope: Scope::Shared,
        summary: "echoes in beats or milliseconds, darker each time, straight or from side to side; stereo out",
        inputs: vec![PortDef::audio("in", "what is echoed")],
        params: vec![
            ParamDef::linear("time_beats", (0.0, 8.0), 0.75, "beats", "the time between echoes; 0 uses time_ms; at most 4 s").fixed(),
            ParamDef::linear("time_ms", (1.0, 4000.0), 250.0, "ms", "the same without the tempo").fixed(),
            ParamDef::linear("feedback", (0.0, 0.95), 0.4, "", "how much of an echo comes back"),
            ParamDef::log("lowcut_hz", (10.0, 4000.0), 150.0, "Hz", "each echo loses what is below"),
            ParamDef::log("highcut_hz", (200.0, 20000.0), 5000.0, "Hz", "each echo loses what is above"),
            ParamDef::linear("mix", (0.0, 1.0), 0.3, "", "dry to wet"),
            ParamDef::switch("ping_pong", false, "echoes go from left to right and back"),
        ],
        channels: |_| 2,
        ends: Ends::After(|_| LONGEST),
        settles: |r| {
            let t = delay_seconds(r.bounds("time_beats").1, r.bounds("time_ms").1, r.beat);
            let fb = r.bounds("feedback").1;
            let laps = if r.switch("ping_pong") { 2.0 } else { 1.0 };
            // Until the echoes are 70 dB down.
            let n = if fb > 0.0 { (3.2e-4f64).ln() / fb.ln() } else { 0.0 };
            t * laps * (n + 1.0)
        },
        cost: |_| 30.0,
        make: |s| {
            let late = delay_seconds(s.number("time_beats"), s.number("time_ms"), s.beat) * s.rate;
            let line = || Delay::new(late as usize + 4);
            Box::new(Echo {
                lines: [line(), line()],
                filters: Default::default(),
                p: ["feedback", "lowcut_hz", "highcut_hz", "mix"].map(|p| s.param(p)),
                late,
                rate: s.rate,
                cross: s.switch("ping_pong"),
                stereo_in: s.inputs[0] == 2,
            })
        },
        ..ModuleDef::blank()
    }
}

/// Lengths of the eight lines in ms at size 1, with no common measure.
const LINES: [f64; 8] = [31.7, 37.1, 41.9, 47.3, 53.9, 61.1, 71.3, 83.9];
const DIFFUSE: [f64; 4] = [4.77, 3.59, 12.73, 9.31];

struct Reverb {
    before: [Delay; 2],
    wait: f64,
    spread: [(Delay, usize); 8],
    lines: Vec<(Delay, usize, f64)>,
    damp: [OnePole; 8],
    low: [OnePole; 2],
    p: [usize; 3],
    rate: f64,
    stereo_in: bool,
}

impl Module for Reverb {
    fn run(&mut self, io: &mut Io) {
        let [damping, lowcut, mix] = self.p;
        let da = OnePole::coef(io.params[damping].at(0), self.rate);
        let la = OnePole::coef(io.params[lowcut].at(0), self.rate);
        for i in 0..io.n {
            let l = io.ports[0].l[i];
            let r = if self.stereo_in { io.ports[0].r[i] } else { l };
            self.before[0].push(0.5 * (l + r));
            self.before[1].push(0.35 * (l - r));
            // The two sides are smeared apart, then share the lines.
            let [mid, side] = [0, 1].map(|k| self.before[k].read(self.wait));
            let mut sides = [mid + side, mid - side];
            for (c, x) in sides.iter_mut().enumerate() {
                for (d, len) in &mut self.spread[c * 4..c * 4 + 4] {
                    let back = d.back(*len - 1);
                    let v = *x - 0.6 * back;
                    d.push(v);
                    *x = back + 0.6 * v;
                }
            }
            let mut y = [0.0; 8];
            for (k, y) in y.iter_mut().enumerate() {
                let (d, len, g) = &self.lines[k];
                *y = self.damp[k].lp(d.back(*len - 1), da) * g;
            }
            // Householder: every line feeds every line, nothing is lost.
            let sum: f64 = y.iter().sum::<f64>() * 0.25;
            for (k, (d, _, _)) in self.lines.iter_mut().enumerate() {
                d.push(y[k] - sum + sides[k % 2]);
            }
            let mut w = [
                y[0] - y[2] + y[4] - y[6] + 0.5 * (y[1] - y[5]),
                y[1] - y[3] + y[5] - y[7] + 0.5 * (y[2] - y[6]),
            ];
            for (w, s) in w.iter_mut().zip(&mut self.low) {
                *w = (*w - s.lp(*w, la)) * 0.32;
            }
            let m = io.params[mix].at(i);
            io.out.l[i] = blend(l, w[0], m);
            io.out.r[i] = blend(r, w[1], m);
        }
    }
}

pub(super) fn reverb() -> ModuleDef {
    ModuleDef {
        id: "reverb",
        group: "space",
        scope: Scope::Shared,
        summary: "a room to a hall; stereo out",
        inputs: vec![PortDef::audio("in", "what is put in the room")],
        params: vec![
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
                "the room swallows what is above",
            ),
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
        ends: Ends::After(|r| r.bounds("decay_s").1),
        settles: |r| 1.2 * r.bounds("decay_s").1 + 0.4,
        cost: |_| 110.0,
        make: |s| {
            let size = s.number("size");
            let decay = s.number("decay_s");
            let len = |ms: f64| ((ms * 0.001 * s.rate).round() as usize).max(2);
            Box::new(Reverb {
                before: [0, 1].map(|_| Delay::new((0.26 * s.rate) as usize)),
                wait: s.number("predelay_ms") * 0.001 * s.rate,
                spread: std::array::from_fn(|k| {
                    let n = len(DIFFUSE[k % 4] * if k < 4 { 1.0 } else { 1.13 } * size.min(1.2));
                    (Delay::new(n), n)
                }),
                lines: LINES
                    .iter()
                    .map(|ms| {
                        let n = len(ms * size);
                        let g = 10f64.powf(-3.0 * n as f64 / (decay * s.rate));
                        (Delay::new(n), n, g)
                    })
                    .collect(),
                damp: Default::default(),
                low: Default::default(),
                p: ["damping_hz", "lowcut_hz", "mix"].map(|p| s.param(p)),
                rate: s.rate,
                stereo_in: s.inputs[0] == 2,
            })
        },
        ..ModuleDef::blank()
    }
}
