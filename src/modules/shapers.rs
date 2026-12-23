use super::like_input;
use crate::dsp::{db, OnePole};
use crate::registry::*;

struct Drive {
    shape: usize,
    drive: usize,
    bias: usize,
    mix: usize,
    rate: f64,
    dc: [OnePole; 2],
    channels: usize,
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
        _ => (x * std::f64::consts::FRAC_PI_2).sin(),
    }
}

impl Module for Drive {
    fn run(&mut self, io: &mut Io) {
        let d = &io.params[self.drive];
        let bias = io.params[self.bias].at(0);
        let rest = shape(self.shape, bias);
        let dc = OnePole::coef(8.0, self.rate);
        let of = |i: usize| {
            let k = db(d.at(i));
            // A sine at half scale keeps about its level.
            let down = if self.shape == 3 {
                1.0 / (std::f64::consts::FRAC_PI_2 * k).min(2.0)
            } else {
                0.5 / shape(self.shape, 0.5 * k).max(1e-6)
            };
            (k, down)
        };
        let (mut k, mut down) = of(0);
        for i in 0..io.n {
            if d.moving() {
                (k, down) = of(i);
            }
            let m = io.params[self.mix].at(i);
            for c in 0..self.channels {
                let x = io.ports[0].ch(c)[i];
                // Silence stays silence, whatever the bias.
                let mut y = (shape(self.shape, k * x + bias) - rest) * down;
                if bias != 0.0 || self.shape == 1 {
                    y -= self.dc[c].lp(y, dc);
                }
                io.out.ch_mut(c)[i] = x + (y - x) * m;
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
            ParamDef::linear("mix", (0.0, 1.0), 1.0, "", "clean to distorted"),
        ],
        channels: like_input,
        ends: Ends::After(|_| 0.0),
        settles: |_| 0.1,
        cost: |r| 6.0 + 12.0 * like_input(r) as f64,
        make: |s| {
            Box::new(Drive {
                shape: s.choice("shape"),
                drive: s.param("drive_db"),
                bias: s.param("bias"),
                mix: s.param("mix"),
                rate: s.rate,
                dc: Default::default(),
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
