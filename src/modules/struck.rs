use crate::dsp::{random_at, Delay, OnePole};
use crate::registry::*;
use std::f64::consts::{PI, TAU};

struct Pluck {
    line: Delay,
    key: u64,
    rate: f64,
    p: [usize; 6],
    lp: f64,
    burst: OnePole,
    dc: OnePole,
    left: i64,
    period: f64,
    fed: i64,
    loop_a: f64,
    gain: f64,
    delay: f64,
    level: f64,
}

impl Module for Pluck {
    fn run(&mut self, io: &mut Io) {
        let [decay, bright, pick, release, fine, hard] = self.p.map(|p| io.params[p].at(0));
        let hz = (io.note.hz[0] * (fine / 1200.0).exp2()).min(self.rate * 0.2);
        self.period = self.rate / hz;
        if io.note.on.is_some() {
            self.left = self.period.round() as i64;
            self.fed = 0;
            self.level = io.note.velocity;
        }
        // The string's own filter: bright strings lose their highs slowly.
        let w = TAU * hz / self.rate;
        let cut = (hz * (1.5 + 7.0 * bright).exp2()).min(self.rate * 0.3);
        self.loop_a = 1.0 - (-TAU * cut / self.rate).exp();
        let b = 1.0 - self.loop_a;
        let (s, c) = w.sin_cos();
        let mag = self.loop_a / ((1.0 - b * c).powi(2) + (b * s).powi(2)).sqrt();
        let late = (b * s).atan2(1.0 - b * c) / w;
        let t60 = if io.note.gate {
            decay
        } else {
            decay.min(release)
        };
        self.gain = (10f64.powf(-3.0 / (hz * t60)) / mag).min(0.999_995);
        self.delay = self.period - late;
        let burst = OnePole::coef(
            (hz * (2.0 + 6.0 * hard).exp2()).min(self.rate * 0.4),
            self.rate,
        );
        let notch = (pick * self.period).round().max(1.0) as i64;
        let dc = OnePole::coef(15.0, self.rate);
        for i in 0..io.n {
            let mut x = 0.0;
            if self.fed < self.left + notch {
                let at = |k: i64| {
                    if (0..self.left).contains(&k) {
                        random_at(self.key, k)
                    } else {
                        0.0
                    }
                };
                // Picking at a place cancels the partials with a node there.
                x = (at(self.fed) - at(self.fed - notch)) * self.level;
                self.fed += 1;
            }
            let x = self.burst.lp(x, burst) * (1.0 + 2.0 * (1.0 - hard));
            // What was pushed last is one sample old already.
            let back = self.line.read(self.delay - 1.0);
            self.lp += self.loop_a * (back - self.lp);
            let y = x + self.lp * self.gain;
            self.line.push(y);
            io.out.l[i] = (y - self.dc.lp(y, dc)) * 0.7;
        }
    }
}

pub(super) fn pluck() -> ModuleDef {
    ModuleDef {
        id: "pluck",
        group: "source",
        summary: "a plucked string (Karplus-Strong): it rings and dies by itself",
        params: vec![
            ParamDef::log(
                "decay_s",
                (0.05, 20.0),
                1.5,
                "s",
                "how long a held string rings, to -60 dB",
            )
            .per_note(),
            ParamDef::linear(
                "brightness",
                (0.0, 1.0),
                0.6,
                "",
                "how slowly the highs die",
            )
            .per_note(),
            ParamDef::linear(
                "pick",
                (0.02, 0.5),
                0.15,
                "",
                "where it is picked: 0.02 at the bridge, thin; 0.5 in the middle, hollow",
            )
            .per_note(),
            ParamDef::log(
                "release_s",
                (0.02, 20.0),
                0.2,
                "s",
                "how long it rings once let go",
            )
            .per_note(),
            ParamDef::linear("fine_cents", (-100.0, 100.0), 0.0, "cents", "fine pitch").per_note(),
            ParamDef::linear(
                "hardness",
                (0.0, 1.0),
                0.6,
                "",
                "how bright the pick itself is",
            )
            .per_note(),
        ],
        ends: Ends::At(|r, held| r.bounds("decay_s").1.min(held + r.bounds("release_s").1)),
        cost: |_| 30.0,
        make: |s| {
            Box::new(Pluck {
                line: Delay::new((s.rate / 10.0) as usize),
                key: s.random,
                rate: s.rate,
                p: [
                    "decay_s",
                    "brightness",
                    "pick",
                    "release_s",
                    "fine_cents",
                    "hardness",
                ]
                .map(|p| s.param(p)),
                lp: 0.0,
                burst: OnePole::default(),
                dc: OnePole::default(),
                left: 0,
                period: 1.0,
                fed: 1 << 40,
                loop_a: 1.0,
                gain: 0.0,
                delay: 1.0,
                level: 1.0,
            })
        },
        ..ModuleDef::blank()
    }
}

/// Frequencies of the partials against the first.
const MODELS: [&[f64]; 5] = [
    &[
        1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0, 11.0, 12.0, 13.0, 14.0, 15.0, 16.0,
    ],
    // A free bar.
    &[1.0, 2.756, 5.404, 8.933, 13.344, 18.638, 24.813, 31.87],
    // A tuned bell: hum, prime, tierce, quint, nominal and above.
    &[
        0.5, 1.0, 1.183, 1.506, 2.0, 2.514, 2.662, 3.011, 4.166, 5.433, 6.796, 8.215,
    ],
    // An ideal round membrane.
    &[
        1.0, 1.593, 2.135, 2.295, 2.653, 2.917, 3.155, 3.5, 3.598, 3.652, 4.06, 4.154,
    ],
    // A glass rim: close to the squares of 2, 3, 4.
    &[1.0, 2.32, 4.25, 6.63, 9.38, 12.22, 15.45, 19.02],
];

struct Mode {
    re: f64,
    im: f64,
    cos: f64,
    sin: f64,
    gain: f64,
    pan: (f64, f64),
}

struct Resonator {
    ratios: &'static [f64],
    modes: Vec<Mode>,
    p: [usize; 8],
    key: u64,
    rate: f64,
    fed: f64,
    level: f64,
    hz: f64,
    gate: bool,
    input: bool,
    stereo: bool,
}

impl Resonator {
    fn tune(&mut self, io: &Io) {
        let [decay, damping, stretch, strike, _, _, release, spread] =
            self.p.map(|p| io.params[p].at(0));
        let t60 = if io.note.gate {
            decay
        } else {
            decay.min(release)
        };
        for (k, (m, r)) in self.modes.iter_mut().zip(self.ratios).enumerate() {
            let ratio = r.powf(stretch);
            let hz = self.hz * ratio;
            if hz > (self.rate * 0.4).min(20_000.0) {
                m.gain = 0.0;
                m.cos = 0.0;
                m.sin = 0.0;
                continue;
            }
            let t = t60 / (1.0 + damping * 2.0 * (ratio - 1.0).max(0.0));
            let r = 10f64.powf(-3.0 / (t * self.rate));
            let (s, c) = (TAU * hz / self.rate).sin_cos();
            m.cos = r * c;
            m.sin = r * s;
            // Struck in the middle, every second partial is missing.
            m.gain = (PI * (k + 1) as f64 * strike).sin().abs() / (1.0 + 0.35 * k as f64);
            let side = if k == 0 {
                0.0
            } else if k % 2 == 1 {
                spread
            } else {
                -spread
            };
            m.pan = ((1.0 - side).min(1.0), (1.0 + side).min(1.0));
        }
    }
}

impl Module for Resonator {
    fn run(&mut self, io: &mut Io) {
        let [_, _, _, _, hard, noise, _, _] = self.p.map(|p| io.params[p].at(0));
        if io.note.on.is_some() {
            self.fed = 0.0;
            self.level = io.note.velocity;
        }
        if io.note.on.is_some() || self.hz != io.note.hz[0] || self.gate != io.note.gate {
            self.hz = io.note.hz[0];
            self.gate = io.note.gate;
            self.tune(io);
        }
        // The mallet: a push of 4 ms (soft) to 0.05 ms (hard), its area kept.
        let len = (0.004 * (-4.4 * hard).exp() * self.rate).max(2.0);
        let push = PI / (2.0 * len);
        for i in 0..io.n {
            let mut x = 0.0;
            if self.fed < len {
                x = (PI * (self.fed + 0.5) / len).sin() * push * self.level;
            }
            if noise > 0.0 && self.fed < 8.0 * len {
                let fall = (-self.fed / (2.0 * len)).exp();
                x += random_at(self.key, self.fed as i64) * noise * fall * push * 3.0 * self.level;
            }
            self.fed += 1.0;
            if self.input {
                x += io.ports[0].l[i] * 0.02;
            }
            let (mut l, mut r) = (0.0, 0.0);
            for m in &mut self.modes {
                let re = m.re * m.cos - m.im * m.sin + x * m.gain;
                m.im = m.re * m.sin + m.im * m.cos;
                m.re = re;
                l += m.im * m.pan.0;
                r += m.im * m.pan.1;
            }
            io.out.l[i] = if self.stereo { l } else { 0.5 * (l + r) } * 0.6;
            io.out.r[i] = r * 0.6;
        }
    }
}

pub(super) fn resonator() -> ModuleDef {
    ModuleDef {
        id: "resonator",
        group: "source",
        summary: "a struck body as a set of ringing partials: string, bar, bell, membrane, glass",
        inputs: vec![
            PortDef::audio("in", "an exciter in place of, or on top of, the mallet")
                .optional()
                .one_channel(),
        ],
        params: vec![
            ParamDef::choice(
                "model",
                &["string", "bar", "bell", "membrane", "glass"],
                "glass",
                "the body: how its partials lie",
            ),
            ParamDef::log(
                "decay_s",
                (0.03, 20.0),
                2.0,
                "s",
                "how long the lowest partial rings, to -60 dB",
            )
            .per_note(),
            ParamDef::linear(
                "damping",
                (0.0, 1.0),
                0.3,
                "",
                "how much faster the high partials die",
            )
            .per_note(),
            ParamDef::linear(
                "stretch",
                (0.7, 1.3),
                1.0,
                "",
                "the partials pushed together or apart",
            )
            .per_note(),
            ParamDef::linear(
                "strike",
                (0.02, 0.5),
                0.2,
                "",
                "where it is struck; 0.5 leaves out every second partial",
            )
            .per_note(),
            ParamDef::linear(
                "hardness",
                (0.0, 1.0),
                0.5,
                "",
                "the mallet: soft felt to a hard tip",
            )
            .per_note(),
            ParamDef::linear("noise", (0.0, 1.0), 0.0, "", "scrape in the strike").per_note(),
            ParamDef::log(
                "release_s",
                (0.02, 20.0),
                1.0,
                "s",
                "how long it rings once let go",
            )
            .per_note(),
            ParamDef::linear(
                "spread",
                (0.0, 1.0),
                0.0,
                "",
                "partials panned apart; above 0 the output is stereo",
            )
            .fixed(),
        ],
        channels: |r| if r.bounds("spread").1 > 0.0 { 2 } else { 1 },
        ends: Ends::At(|r, held| r.bounds("decay_s").1.min(held + r.bounds("release_s").1)),
        cost: |r| 12.0 + 2.6 * MODELS[r.choice("model")].len() as f64,
        make: |s| {
            let ratios = MODELS[s.choice("model")];
            Box::new(Resonator {
                ratios,
                modes: ratios
                    .iter()
                    .map(|_| Mode {
                        re: 0.0,
                        im: 0.0,
                        cos: 0.0,
                        sin: 0.0,
                        gain: 0.0,
                        pan: (1.0, 1.0),
                    })
                    .collect(),
                p: [
                    "decay_s",
                    "damping",
                    "stretch",
                    "strike",
                    "hardness",
                    "noise",
                    "release_s",
                    "spread",
                ]
                .map(|p| s.param(p)),
                key: s.random,
                rate: s.rate,
                fed: 1e12,
                level: 1.0,
                hz: 0.0,
                gate: true,
                input: s.inputs[0] > 0,
                stereo: s.channels == 2,
            })
        },
        ..ModuleDef::blank()
    }
}
