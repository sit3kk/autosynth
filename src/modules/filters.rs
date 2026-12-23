use super::like_input;
use crate::dsp::{db, prewarp, OnePole, Svf};
use crate::registry::*;
use std::f64::consts::{SQRT_2, TAU};

/// Samples between two values of a moving cutoff.
const HOLD: usize = 4;
/// The feedback of a ladder at resonance 1; it sings from 4.
const LADDER_FEEDBACK: f64 = 4.15;
/// Time constants in a fall of 60 dB.
const SIXTY_DB: f64 = 6.907_755_278_982_137;
/// The note a tracked corner is reckoned with when a tail is measured (C1).
const LOWEST_NOTE_HZ: f64 = 32.703_195_662_574_83;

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
fn tracked(cutoff: f64, track: f64, hz: f64) -> f64 {
    if track == 0.0 {
        cutoff
    } else {
        cutoff * (hz / 261.625_565_300_598_6).powf(track)
    }
}

/// The damping for a resonance: 0 is a flat Butterworth, 1 rings for long but
/// never by itself. A square up to `KNEE`, then the exponential that goes on
/// at the same slope, so every step up to 1 is heard.
fn damping(resonance: f64) -> f64 {
    const KNEE: f64 = 0.7;
    let left = 1.0 - resonance.min(KNEE);
    let past = (resonance - KNEE).max(0.0);
    SQRT_2 * left * left * (-2.0 * past / (1.0 - KNEE)).exp()
}

/// The lowest corner a filter can have in a voice.
fn lowest(r: &Reach) -> f64 {
    let (_, track) = r.bounds("key_track");
    tracked(r.bounds("cutoff_hz").0, track, LOWEST_NOTE_HZ)
}

/// How long a filter rings after its input, to -60 dB.
fn filter_ring(r: &Reach) -> f64 {
    SIXTY_DB / (0.5 * damping(r.bounds("resonance").1) * TAU * lowest(r))
}

/// The same for a ladder, from the slowest of its four poles; infinite when
/// it can sing by itself.
fn ladder_ring(r: &Reach) -> f64 {
    let left = 1.0 - (LADDER_FEEDBACK * r.bounds("resonance").1 / 4.0).powf(0.25);
    if left > 0.0 {
        SIXTY_DB / (left * TAU * lowest(r))
    } else {
        f64::INFINITY
    }
}

impl Module for Filter {
    fn run(&mut self, io: &mut Io) {
        let (c, q, t) = (
            &io.params[self.cutoff],
            &io.params[self.resonance],
            io.params[self.track].at(0),
        );
        let mut i = 0;
        while i < io.n {
            let end = (i + HOLD).min(io.n);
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
            ParamDef::log("cutoff_hz", (20.0, 20000.0), 2000.0, "Hz", "the corner"),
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
            6.0 + 6.0 * stages * like_input(r) as f64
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
    rate: f64,
    s: [[f64; 4]; 2],
    channels: usize,
}

impl Module for Ladder {
    fn run(&mut self, io: &mut Io) {
        let [cutoff, resonance, drive, bass, track] = self.p;
        let track = io.params[track].at(0);
        let mut i = 0;
        while i < io.n {
            let end = (i + HOLD).min(io.n);
            let j = end - 1;
            let hz = tracked(io.params[cutoff].at(j), track, io.note.hz[j]);
            let g = prewarp(hz, self.rate);
            let a = g / (1.0 + g);
            let k = LADDER_FEEDBACK * io.params[resonance].at(j);
            let d = db(io.params[drive].at(j));
            // Resonance thins the lows of a ladder; this gives them back.
            let up = d * (1.0 + io.params[bass].at(j) * k * 0.6);
            let down = d.powf(-0.6);
            let a4 = a * a * a * a;
            for ch in 0..self.channels {
                let s = &mut self.s[ch];
                let x = io.ports[0].ch(ch);
                let o = io.out.ch_mut(ch);
                for j in i..end {
                    // The feedback is solved without a delay, then bent.
                    let b = 1.0 - a;
                    let past = b * (((s[0] * a + s[1]) * a + s[2]) * a + s[3]);
                    let u = (x[j] * up - k * past) / (1.0 + k * a4);
                    let mut y = u.tanh();
                    for s in s.iter_mut() {
                        let v = (y - *s) * a;
                        y = v + *s;
                        *s = y + v;
                    }
                    o[j] = y * down;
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
            ParamDef::log("cutoff_hz", (20.0, 20000.0), 800.0, "Hz", "the corner"),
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
        cost: |r| 8.0 + 20.0 * like_input(r) as f64,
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
                rate: s.rate,
                s: Default::default(),
                channels: s.channels,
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
