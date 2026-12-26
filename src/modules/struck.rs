use crate::dsp::{fft, hermite, random_at, Delay, OnePole};
use crate::registry::*;
use std::f64::consts::{PI, TAU};

/// The lowest pitch a string is bent to.
const LOWEST_HZ: f64 = 7.0;
/// How long the lowest partial of a dead string rings, to -60 dB. Chosen.
const DEAD_S: f64 = 0.06;
/// Where the hand lies, in parts of the string from the bridge. Chosen, and
/// apart so that no partial has a node at all of them.
const HAND: [f64; 3] = [0.05, 0.031, 0.019];

/// The time constant of a hand that comes down or a finger that lifts. Chosen.
const HAND_S: f64 = 0.002;

/// The level, against its own strike, under which a tied note finds its string
/// silent: the -60 dB at which a decay ends.
const DEAD: f64 = 0.001;

/// The decay of the lowest partial under a hand.
fn muted(t60: f64, mute: f64) -> f64 {
    if t60 > DEAD_S {
        t60 * (DEAD_S / t60).powf(mute)
    } else {
        t60
    }
}

/// How many partials an even burst has, those up to 20 kHz, and the length of
/// their table: eight points or more to a cycle of the highest.
fn even(period: f64, rate: f64) -> (usize, usize) {
    let partials = (period * (20_000.0 / rate).min(0.5)).ceil() as usize - 1;
    (partials, (8 * partials.max(1)).next_power_of_two())
}

/// Whether the pitch holds for as long as a note rings and no hand comes.
fn still(bends: bool, bounds: impl Fn(&str) -> (f64, f64)) -> bool {
    let off = |p: &&str| bounds(p) == (0.0, 0.0);
    !bends && ["mute", "bend_st", "hammer"].iter().all(off)
}

struct Pluck {
    line: Delay,
    key: u64,
    rate: f64,
    p: [usize; 10],
    lp: f64,
    burst: OnePole,
    dc: OnePole,
    left: i64,
    /// One cycle of so many partials of one strength, and how loud each is in
    /// the burst beside the noise. The cycle of the burst is in samples.
    even: Vec<f64>,
    partials: usize,
    each: f64,
    noise: f64,
    cycle: f64,
    period: f64,
    fed: i64,
    loop_a: f64,
    gain: f64,
    late: f64,
    level: f64,
    /// Set when the pitch can move while the string rings, or a hand lies on
    /// it.
    played: Option<Played>,
}

/// What a string needs to be bent: the cycles it has run at every sample.
/// What comes back into it was there one cycle ago, however the pitch moved
/// since, so all of the wave changes its pitch at once.
struct Played {
    cycles: Delay,
    now: f64,
    /// Samples back to the last one that is a whole cycle old.
    back: usize,
    /// These follow what is asked, so that a step does not click.
    hand: f64,
    gain: f64,
}

impl Played {
    /// The samples in the cycle that ends now, at a pitch in cycles a sample.
    #[inline]
    fn period(&mut self, step: f64) -> f64 {
        self.now += step;
        self.cycles.push(self.now);
        let then = self.now - 1.0;
        self.back += 1;
        while self.back > 1 && self.cycles.back(self.back - 1) <= then {
            self.back -= 1;
        }
        let (a, b) = (self.cycles.back(self.back), self.cycles.back(self.back - 1));
        self.back as f64 - (then - a) / (b - a)
    }

    /// As if the string had always had this pitch.
    fn start(&mut self, step: f64) {
        self.back = (1.0 / step) as usize + 2;
        for k in (0..=self.back).rev() {
            self.cycles.push(-(k as f64) * step);
        }
        self.now = 0.0;
    }
}

impl Pluck {
    /// Tunes the string's own filter and gives the decay a round.
    fn tune(&mut self, hz: f64, bright: f64, t60: f64) {
        // The string's own filter: bright strings lose their highs slowly.
        let w = TAU * hz / self.rate;
        let cut = (hz * (1.5 + 7.0 * bright).exp2()).min(self.rate * 0.3);
        self.loop_a = 1.0 - (-TAU * cut / self.rate).exp();
        let b = 1.0 - self.loop_a;
        let (s, c) = w.sin_cos();
        let mag = self.loop_a / ((1.0 - b * c).powi(2) + (b * s).powi(2)).sqrt();
        self.late = (b * s).atan2(1.0 - b * c) / w;
        self.gain = (10f64.powf(-3.0 / (hz * t60)) / mag).min(0.999_995);
    }

    /// Readies the burst of a pick, one cycle long. In noise each partial has a
    /// random strength; `evenness` trades it, at the same mean power, for a sum
    /// of all partials with one strength and random phases.
    fn pick(&mut self, evenness: f64) {
        self.left = self.period.round() as i64;
        self.fed = 0;
        self.noise = 1.0 - evenness;
        if evenness <= 0.0 {
            return;
        }
        self.cycle = self.period;
        self.left = self.cycle.ceil() as i64 + 1;
        // The noise has a power of 1/3, spread over half a cycle of partials.
        let power = 1.0 - self.noise * self.noise;
        self.each = (power * 4.0 / (3.0 * self.cycle)).sqrt();
        let (partials, size) = even(self.cycle, self.rate);
        // A string struck again at its pitch has them already.
        if self.partials == partials {
            return;
        }
        self.partials = partials;
        let (mut re, mut im) = (vec![0.0; size], vec![0.0; size]);
        for k in 1..=partials {
            (im[k], re[k]) = (PI * random_at(self.key, -(k as i64))).sin_cos();
        }
        fft(&mut re, &mut im, true);
        self.even = re;
    }

    /// The burst at sample `k`.
    #[inline]
    fn burst_at(&self, k: i64) -> f64 {
        if !(0..self.left).contains(&k) {
            return 0.0;
        }
        let noise = random_at(self.key, k);
        if self.noise >= 1.0 {
            return noise;
        }
        let size = self.even.len();
        let x = k as f64 / self.cycle * size as f64;
        let at = |j: usize| self.even[(x as usize + size + j - 1) & (size - 1)];
        let even = hermite(x.fract(), at(0), at(1), at(2), at(3));
        // Its ends overlap by two samples when the string repeats it: cut to
        // whole samples, the partials of a high note would mix.
        let ramp = |t: f64| (0.5 * t).clamp(0.0, 1.0);
        let k = k as f64 + 1.0;
        (self.noise * noise + self.each * even) * (ramp(k) - ramp(k - self.cycle))
    }

    /// The next sample of the pick, with a node at `notch`.
    #[inline]
    fn strike(&mut self, notch: i64) -> f64 {
        if self.fed >= self.left + notch {
            return 0.0;
        }
        // Picking at a place cancels the partials with a node there.
        let x = (self.burst_at(self.fed) - self.burst_at(self.fed - notch)) * self.level;
        self.fed += 1;
        x
    }

    fn played(&mut self, io: &mut Io, string: &mut Played) {
        let [_, bright, pick, _, fine, hard, mute, bend, hammer, evenness] =
            self.p.map(|p| io.params[p].at(io.n - 1));
        let [decay, release] = [self.p[0], self.p[3]].map(|p| io.params[p].at(0));
        let rate = self.rate;
        let tuned = |note: f64, st: f64| {
            (note * (fine / 1200.0 + st / 12.0).exp2()).clamp(LOWEST_HZ, rate * 0.2)
        };
        let hz = tuned(io.note.hz[io.n - 1], bend);
        let t60 = if io.note.gate {
            decay
        } else {
            decay.min(release)
        };
        self.tune(hz, bright, muted(t60, mute));
        if io.age == 0 {
            string.start(tuned(io.note.hz[0], io.params[self.p[7]].at(0)) / rate);
            string.hand = mute * mute;
            string.gain = self.gain;
        }
        // A tied note strikes a string that has died away as a new one does.
        let dead = || {
            let last = (0..string.back).map(|k| self.line.back(k).abs());
            last.fold(0.0, f64::max) < DEAD * io.note.velocity
        };
        let anew = io.note.starts && (io.note.on.is_some() || dead());
        if anew || (io.note.starts && hammer > 0.0) {
            self.period = rate / tuned(io.note.hz[0], io.params[self.p[7]].at(0));
            self.pick(evenness);
            self.level = io.note.velocity * if anew { 1.0 } else { hammer };
        }
        let burst = OnePole::coef((hz * (2.0 + 6.0 * hard).exp2()).min(rate * 0.4), rate);
        let notch = (pick * self.period).round().max(1.0) as i64;
        let dc = OnePole::coef(4.0, rate);
        let part = 1.0 / io.n as f64;
        // How late the string's own filter is, in cycles: it reads that much
        // sooner. In samples it could exceed the cycle after a jump up.
        let late = self.late * hz / rate;
        let ease = part * (1.0 - (-(io.n as f64) / (HAND_S * rate)).exp());
        let hand = (mute * mute - string.hand) * ease;
        let gain = (self.gain - string.gain) * ease;
        let bends = io.params[self.p[7]].moving();
        for i in 0..io.n {
            let x = self.strike(notch);
            let x = self.burst.lp(x, burst) * (1.0 + 2.0 * (1.0 - hard));
            let st = if bends {
                io.params[self.p[7]].at(i)
            } else {
                bend
            };
            let period = string.period(tuned(io.note.hz[i], st) / rate);
            string.hand += hand;
            string.gain += gain;
            let d = period * (1.0 - late) - 1.0;
            let mut back = self.line.read_fine(d);
            if string.hand > 1e-9 {
                // The loss of a damper at a point: sin² of the partial's
                // phase there, without a change of pitch.
                let off: f64 = (HAND.iter().map(|h| h * period))
                    .map(|h| self.line.read(d - h) + self.line.read(d + h) - 2.0 * back)
                    .sum();
                back += off * string.hand / (4 * HAND.len()) as f64;
            }
            self.lp += self.loop_a * (back - self.lp);
            let y = x + self.lp * string.gain;
            self.line.push(y);
            io.out.l[i] = (y - self.dc.lp(y, dc)) * 0.7;
        }
    }
}

impl Module for Pluck {
    fn run(&mut self, io: &mut Io) {
        if let Some(mut string) = self.played.take() {
            self.played(io, &mut string);
            self.played = Some(string);
            return;
        }
        let [decay, bright, pick, release, fine, hard, ..] = self.p.map(|p| io.params[p].at(0));
        let hz = (io.note.hz[0] * (fine / 1200.0).exp2()).min(self.rate * 0.2);
        self.period = self.rate / hz;
        if io.note.on.is_some() {
            self.pick(io.params[self.p[9]].at(0));
            self.level = io.note.velocity;
        }
        let t60 = if io.note.gate {
            decay
        } else {
            decay.min(release)
        };
        self.tune(hz, bright, t60);
        let delay = self.period - self.late;
        let burst = OnePole::coef(
            (hz * (2.0 + 6.0 * hard).exp2()).min(self.rate * 0.4),
            self.rate,
        );
        let notch = (pick * self.period).round().max(1.0) as i64;
        let dc = OnePole::coef(15.0, self.rate);
        for i in 0..io.n {
            let x = self.strike(notch);
            let x = self.burst.lp(x, burst) * (1.0 + 2.0 * (1.0 - hard));
            // What was pushed last is one sample old already.
            let back = self.line.read(delay - 1.0);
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
            ParamDef::linear(
                "mute",
                (0.0, 1.0),
                0.0,
                "",
                "a hand on the string near the bridge: from open to dead, shorter and darker",
            ),
            ParamDef::linear(
                "bend_st",
                (-12.0, 12.0),
                0.0,
                "semitones",
                "bends the ringing string: a vibrato from an lfo; one note alone by its bend",
            ),
            ParamDef::linear(
                "hammer",
                (0.0, 1.0),
                0.0,
                "",
                "how hard a tied note strikes the ringing string, against a pick; 0 only moves its pitch",
            )
            .per_note(),
            ParamDef::linear(
                "evenness",
                (0.0, 1.0),
                0.0,
                "",
                "how alike equal notes are: 0 picks each partial at random, 1 all as strongly; the average stays",
            )
            .per_note(),
        ],
        ends: Ends::At(|r, held| {
            let mute = r.bounds("mute").0;
            let [decay, release] = ["decay_s", "release_s"].map(|p| muted(r.bounds(p).1, mute));
            decay.min(held + release)
        }),
        tied_strikes: |r| !still(r.bends, |p| r.bounds(p)),
        cost: |r| {
            if still(r.bends, |p| r.bounds(p)) {
                return 30.0;
            }
            let hand = if r.bounds("mute").1 > 0.0 { 60.0 } else { 0.0 };
            let (low, high) = r.bounds("bend_st");
            let bends = if low < high { 20.0 } else { 0.0 };
            58.0 + hand + bends
        },
        // The table of an even burst, as if each strike had another pitch,
        // and the reading of one cycle.
        strike: |r| {
            if r.bounds("evenness").1 <= 0.0 {
                return 0.0;
            }
            let st = r.bounds("bend_st").0 + r.bounds("fine_cents").0 / 100.0;
            let hz = (r.hz.0 * (st / 12.0).exp2()).clamp(LOWEST_HZ, r.rate * 0.2);
            let size = even(r.rate / hz, r.rate).1 as f64;
            3.0 * size * size.log2() + 40.0 * r.rate / hz
        },
        make: |s| {
            let still = still(s.bends, |p| s.bounds(p));
            Box::new(Pluck {
                line: Delay::new((s.rate / if still { 10.0 } else { 0.9 * LOWEST_HZ }) as usize),
                key: s.random,
                rate: s.rate,
                p: [
                    "decay_s",
                    "brightness",
                    "pick",
                    "release_s",
                    "fine_cents",
                    "hardness",
                    "mute",
                    "bend_st",
                    "hammer",
                    "evenness",
                ]
                .map(|p| s.param(p)),
                lp: 0.0,
                burst: OnePole::default(),
                dc: OnePole::default(),
                left: 0,
                even: vec![],
                partials: usize::MAX,
                each: 0.0,
                noise: 1.0,
                cycle: 1.0,
                period: 1.0,
                fed: 1 << 40,
                loop_a: 1.0,
                gain: 0.0,
                late: 0.0,
                level: 1.0,
                played: (!still).then(|| Played {
                    cycles: Delay::new((s.rate / (0.9 * LOWEST_HZ)) as usize),
                    now: 0.0,
                    back: 1,
                    hand: 0.0,
                    gain: 0.0,
                }),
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
