//! Filters that bend, and those made of a delay.

use super::filters::{damping, lowest, sweep_cost, tracked, Sweep, HOLD, SIXTY_DB};
use super::like_input;
use crate::dsp::{bend, db, prewarp, rest, Delay, Oversampler};
use crate::registry::*;
use std::f64::consts::{SQRT_2, TAU};

/// The damping of the saturating filter: from about 0.965 it is negative.
fn sing(resonance: f64) -> f64 {
    damping(resonance) - 6.0 * (resonance - 0.9).max(0.0).powi(2)
}

/// Two integrators, a curve on the input and one between them, solved without a delay.
#[derive(Clone, Copy, Default)]
struct Pair {
    s1: f64,
    s2: f64,
    /// The input and the band a sample ago.
    x: f64,
    band: f64,
}

impl Pair {
    fn scale(&mut self, by: f64) {
        self.s1 *= by;
        self.s2 *= by;
        self.band *= by;
    }

    /// Low, band and high. `g` is the prewarped corner, `k` the damping of a
    /// quiet sound; a loud one is damped more, which holds the resonance.
    #[inline]
    fn tick(&mut self, x: f64, g: f64, k: f64) -> (f64, f64, f64) {
        let bend_now = bend(self.band);
        let k = SQRT_2 - (SQRT_2 - k) * bend_now;
        let up = g * bend_now;
        // The input bends most: read as its mean since the sample before,
        // which keeps aliases down.
        let last = std::mem::replace(&mut self.x, x);
        let x = (x + last) / ((1.0 + x * x).sqrt() + (1.0 + last * last).sqrt());
        let high = (x - (k + up) * self.s1 - self.s2) / (1.0 + g * (k + up));
        let band = self.s1 + g * high;
        let low = self.s2 + up * band;
        self.s1 = rest(2.0 * band - self.s1);
        self.s2 = rest(2.0 * low - self.s2);
        self.band = band;
        (low, band, high)
    }
}

struct Svf {
    p: [usize; 4],
    mode: usize,
    steep: bool,
    rate: f64,
    s: Vec<(Oversampler, [Pair; 2])>,
    down: f64,
    sweep: Sweep,
}

impl Module for Svf {
    fn restart(&mut self, _: u64, _: f64) -> bool {
        self.sweep.clear(self.rate);
        for (over, state) in &mut self.s {
            over.clear();
            *state = Default::default();
        }
        self.down = 1.0;
        true
    }

    fn run(&mut self, io: &mut Io) {
        let [cutoff, resonance, drive, track] = self.p;
        let track = io.params[track].at(0);
        let rate = self.rate * Oversampler::factor(self.rate) as f64;
        let stages = if self.steep { 2 } else { 1 };
        let mode = self.mode;
        let audio = io.params[cutoff].audio();
        let hold = if audio { 1 } else { HOLD };
        let mut i = 0;
        while i < io.n {
            let end = (i + hold).min(io.n);
            let j = end - 1;
            let hz = tracked(io.params[cutoff].at(j), track, io.note.hz[j]).min(0.45 * self.rate);
            let k = sing(io.params[resonance].at(j));
            // The curves pull the pitch down as it sings louder.
            let tuned = |hz: f64| {
                prewarp(hz, rate) * (1.0 + 0.35 * (1.0 - 1.25 * TAU * hz / rate) * (-k).max(0.0))
            };
            let tuned = if audio {
                self.sweep.run(hz, self.rate).map(tuned)
            } else {
                [tuned(hz); Oversampler::MOST]
            };
            let up = db(io.params[drive].at(j));
            // A sine at half scale keeps about its level.
            let down = bend(0.5) / (up * bend(0.5 * up));
            if down != self.down {
                for s in self.s.iter_mut().flat_map(|(_, s)| s) {
                    s.scale(self.down / down);
                }
                self.down = down;
            }
            for (ch, (over, s)) in self.s.iter_mut().enumerate() {
                let x = io.ports[0].ch(ch);
                let o = io.out.ch_mut(ch);
                for j in i..end {
                    let mut tuned = tuned.iter();
                    o[j] = over.run(x[j], |x| {
                        let g = *tuned.next().expect("one for each sample");
                        let mut y = up * x;
                        for (n, s) in s.iter_mut().enumerate().take(stages) {
                            // The second stage is flat: one resonance, not two.
                            let (low, band, high) = s.tick(y, g, if n == 0 { k } else { SQRT_2 });
                            y = match mode {
                                0 => low,
                                1 => high,
                                2 => band,
                                _ => low + high,
                            };
                        }
                        down * y
                    });
                }
            }
            i = end;
        }
    }
}

/// How long it rings: until 60 dB down; infinite when it can sing by itself.
fn svf_ring(r: &Reach) -> f64 {
    let k = sing(r.bounds("resonance").1);
    if k > 0.0 {
        let stages = 1 + r.choice("slope");
        stages as f64 * SIXTY_DB / (0.5 * k * TAU * lowest(r, "cutoff_hz"))
    } else {
        f64::INFINITY
    }
}

pub(super) fn svf() -> ModuleDef {
    ModuleDef {
        id: "svf",
        group: "filter",
        scope: Scope::Both,
        summary: "a filter that saturates, softer than `ladder`: low-pass, high-pass, band-pass, notch; keeps its lows",
        inputs: vec![PortDef::audio("in", "what is filtered")],
        params: vec![
            ParamDef::choice(
                "mode",
                &["lowpass", "highpass", "bandpass", "notch"],
                "lowpass",
                "what passes",
            ),
            ParamDef::choice("slope", &["12", "24"], "12", "dB an octave"),
            ParamDef::log("cutoff_hz", (20.0, 20000.0), 2000.0, "Hz", "the corner").audio_rate(),
            ParamDef::linear(
                "resonance",
                (0.0, 1.0),
                0.2,
                "",
                "a peak at the corner, smaller under a loud sound; from about 0.97 it sings by itself",
            ),
            ParamDef::linear(
                "drive_db",
                (0.0, 36.0),
                0.0,
                "dB",
                "how hard the input is pushed into the saturation",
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
        ends: Ends::After(svf_ring),
        settles: |r| Some(svf_ring(r)).filter(|t| t.is_finite()).unwrap_or(0.0).max(0.3),
        cost: |r| {
            let stages = 1 + r.choice("slope");
            10.0 + ((20 + 10 * stages) * Oversampler::factor(r.rate) * like_input(r)) as f64
                + sweep_cost(r)
        },
        make: |s| {
            Box::new(Svf {
                p: ["cutoff_hz", "resonance", "drive_db", "key_track"].map(|p| s.param(p)),
                mode: s.choice("mode"),
                steep: s.choice("slope") == 1,
                rate: s.rate,
                s: vec![(Oversampler::new(s.rate), Default::default()); s.channels],
                down: 1.0,
                sweep: Sweep::default(),
            })
        },
        ..ModuleDef::blank()
    }
}

/// The lowest pitch of a comb.
const LOWEST_COMB: f64 = 15.0;

struct Comb {
    p: [usize; 5],
    rate: f64,
    s: Vec<(Delay, f64)>,
    /// The length of the line, once there is one.
    length: Option<f64>,
}

impl Module for Comb {
    fn restart(&mut self, _: u64, _: f64) -> bool {
        self.length = None;
        for (line, last) in &mut self.s {
            line.clear();
            *last = 0.0;
        }
        true
    }

    fn run(&mut self, io: &mut Io) {
        let [tune, feedback, damp, track, mix] = self.p;
        let track = io.params[track].at(0);
        let mut i = 0;
        while i < io.n {
            let end = (i + HOLD).min(io.n);
            let j = end - 1;
            let hz = tracked(io.params[tune].at(j), track, io.note.hz[j])
                .clamp(LOWEST_COMB, 0.2 * self.rate);
            let g = io.params[feedback].at(j);
            let a = 1.0 - (-TAU * io.params[damp].at(j).min(0.45 * self.rate) / self.rate).exp();
            // The filter in the loop is late too. Upside down, the lowest
            // partial is an octave under.
            let w = TAU * hz / self.rate * if g < 0.0 { 0.5 } else { 1.0 };
            let (s, c) = w.sin_cos();
            let late = ((1.0 - a) * s).atan2(1.0 - (1.0 - a) * c) / w;
            let to = (self.rate / hz - late).max(2.0);
            let from = self.length.replace(to).unwrap_or(to);
            // Between what keeps noise as loud and what keeps its own note so;
            // on the way in, so that a ring does not swell when feedback falls.
            let level = (1.0 - g * g).sqrt() * ((1.0 - g.abs()) / (1.0 + g.abs())).powf(0.25);
            let m = io.params[mix].at(j);
            for (ch, (line, low)) in self.s.iter_mut().enumerate() {
                let x = io.ports[0].ch(ch);
                let o = io.out.ch_mut(ch);
                for j in i..end {
                    let part = (j - i + 1) as f64 / (end - i) as f64;
                    // What was pushed last is one sample old already.
                    let back = line.read(from + (to - from) * part - 1.0);
                    *low = rest(*low + a * (back - *low));
                    let y = level * x[j] + g * *low;
                    line.push(y);
                    o[j] = x[j] + (y - x[j]) * m;
                }
            }
            i = end;
        }
    }
}

/// How long it rings: until 60 dB down.
fn comb_ring(r: &Reach) -> f64 {
    let (low, high) = r.bounds("feedback");
    let hz = lowest(r, "tune_hz").max(LOWEST_COMB);
    3.0 / (hz * -low.abs().max(high.abs()).max(1e-3).log10())
}

pub(super) fn comb_buffers(r: &Reach) -> f64 {
    like_input(r) as f64 * Delay::memory((r.rate / LOWEST_COMB) as usize + 2)
}

pub(super) fn comb() -> ModuleDef {
    ModuleDef {
        id: "comb",
        group: "filter",
        scope: Scope::Both,
        summary: "a short tuned echo of itself: makes noise ring like a string or a tube, and a chord hollow",
        inputs: vec![PortDef::audio("in", "what is filtered")],
        params: vec![
            ParamDef::log(
                "tune_hz",
                (20.0, 5000.0),
                261.63,
                "Hz",
                "the pitch it rings at",
            ),
            ParamDef::linear(
                "feedback",
                (-0.99, 0.99),
                0.8,
                "",
                "how long it rings; under 0 an octave lower, with odd partials only",
            ),
            ParamDef::log(
                "damp_hz",
                (200.0, 20000.0),
                8000.0,
                "Hz",
                "partials over it die sooner",
            ),
            ParamDef::linear(
                "key_track",
                (0.0, 1.0),
                1.0,
                "",
                "how far the pitch follows the note, against C4; 1 with `tune_hz` 261.63 plays in tune in a voice",
            ),
            ParamDef::linear("mix", (0.0, 1.0), 1.0, "", "clean to filtered"),
        ],
        channels: like_input,
        ends: Ends::After(comb_ring),
        settles: |r| 1.2 * comb_ring(r) + 0.1,
        cost: |r| 14.0 + 12.0 * like_input(r) as f64,
        make: |s| {
            let line = Delay::new((s.rate / LOWEST_COMB) as usize + 2);
            Box::new(Comb {
                p: ["tune_hz", "feedback", "damp_hz", "key_track", "mix"].map(|p| s.param(p)),
                rate: s.rate,
                s: vec![(line, 0.0); s.channels],
                length: None,
            })
        },
        ..ModuleDef::blank()
    }
}
