use super::like_input;
use crate::dsp::{bend, db, prewarp, rest, OnePole, Oversampler, Svf};
use crate::registry::*;
use std::f64::consts::{SQRT_2, TAU};

/// Samples between two values of a moving cutoff.
pub(super) const HOLD: usize = 4;
/// The feedback of a ladder at resonance 1, against the one it sings from.
const LADDER_FEEDBACK: f64 = 1.0375;
/// Time constants in a fall of 60 dB.
pub(super) const SIXTY_DB: f64 = 6.907_755_278_982_137;

/// A cutoff that audio moves, for a filter that runs in an [`Oversampler`]:
/// at its rate, and as late as the sound that goes through it.
#[derive(Default)]
pub(super) struct Sweep(Option<(f64, Oversampler)>);

impl Sweep {
    pub(super) fn clear(&mut self, rate: f64) {
        let (first, over) = self.0.get_or_insert_with(|| (0.0, Oversampler::new(rate)));
        *first = f64::NAN;
        over.clear();
    }

    /// The cutoff in Hz for each sample of the higher rate.
    pub(super) fn run(&mut self, hz: f64, rate: f64) -> [f64; Oversampler::MOST] {
        let x = hz.log2();
        // From where it starts, not from 0.
        let (first, over) = self.0.get_or_insert_with(|| (x, Oversampler::new(rate)));
        if first.is_nan() {
            *first = x;
        }
        over.up(x - *first)
            .map(|y| (y + *first).exp2().min(0.45 * rate))
    }
}

pub(super) fn sweep_cost(r: &Reach) -> f64 {
    if r.audio("cutoff_hz") {
        36.0 * Oversampler::factor(r.rate) as f64
    } else {
        0.0
    }
}

struct Filter {
    mode: usize,
    steep: bool,
    cutoff: usize,
    resonance: usize,
    track: usize,
    rate: f64,
    s: [[Svf; 2]; 2],
    channels: usize,
}

/// The cutoff with the key: at 1 it moves an octave with an octave.
pub(super) fn tracked(cutoff: f64, track: f64, hz: f64) -> f64 {
    if track == 0.0 {
        cutoff
    } else {
        cutoff * (hz / 261.625_565_300_598_6).powf(track)
    }
}

/// The damping for a resonance: 0 is a flat Butterworth, 1 rings for long but
/// never by itself. A square up to `KNEE`, then the exponential that goes on
/// at the same slope, so every step up to 1 is heard.
pub(super) fn damping(resonance: f64) -> f64 {
    const KNEE: f64 = 0.7;
    let left = 1.0 - resonance.min(KNEE);
    let past = (resonance - KNEE).max(0.0);
    SQRT_2 * left * left * (-2.0 * past / (1.0 - KNEE)).exp()
}

/// The lowest corner a filter can have under a note.
pub(super) fn lowest(r: &Reach, corner: &str) -> f64 {
    let (cutoff, _) = r.bounds(corner);
    let (lo, hi) = r.bounds("key_track");
    tracked(cutoff, lo, r.note_hz).min(tracked(cutoff, hi, r.note_hz))
}

/// How long a filter rings after its input, to -60 dB.
fn filter_ring(r: &Reach) -> f64 {
    SIXTY_DB / (0.5 * damping(r.bounds("resonance").1) * TAU * lowest(r, "cutoff_hz"))
}

/// The same for a ladder, from the slowest of its four poles; infinite when
/// it can sing by itself. With no feedback a diode ladder has a slower one.
fn ladder_ring(r: &Reach) -> f64 {
    let left = 1.0 - (LADDER_FEEDBACK * r.bounds("resonance").1).powf(0.25);
    let left = if r.choice("circuit") == 1 {
        left.min(0.1)
    } else {
        left
    };
    if left > 0.0 {
        SIXTY_DB / (left * TAU * lowest(r, "cutoff_hz"))
    } else {
        f64::INFINITY
    }
}

impl Module for Filter {
    fn restart(&mut self, _: u64, _: f64) -> bool {
        self.s = Default::default();
        true
    }

    fn run(&mut self, io: &mut Io) {
        let (c, q, t) = (
            &io.params[self.cutoff],
            &io.params[self.resonance],
            io.params[self.track].at(0),
        );
        let hold = if !c.varies() && !q.varies() && t == 0.0 {
            io.n
        } else if c.audio() {
            1
        } else {
            HOLD
        };
        let mut i = 0;
        while i < io.n {
            let end = (i + hold).min(io.n);
            let g = prewarp(tracked(c.at(end - 1), t, io.note.hz[end - 1]), self.rate);
            let k = damping(q.at(end - 1));
            for ch in 0..self.channels {
                let x = io.ports[0].ch(ch);
                let o = io.out.ch_mut(ch);
                let s = &mut self.s[ch];
                for j in i..end {
                    let mut y = x[j];
                    let stages = if self.steep { 2 } else { 1 };
                    for (n, s) in s.iter_mut().enumerate().take(stages) {
                        // The second stage is flat: one resonance, not two.
                        let k = if n == 0 { k } else { SQRT_2 };
                        let (lp, bp, hp) = s.tick(y, g, k);
                        y = match self.mode {
                            0 => lp,
                            1 => hp,
                            2 => bp * k,
                            _ => lp + hp,
                        };
                    }
                    o[j] = y;
                }
            }
            i = end;
        }
    }
}

pub(super) fn filter() -> ModuleDef {
    ModuleDef {
        id: "filter",
        group: "filter",
        scope: Scope::Both,
        summary: "clean filter: low-pass, high-pass, band-pass, notch; 12 or 24 dB an octave",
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
                0.1,
                "",
                "a peak at the corner; near 1 it whistles",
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
        ends: Ends::After(filter_ring),
        settles: |_| 0.3,
        cost: |r| {
            let stages = 1.0 + r.choice("slope") as f64;
            let audio = if r.audio("cutoff_hz") { 13.0 } else { 0.0 };
            6.0 + 6.0 * stages * like_input(r) as f64 + audio
        },
        make: |s| {
            Box::new(Filter {
                mode: s.choice("mode"),
                steep: s.choice("slope") == 1,
                cutoff: s.param("cutoff_hz"),
                resonance: s.param("resonance"),
                track: s.param("key_track"),
                rate: s.rate,
                s: Default::default(),
                channels: s.channels,
            })
        },
        ..ModuleDef::blank()
    }
}

struct Ladder {
    p: [usize; 5],
    diode: bool,
    rate: f64,
    s: Vec<(Oversampler, Rungs)>,
    /// The make-up gain a block ago.
    down: f64,
    sweep: Sweep,
}

/// The four capacitors of one channel.
#[derive(Clone, Default)]
struct Rungs {
    /// The state of each trapezoidal integrator.
    s: [f64; 4],
    /// The voltage across the input and each rung, a sample ago.
    v: [f64; 5],
}

/// Where a circuit sings.
struct Circuit {
    /// The feedback.
    feedback: f64,
    /// Its own corner against the pitch.
    corner: f64,
    /// The mean on the input is half a sample late. What makes up for it in
    /// the corner and in the feedback, for each radian a sample of the pitch.
    late: (f64, f64),
    /// How far the bends pull the pitch down as the feedback grows past 1.
    loud: f64,
}

const TRANSISTOR: Circuit = Circuit {
    feedback: 4.0,
    corner: 1.0,
    late: (0.253, 0.5),
    loud: 0.23,
};
const DIODE: Circuit = Circuit {
    feedback: 17.0,
    corner: SQRT_2,
    late: (0.385, 0.7),
    loud: 0.14,
};

impl Rungs {
    fn scale(&mut self, by: f64) {
        self.s.iter_mut().for_each(|s| *s *= by);
        self.v[1..].iter_mut().for_each(|v| *v *= by);
    }

    /// One sample. `g` is the prewarped corner, `k` the feedback. Every rung
    /// bends, and the loop is solved without a delay for the bends of the
    /// sample before.
    #[inline]
    fn tick<const DIODE: bool>(&mut self, x: f64, g: f64, k: f64) -> f64 {
        let t = self.v.map(bend);
        let s = &mut self.s;
        let mut y = [0.0; 4];
        // Each voltage as a + b * (the next one) + c * (the input).
        let (mut a, mut b, mut c) = ([0.0; 4], [0.0; 4], [0.0; 4]);
        for i in 0..4 {
            // Diodes hold each capacitor to both neighbours, and all but the
            // first one is twice as large.
            let g = if DIODE && i > 0 { 0.5 * g } else { g };
            let up = if DIODE && i < 3 { g * t[i + 1] } else { 0.0 };
            let from = if i == 0 { g } else { g * t[i] };
            let (pa, pb, pc) = match i {
                0 => (0.0, 0.0, 1.0),
                _ => (a[i - 1], b[i - 1], c[i - 1]),
            };
            // What flows in is `from * (y[i-1] - y[i])` between diodes, and
            // `from * y[i-1]` between transistors.
            let back = if DIODE && i > 0 { from } else { 0.0 };
            let n = 1.0 / (1.0 + g * t[i + 1] + back - from * pb);
            a[i] = (s[i] + from * pa) * n;
            b[i] = up * n;
            c[i] = from * pc * n;
        }
        // The input bends most, so it is solved as it is now, and read as its
        // mean since the sample before, which keeps aliases down. What comes
        // back of it within a sample is small: this closes in fast.
        let open = x - k * a[3];
        let last = self.v[0];
        let root = (1.0 + last * last).sqrt();
        let mean = |u: f64| (u + last) / ((1.0 + u * u).sqrt() + root);
        let mut u = open - k * c[3] * mean(last);
        u = open - k * c[3] * mean(u);
        let flow = mean(u);
        y[3] = a[3] + c[3] * flow;
        for i in (0..3).rev() {
            y[i] = a[i] + b[i] * y[i + 1] + c[i] * flow;
        }
        for (s, y) in s.iter_mut().zip(y) {
            *s = rest(2.0 * y - *s);
        }
        self.v = if DIODE {
            [u, y[0] - y[1], y[1] - y[2], y[2] - y[3], y[3]]
        } else {
            [u, y[0], y[1], y[2], y[3]]
        };
        y[3]
    }
}

impl Module for Ladder {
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
        let [cutoff, resonance, drive, bass, track] = self.p;
        let track = io.params[track].at(0);
        let rate = self.rate * Oversampler::factor(self.rate) as f64;
        let c = if self.diode { &DIODE } else { &TRANSISTOR };
        let audio = io.params[cutoff].audio();
        let hold = if audio { 1 } else { HOLD };
        let mut i = 0;
        while i < io.n {
            let end = (i + hold).min(io.n);
            let j = end - 1;
            let hz = tracked(io.params[cutoff].at(j), track, io.note.hz[j]);
            let hz = hz.min(0.45 * self.rate);
            let q = LADDER_FEEDBACK * io.params[resonance].at(j);
            let tuned = |hz: f64| {
                let w = TAU * hz / rate;
                let sharp = 1.0 + c.late.0 * w + c.loud * (q - 1.0).max(0.0);
                let g = prewarp(hz, rate) * c.corner * sharp;
                (g, c.feedback * q / (1.0 + c.late.1 * w))
            };
            let (g, k) = tuned(hz);
            let tuned = if audio {
                self.sweep.run(hz, self.rate).map(tuned)
            } else {
                [(g, k); Oversampler::MOST]
            };
            let d = db(io.params[drive].at(j));
            // Resonance thins the lows of a ladder; this gives them back.
            let up = d * (1.0 + io.params[bass].at(j) * k * 0.6);
            // A sine at half scale keeps about its level.
            let down = bend(0.5) / (d * bend(0.5 * d));
            if down != self.down {
                // The rungs keep what is heard of them, not their voltage:
                // else a jump of the drive is a jump of the level.
                for (_, s) in &mut self.s {
                    s.scale(self.down / down);
                }
                self.down = down;
            }
            for (ch, (over, s)) in self.s.iter_mut().enumerate() {
                let x = io.ports[0].ch(ch);
                let o = io.out.ch_mut(ch);
                for j in i..end {
                    let mut tuned = tuned.iter();
                    let mut next = || *tuned.next().expect("one for each sample");
                    o[j] = if self.diode {
                        over.run(x[j], |x| {
                            let (g, k) = next();
                            down * s.tick::<true>(up * x, g, k)
                        })
                    } else {
                        over.run(x[j], |x| {
                            let (g, k) = next();
                            down * s.tick::<false>(up * x, g, k)
                        })
                    };
                }
            }
            i = end;
        }
    }
}

pub(super) fn ladder() -> ModuleDef {
    ModuleDef {
        id: "ladder",
        group: "filter",
        scope: Scope::Both,
        summary:
            "a 24 dB low-pass that saturates and squeals like an analogue ladder: acid, fat basses",
        inputs: vec![PortDef::audio("in", "what is filtered")],
        params: vec![
            ParamDef::choice(
                "circuit",
                &["transistor", "diode"],
                "transistor",
                "transistor is round and full; diode is rubbery and brighter under the corner's peak, with thinner lows",
            ),
            ParamDef::log("cutoff_hz", (20.0, 20000.0), 800.0, "Hz", "the corner").audio_rate(),
            ParamDef::linear(
                "resonance",
                (0.0, 1.0),
                0.3,
                "",
                "a peak at the corner; from about 0.97 it sings by itself",
            ),
            ParamDef::linear(
                "drive_db",
                (0.0, 36.0),
                0.0,
                "dB",
                "how hard the input is pushed into the saturation",
            ),
            ParamDef::linear(
                "bass_keep",
                (0.0, 1.0),
                0.4,
                "",
                "how much of the lows that resonance takes is given back",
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
        ends: Ends::After(ladder_ring),
        settles: |_| 0.3,
        cost: |r| {
            10.0 + (108 * Oversampler::factor(r.rate) * like_input(r)) as f64 + sweep_cost(r)
        },
        make: |s| {
            Box::new(Ladder {
                p: [
                    "cutoff_hz",
                    "resonance",
                    "drive_db",
                    "bass_keep",
                    "key_track",
                ]
                .map(|p| s.param(p)),
                diode: s.choice("circuit") == 1,
                rate: s.rate,
                s: vec![(Oversampler::new(s.rate), Rungs::default()); s.channels],
                down: 1.0,
                sweep: Sweep::default(),
            })
        },
        ..ModuleDef::blank()
    }
}

struct Eq {
    p: [usize; 8],
    rate: f64,
    s: [[Svf; 3]; 2],
    cut: [[OnePole; 2]; 2],
    channels: usize,
}

impl Module for Eq {
    fn restart(&mut self, _: u64, _: f64) -> bool {
        self.s = Default::default();
        self.cut = Default::default();
        true
    }

    fn run(&mut self, io: &mut Io) {
        let [lc, lg, lf, pg, pf, pq, hg, hf] = self.p.map(|p| io.params[p].at(io.n - 1));
        let amp = |g: f64| 10f64.powf(g / 40.0);
        let (la, pa, ha) = (amp(lg), amp(pg), amp(hg));
        let lw = prewarp(lf, self.rate) / la.sqrt();
        let pw = prewarp(pf, self.rate);
        let hw = prewarp(hf, self.rate) * ha.sqrt();
        let flat = std::f64::consts::SQRT_2;
        let pk = 1.0 / (pq * pa);
        let cut = OnePole::coef(lc.max(1.0), self.rate);
        for ch in 0..self.channels {
            let x = io.ports[0].ch(ch);
            let o = io.out.ch_mut(ch);
            let [a, b, c] = &mut self.s[ch];
            for (o, &x) in o.iter_mut().zip(x).take(io.n) {
                let mut y = x;
                if lc > 0.0 {
                    for s in &mut self.cut[ch] {
                        y -= s.lp(y, cut);
                    }
                }
                if lg != 0.0 {
                    let (lp, bp, _) = a.tick(y, lw, flat);
                    y += flat * (la - 1.0) * bp + (la * la - 1.0) * lp;
                }
                if pg != 0.0 {
                    let (_, bp, _) = b.tick(y, pw, pk);
                    y += pk * (pa * pa - 1.0) * bp;
                }
                if hg != 0.0 {
                    let (lp, bp, _) = c.tick(y, hw, flat);
                    y = ha * ha * y + flat * (1.0 - ha) * ha * bp + (1.0 - ha * ha) * lp;
                }
                *o = y;
            }
        }
    }
}

pub(super) fn eq() -> ModuleDef {
    let gain = |id, help| ParamDef::linear(id, (-24.0, 24.0), 0.0, "dB", help);
    ModuleDef {
        id: "eq",
        group: "filter",
        scope: Scope::Shared,
        summary: "low cut, low shelf, one bell, high shelf",
        inputs: vec![PortDef::audio("in", "what is equalised")],
        params: vec![
            ParamDef::linear(
                "lowcut_hz",
                (0.0, 2000.0),
                0.0,
                "Hz",
                "takes out what is below, 12 dB an octave; 0 is off",
            ),
            gain("low_db", "the low shelf"),
            ParamDef::log("low_hz", (20.0, 2000.0), 120.0, "Hz", "its corner"),
            gain("bell_db", "the bell"),
            ParamDef::log("bell_hz", (20.0, 20000.0), 1000.0, "Hz", "its middle"),
            ParamDef::log("bell_q", (0.2, 12.0), 1.0, "", "how narrow it is"),
            gain("high_db", "the high shelf"),
            ParamDef::log("high_hz", (500.0, 20000.0), 6000.0, "Hz", "its corner"),
        ],
        channels: like_input,
        ends: Ends::After(|_| 0.0),
        settles: |_| 0.3,
        cost: |r| 6.0 + 22.0 * like_input(r) as f64,
        make: |s| {
            Box::new(Eq {
                p: [
                    "lowcut_hz",
                    "low_db",
                    "low_hz",
                    "bell_db",
                    "bell_hz",
                    "bell_q",
                    "high_db",
                    "high_hz",
                ]
                .map(|p| s.param(p)),
                rate: s.rate,
                s: Default::default(),
                cut: Default::default(),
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
    fn a_sweep_starts_where_the_cutoff_is() {
        for rate in [22_050.0, 48_000.0, 192_000.0] {
            let mut s = Sweep::default();
            for hz in s.run(1000.0, rate) {
                assert!((hz - 1000.0).abs() < 1e-6, "{rate}: {hz}");
            }
        }
    }
}
