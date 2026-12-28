use super::like_input;
use crate::dsp::{db, OnePole};
use crate::registry::*;

struct Amp {
    gain: usize,
    pan: usize,
    velocity: usize,
    control: bool,
    voice: bool,
    channels: usize,
}

impl Module for Amp {
    fn restart(&mut self, _: u64, _: f64) -> bool {
        true
    }

    fn run(&mut self, io: &mut Io) {
        let g = &io.params[self.gain];
        let mut gain = db(g.at(0));
        if self.voice {
            // At 1 the level follows the velocity, at 0 it does not.
            let v = io.params[self.velocity].at(0);
            gain *= 1.0 - v + v * io.note.velocity;
        }
        let pan = &io.params[self.pan];
        // Equal power, the middle at 0 dB.
        let sides = |i: usize| ((pan.at(i) + 1.0) * std::f64::consts::FRAC_PI_4).sin_cos();
        let (mut s, mut c) = sides(0);
        for i in 0..io.n {
            let mut a = gain;
            if g.varies() {
                a *= db(g.at(i) - g.at(0));
            }
            if self.control {
                a *= io.ports[1].l[i];
            }
            if self.channels == 2 {
                if pan.varies() {
                    (s, c) = sides(i);
                }
                let up = std::f64::consts::SQRT_2;
                io.out.l[i] = io.ports[0].l[i] * a * c * up;
                io.out.r[i] = io.ports[0].r[i] * a * s * up;
            } else {
                io.out.l[i] = io.ports[0].l[i] * a;
            }
        }
    }
}

pub(super) fn amp() -> ModuleDef {
    ModuleDef {
        id: "amp",
        group: "level",
        scope: Scope::Both,
        summary: "level, pan, and the envelope of a note through its gain input",
        inputs: vec![
            PortDef::audio("in", "what is made louder or softer"),
            PortDef::control("gain", "multiplies the level: an adsr, an lfo; open is 1"),
        ],
        params: vec![
            ParamDef::linear("level_db", (-96.0, 24.0), 0.0, "dB", "the level"),
            ParamDef::linear(
                "pan",
                (-1.0, 1.0),
                0.0,
                "",
                "left to right; when it is or can be off 0 the output is stereo",
            ),
            ParamDef::linear(
                "velocity",
                (0.0, 1.0),
                1.0,
                "",
                "in a voice: how much the note's velocity sets the level",
            )
            .per_note(),
        ],
        channels: |r| {
            if r.bounds("pan") != (0.0, 0.0) {
                2
            } else {
                like_input(r)
            }
        },
        ends: Ends::With("gain"),
        cost: |r| {
            let moving = ["level_db", "pan"].iter().filter(|p| r.moves(p)).count();
            4.0 * like_input(r) as f64 + 8.0 * moving as f64
        },
        make: |s| {
            Box::new(Amp {
                gain: s.param("level_db"),
                pan: s.param("pan"),
                velocity: s.param("velocity"),
                control: s.inputs[1] > 0,
                voice: s.per_voice,
                channels: s.channels,
            })
        },
        ..ModuleDef::blank()
    }
}

struct ToMono(bool);

impl Module for ToMono {
    fn restart(&mut self, _: u64, _: f64) -> bool {
        true
    }

    fn run(&mut self, io: &mut Io) {
        for i in 0..io.n {
            let p = &io.ports[0];
            io.out.l[i] = if self.0 {
                0.5 * (p.l[i] + p.r[i])
            } else {
                p.l[i]
            };
        }
    }
}

pub(super) fn to_mono() -> ModuleDef {
    ModuleDef {
        id: "to_mono",
        group: "level",
        scope: Scope::Both,
        summary: "the mean of left and right as one channel",
        inputs: vec![PortDef::audio("in", "what is made mono")],
        ends: Ends::After(|_| 0.0),
        cost: |_| 1.0,
        make: |s| Box::new(ToMono(s.inputs[0] == 2)),
        ..ModuleDef::blank()
    }
}

struct Width {
    width: usize,
    below: usize,
    rate: f64,
    low: [OnePole; 2],
}

impl Module for Width {
    fn restart(&mut self, _: u64, _: f64) -> bool {
        self.low = Default::default();
        true
    }

    fn run(&mut self, io: &mut Io) {
        let hz = io.params[self.below].at(0);
        let a = OnePole::coef(hz.max(1.0), self.rate);
        for i in 0..io.n {
            let (l, r) = (io.ports[0].l[i], io.ports[0].r[i]);
            let (m, mut s) = (0.5 * (l + r), 0.5 * (l - r));
            s *= io.params[self.width].at(i);
            if hz > 0.0 {
                let s1 = s - self.low[0].lp(s, a);
                s = s1 - self.low[1].lp(s1, a);
            }
            io.out.l[i] = m + s;
            io.out.r[i] = m - s;
        }
    }
}

pub(super) fn width() -> ModuleDef {
    ModuleDef {
        id: "width",
        group: "level",
        scope: Scope::Shared,
        summary: "narrows or widens a stereo sound and keeps its lows in the middle",
        inputs: vec![PortDef::audio(
            "in",
            "a stereo sound; a mono one passes as it is",
        )],
        params: vec![
            ParamDef::linear(
                "width",
                (0.0, 2.0),
                1.0,
                "",
                "0 mono, 1 as it is, 2 twice the sides",
            ),
            ParamDef::linear(
                "mono_below_hz",
                (0.0, 1000.0),
                120.0,
                "Hz",
                "the sides are taken out below this; 0 leaves them",
            ),
        ],
        channels: like_input,
        ends: Ends::After(|_| 0.0),
        settles: |_| 0.1,
        cost: |_| 6.0,
        make: |s| {
            if s.inputs[0] < 2 {
                return Box::new(ToMono(false));
            }
            Box::new(Width {
                width: s.param("width"),
                below: s.param("mono_below_hz"),
                rate: s.rate,
                low: Default::default(),
            })
        },
        ..ModuleDef::blank()
    }
}
