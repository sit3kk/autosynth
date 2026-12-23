use crate::dsp::{bank, classic, hermite, random_at, Wave, BANKS};
use crate::registry::*;
use std::f64::consts::TAU;

/// The parameters every pitched source has.
fn pitch_params() -> Vec<ParamDef> {
    vec![
        ParamDef::linear(
            "tune_st",
            (-60.0, 60.0),
            0.0,
            "semitones",
            "pitch against the note; modulate it for vibrato or a pitch envelope",
        ),
        ParamDef::linear("fine_cents", (-100.0, 100.0), 0.0, "cents", "fine pitch"),
        ParamDef::linear(
            "ratio",
            (0.0, 32.0),
            1.0,
            "",
            "the note's frequency times this, for FM ratios",
        )
        .per_note(),
        ParamDef::linear(
            "fixed_hz",
            (0.0, 12000.0),
            0.0,
            "Hz",
            "above 0: this frequency in place of the note's",
        )
        .per_note(),
    ]
}

/// How far a phase starts: `phase_mode` and `phase`.
fn phase_params() -> Vec<ParamDef> {
    vec![
        ParamDef::choice("phase_mode", &["reset", "free", "random"], "reset", "a note starts at `phase`; where a free-running oscillator would be; or anywhere, by the seed"),
        ParamDef::linear("phase", (0.0, 1.0), 0.0, "cycles", "where a cycle starts").fixed(),
    ]
}

fn unison_params() -> Vec<ParamDef> {
    vec![
        ParamDef::count(
            "unison",
            (1.0, 9.0),
            1.0,
            "copies played at once; keep 1 for a sub",
        ),
        ParamDef::linear(
            "detune_cents",
            (0.0, 100.0),
            12.0,
            "cents",
            "how far the outer copies are from the pitch",
        ),
        ParamDef::linear(
            "spread",
            (0.0, 1.0),
            0.0,
            "",
            "how far the copies are panned apart; above 0 the output is stereo",
        )
        .fixed(),
        ParamDef::linear(
            "drift_cents",
            (0.0, 30.0),
            0.0,
            "cents",
            "slow random pitch wander, by the seed",
        ),
    ]
}

fn stereo(r: &Reach) -> usize {
    if r.bounds("unison").1 > 1.0 && r.bounds("spread").1 > 0.0 {
        2
    } else {
        1
    }
}

/// Follows the pitch of a source.
struct Pitch {
    tune: usize,
    fine: usize,
    ratio: usize,
    fixed: usize,
}

impl Pitch {
    fn new(s: &Setup) -> Self {
        Pitch {
            tune: s.param("tune_st"),
            fine: s.param("fine_cents"),
            ratio: s.param("ratio"),
            fixed: s.param("fixed_hz"),
        }
    }

    /// The frequency of every sample.
    fn fill(&self, io: &Io, hz: &mut [f64; BLOCK]) {
        let (tune, fine) = (&io.params[self.tune], &io.params[self.fine]);
        let (ratio, fixed) = (io.params[self.ratio].at(0), io.params[self.fixed].at(0));
        let moving = tune.moving() || fine.moving();
        let of = |i: usize| ((tune.at(i) + fine.at(i) * 0.01) / 12.0).exp2();
        let mut m = of(0);
        for (i, h) in hz.iter_mut().enumerate().take(io.n) {
            if moving {
                m = of(i);
            }
            let base = if fixed > 0.0 {
                fixed
            } else {
                io.note.hz[i] * ratio
            };
            *h = base * m;
        }
    }
}

struct Copy {
    phase: f64,
    at: f64,
    pan: (f64, f64),
    key: u64,
}

/// The phases of a source and its unison copies.
struct Copies {
    copies: Vec<Copy>,
    gain: f64,
    detune: usize,
    drift: usize,
    rate: f64,
    free: bool,
    started: bool,
}

impl Copies {
    fn new(s: &Setup) -> Self {
        let n = s.number("unison") as usize;
        let mode = s.choice("phase_mode");
        let spread = s.number("spread");
        let copies = (0..n)
            .map(|k| {
                let at = if n == 1 {
                    0.0
                } else {
                    2.0 * k as f64 / (n - 1) as f64 - 1.0
                };
                let key = s.random.wrapping_add(k as u64 * 0x9E37_79B9);
                let phase = s.number("phase")
                    + if mode == 2 {
                        random_at(key, -1) * 0.5 + 0.5
                    } else {
                        k as f64 * 0.618_033_988_75
                    };
                // Neighbours in pitch go to opposite sides, and so do the two
                // copies as far above and below the note: the sides balance.
                let side = if k.min(n - 1 - k) % 2 == 0 { -at } else { at } * spread;
                Copy {
                    phase: phase.rem_euclid(1.0),
                    at,
                    pan: ((1.0 - side).min(1.0), (1.0 + side).min(1.0)),
                    key,
                }
            })
            .collect();
        Copies {
            copies,
            gain: 1.0 / (n as f64).sqrt(),
            detune: s.param("detune_cents"),
            drift: s.param("drift_cents"),
            rate: s.rate,
            free: mode == 1,
            started: false,
        }
    }

    /// Runs every copy: `wave(phase, level)` gives a sample.
    fn run(
        &mut self,
        io: &mut Io,
        hz: &[f64; BLOCK],
        stereo: bool,
        mut wave: impl FnMut(f64, f64, usize) -> f64,
    ) {
        *io.out = Buf::ZERO;
        let detune = io.params[self.detune].at(0);
        let drift = io.params[self.drift].at(0);
        let one = self.copies.len() == 1;
        for c in &mut self.copies {
            let mut cents = if one { 0.0 } else { c.at * detune };
            if drift > 0.0 {
                // A new aim every 0.4 s, reached smoothly.
                let t = io.age as f64 / self.rate / 0.4;
                let i = t.floor();
                let f = t - i;
                let f = f * f * (3.0 - 2.0 * f);
                let a = random_at(c.key ^ 0xD21F7, i as i64);
                let b = random_at(c.key ^ 0xD21F7, i as i64 + 1);
                cents += drift * (a + (b - a) * f);
            }
            let m = if cents == 0.0 {
                1.0
            } else {
                (cents / 1200.0).exp2()
            } / self.rate;
            if self.free && !self.started {
                c.phase = (c.phase + io.frame as f64 * hz[0] * m).rem_euclid(1.0);
            }
            let level = Wave::level(hz[0].max(hz[io.n - 1]) * m);
            for (i, h) in hz.iter().enumerate().take(io.n) {
                let x = wave(c.phase, level, i) * self.gain;
                if stereo {
                    io.out.l[i] += x * c.pan.0;
                    io.out.r[i] += x * c.pan.1;
                } else {
                    io.out.l[i] += x;
                }
                c.phase += h * m;
                if c.phase >= 1.0 {
                    c.phase -= c.phase.floor();
                }
            }
        }
        self.started = true;
    }
}

struct Osc {
    pitch: Pitch,
    copies: Copies,
    wave: usize,
    width: usize,
    depth: usize,
    feedback: usize,
    last: [f64; 9],
    pm: bool,
    stereo: bool,
}

impl Module for Osc {
    fn run(&mut self, io: &mut Io) {
        let mut hz = [0.0; BLOCK];
        self.pitch.fill(io, &mut hz);
        let mut pm = [0.0; BLOCK];
        if self.pm {
            for (i, p) in pm.iter_mut().enumerate().take(io.n) {
                *p = io.ports[0].l[i] * io.params[self.depth].at(i) / TAU;
            }
        }
        let bend = |p: f64, i: usize| {
            let x = p + pm[i];
            x - x.floor()
        };
        let w = classic();
        let width = &io.params[self.width];
        let feedback = &io.params[self.feedback];
        let on = self.pm;
        match self.wave {
            0 => {
                let last = &mut self.last;
                let mut k = 0;
                let n = io.n;
                self.copies.run(io, &hz, self.stereo, |p, _, i| {
                    let fb = feedback.at(i);
                    let y = (TAU * (p + pm[i]) + fb * last[k]).sin();
                    // The mean of two samples keeps the feedback from hunting.
                    if fb != 0.0 {
                        last[k] = 0.5 * (last[k] + y);
                    }
                    if i + 1 == n {
                        k += 1;
                    }
                    y
                });
            }
            1 => self.copies.run(io, &hz, self.stereo, |p, l, i| {
                w.triangle.read(if on { bend(p, i) } else { p }, l)
            }),
            2 => self.copies.run(io, &hz, self.stereo, |p, l, i| {
                w.saw.read(if on { bend(p, i) } else { p }, l)
            }),
            _ => self.copies.run(io, &hz, self.stereo, |p, l, i| {
                let p = if on { bend(p, i) } else { p };
                let q = p + width.at(i);
                w.saw.read(q - q.floor(), l) - w.saw.read(p, l)
            }),
        }
    }
}

pub(super) fn osc() -> ModuleDef {
    let mut params = vec![ParamDef::choice(
        "wave",
        &["sine", "triangle", "saw", "pulse"],
        "saw",
        "the wave; band-limited",
    )];
    params.extend(pitch_params());
    params.extend([
        ParamDef::linear(
            "width",
            (0.02, 0.98),
            0.5,
            "",
            "width of a pulse; 0.5 is a square, move it for PWM",
        ),
        ParamDef::linear(
            "pm_depth",
            (0.0, 24.0),
            0.0,
            "radians",
            "how far a source at full level on `pm` bends the phase: the FM index",
        ),
        ParamDef::linear(
            "feedback",
            (0.0, 2.0),
            0.0,
            "radians",
            "a sine bent by itself: towards a saw, then noise",
        ),
    ]);
    params.extend(phase_params());
    params.extend(unison_params());
    ModuleDef {
        id: "osc",
        group: "source",
        summary: "oscillator: sine, triangle, saw, pulse with PWM; FM through pm; unison",
        inputs: vec![
            PortDef::audio("pm", "bends the phase: connect another osc for FM")
                .optional()
                .one_channel(),
        ],
        params,
        channels: stereo,
        cost: |r| {
            let one = [16.0, 11.0, 11.0, 19.0][r.choice("wave")];
            10.0 + one * r.bounds("unison").1
        },
        make: |s| {
            Box::new(Osc {
                pitch: Pitch::new(s),
                copies: Copies::new(s),
                wave: s.choice("wave"),
                width: s.param("width"),
                depth: s.param("pm_depth"),
                feedback: s.param("feedback"),
                last: [0.0; 9],
                pm: s.inputs[0] > 0,
                stereo: s.channels == 2,
            })
        },
        ..ModuleDef::blank()
    }
}

struct Table {
    pitch: Pitch,
    copies: Copies,
    bank: &'static [Wave],
    position: usize,
    stereo: bool,
}

impl Module for Table {
    fn run(&mut self, io: &mut Io) {
        let mut hz = [0.0; BLOCK];
        self.pitch.fill(io, &mut hz);
        let pos = &io.params[self.position];
        let bank = self.bank;
        self.copies.run(io, &hz, self.stereo, |p, l, i| {
            let x = pos.at(i) * (bank.len() - 1) as f64;
            let k = (x as usize).min(bank.len() - 2);
            let f = x - k as f64;
            let (a, t) = bank[k].around(p, l);
            let (b, _) = bank[k + 1].around(p, l);
            let mix = |i: usize| a[i] + (b[i] - a[i]) * f;
            hermite(t, mix(0), mix(1), mix(2), mix(3))
        });
    }
}

pub(super) fn wavetable() -> ModuleDef {
    let mut params = vec![
        ParamDef::choice("bank", BANKS, "classic", "the waves to morph through: classic (sine, triangle, saw, square, thin pulse), vowel (a e i o u), glass (few high partials), digital (uneven spectra)"),
        ParamDef::linear("position", (0.0, 1.0), 0.0, "", "where in the bank; move it for a changing colour"),
    ];
    params.extend(pitch_params());
    params.extend(phase_params());
    params.extend(unison_params());
    ModuleDef {
        id: "wavetable",
        group: "source",
        summary: "oscillator that morphs smoothly through a bank of computed waves",
        params,
        channels: stereo,
        cost: |r| 10.0 + 19.0 * r.bounds("unison").1,
        make: |s| {
            Box::new(Table {
                pitch: Pitch::new(s),
                copies: Copies::new(s),
                bank: bank(s.choice("bank")),
                position: s.param("position"),
                stereo: s.channels == 2,
            })
        },
        ..ModuleDef::blank()
    }
}

struct Noise {
    color: usize,
    density: usize,
    key: u64,
    rate: f64,
    over: f64,
    poles: [f64; 6],
    channels: usize,
    state: [[f64; 6]; 2],
}

impl Module for Noise {
    fn run(&mut self, io: &mut Io) {
        let up = self.over.sqrt();
        for c in 0..self.channels {
            let key = self.key.wrapping_add(c as u64 * 0x51_7C_C1);
            let s = &mut self.state[c];
            let out = io.out.ch_mut(c);
            for (i, o) in out.iter_mut().enumerate().take(io.n) {
                let w = random_at(key, (io.age + i as u64) as i64);
                *o = match self.color {
                    0 => w * 0.6 * up,
                    1 => {
                        // One pole every two octaves, each 6 dB under the one
                        // below in level: -3 dB an octave.
                        let mut sum = 0.0;
                        for (k, (s, a)) in s.iter_mut().zip(&self.poles).enumerate() {
                            *s += a * (w - *s);
                            sum += *s * (32.0 / (1u32 << k) as f64);
                        }
                        sum * 0.13 * (self.rate / 96_000.0).sqrt() * 2.0
                    }
                    2 => {
                        s[0] += self.poles[1] * (w - s[0]);
                        s[0] * 20.0 * (self.rate / 96_000.0).sqrt()
                    }
                    _ => {
                        let p = io.params[self.density].at(i) / self.rate;
                        if (w * 0.5 + 0.5) < p {
                            random_at(key ^ 0xD05, (io.age + i as u64) as i64) * self.over
                        } else {
                            0.0
                        }
                    }
                };
            }
        }
    }
}

pub(super) fn noise() -> ModuleDef {
    ModuleDef {
        id: "noise",
        group: "source",
        summary: "noise by the seed: white, pink, brown, or dust (single clicks)",
        params: vec![
            ParamDef::choice(
                "color",
                &["white", "pink", "brown", "dust"],
                "white",
                "the spectrum: even, -3 dB or -6 dB an octave, or random clicks",
            ),
            ParamDef::log(
                "density",
                (0.5, 4000.0),
                20.0,
                "clicks/s",
                "how many clicks dust has",
            ),
            ParamDef::switch("stereo", false, "a different noise on each side"),
        ],
        channels: |r| if r.switch("stereo") { 2 } else { 1 },
        cost: |r| {
            let one = [4.0, 14.0, 6.0, 5.0][r.choice("color")];
            one * if r.switch("stereo") { 2.0 } else { 1.0 }
        },
        make: |s| {
            Box::new(Noise {
                color: s.choice("color"),
                density: s.param("density"),
                key: s.random,
                rate: s.rate,
                over: s.oversample,
                poles: std::array::from_fn(|k| {
                    let hz = 10.0 * 4f64.powi(k as i32);
                    1.0 - (-TAU * (hz / s.rate).min(0.45)).exp()
                }),
                channels: s.channels,
                state: [[0.0; 6]; 2],
            })
        },
        ..ModuleDef::blank()
    }
}

struct Grain {
    phase: f64,
    ratio: f64,
    t: f64,
    step: f64,
    place: f64,
    pan: (f64, f64),
}

struct Grains {
    pitch: Pitch,
    bank: &'static [Wave],
    p: [usize; 6],
    key: u64,
    rate: f64,
    live: Vec<Grain>,
    count: i64,
    wait: f64,
    stereo: bool,
}

/// The most grains at once.
const GRAINS: usize = 32;

impl Module for Grains {
    fn run(&mut self, io: &mut Io) {
        let mut hz = [0.0; BLOCK];
        self.pitch.fill(io, &mut hz);
        let [density, size, position, scatter, jitter, spread] = self.p;
        *io.out = Buf::ZERO;
        for (i, hz) in hz.iter().enumerate().take(io.n) {
            self.wait -= 1.0;
            if self.wait <= 0.0 {
                let r = |k: i64| random_at(self.key, self.count * 8 + k);
                let v = |p: usize| io.params[p].at(i);
                let every = self.rate / v(density);
                let len = (v(size) * 0.001 * self.rate).min(every * (GRAINS - 2) as f64);
                self.wait += every * (1.0 + 0.7 * r(0));
                self.wait = self.wait.max(1.0);
                if self.live.len() < GRAINS {
                    let side = r(1) * v(spread);
                    self.live.push(Grain {
                        phase: r(2) * 0.5 + 0.5,
                        ratio: (r(3) * v(jitter) / 1200.0).exp2(),
                        t: 0.0,
                        step: 1.0 / len.max(16.0),
                        place: (v(position) + r(4) * v(scatter)).clamp(0.0, 1.0),
                        pan: ((1.0 - side).min(1.0), (1.0 + side).min(1.0)),
                    });
                }
                self.count += 1;
            }
            let (mut l, mut r) = (0.0, 0.0);
            for g in &mut self.live {
                let dt = hz * g.ratio / self.rate;
                let x = g.place * (self.bank.len() - 1) as f64;
                let wave = &self.bank[(x + 0.5) as usize];
                // A window of -4t(t-1), squared: soft at both ends.
                let w = 4.0 * g.t * (1.0 - g.t);
                let y = wave.read(g.phase, Wave::level(dt)) * w * w;
                l += y * g.pan.0;
                r += y * g.pan.1;
                g.phase += dt;
                g.phase -= g.phase.floor();
                g.t += g.step;
            }
            self.live.retain(|g| g.t < 1.0);
            io.out.l[i] = if self.stereo { l } else { 0.5 * (l + r) } * 0.5;
            io.out.r[i] = r * 0.5;
        }
    }
}

pub(super) fn grains() -> ModuleDef {
    let mut params = vec![
        ParamDef::choice("bank", BANKS, "glass", "the waves a grain is cut from"),
        ParamDef::log(
            "density",
            (1.0, 200.0),
            20.0,
            "grains/s",
            "how many grains start",
        ),
        ParamDef::log(
            "size_ms",
            (5.0, 1000.0),
            120.0,
            "ms",
            "how long a grain lasts; at most 30 sound at once",
        ),
        ParamDef::linear(
            "position",
            (0.0, 1.0),
            0.5,
            "",
            "where in the bank grains come from",
        ),
        ParamDef::linear(
            "scatter",
            (0.0, 1.0),
            0.3,
            "",
            "how far from there, at random",
        ),
        ParamDef::linear(
            "jitter_cents",
            (0.0, 1200.0),
            8.0,
            "cents",
            "random pitch of each grain",
        ),
        ParamDef::linear(
            "spread",
            (0.0, 1.0),
            0.6,
            "",
            "random place of each grain between left and right",
        )
        .fixed(),
    ];
    params.extend(pitch_params());
    ModuleDef {
        id: "grains",
        group: "source",
        summary: "a cloud of short overlapping grains of computed waves, for textures",
        params,
        channels: |r| if r.bounds("spread").1 > 0.0 { 2 } else { 1 },
        cost: |r| {
            let at_once = r.bounds("density").1 * r.bounds("size_ms").1 * 0.001;
            20.0 + 22.0 * at_once.min(GRAINS as f64)
        },
        make: |s| {
            Box::new(Grains {
                pitch: Pitch::new(s),
                bank: bank(s.choice("bank")),
                p: [
                    "density",
                    "size_ms",
                    "position",
                    "scatter",
                    "jitter_cents",
                    "spread",
                ]
                .map(|p| s.param(p)),
                key: s.random,
                rate: s.rate,
                live: Vec::with_capacity(GRAINS),
                count: 0,
                wait: 0.0,
                stereo: s.channels == 2,
            })
        },
        ..ModuleDef::blank()
    }
}
