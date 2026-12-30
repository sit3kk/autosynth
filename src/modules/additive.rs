use super::oscillators::{phase_params, pitch_params, Pitch};
use super::tables::{keys, Around};
use crate::dsp::{db, random_at};
use crate::patch::{limits, midi_hz, Partial, PartialTable};
use crate::registry::*;
use std::f64::consts::TAU;
use std::sync::Arc;

/// Partials worked on together.
const LANE: usize = 8;
/// Where a partial begins to fade and where it is gone, in times the output
/// rate: above it, what oversampling leaves would fold back.
const FADE: (f64, f64) = (0.45, 0.49);
/// dB of a doubling.
const OCTAVE_DB: f64 = 6.020_599_913_279_624;
/// A partial that has decayed this far is over.
const OVER: f64 = 1e-6;
/// Under this level, in dB of a sine `osc`, a bank that [`drops`] lets a
/// partial go.
const FLOOR_DB: f64 = -100.0;
/// The most partials that 0.1.0 took.
const PLAIN: usize = 64;
/// The lowest `inharmonicity`, which is none.
const HARMONIC: f64 = 1e-7;
/// Seconds in which a new note of a sounding voice brings the partials back.
const RISE: f64 = 0.005;
/// How far the voice follows the last partial, in times its decay: to -90 dB.
const TAIL: f64 = 1.5;

/// One slow random line between -1 and 1.
struct Wander {
    key: u64,
    /// Where in its first stretch it starts.
    from: f64,
    stretch: i64,
    a: f64,
    b: f64,
}

impl Wander {
    fn new(key: u64) -> Self {
        Wander {
            key,
            from: random_at(key, -1) * 0.5 + 0.5,
            stretch: 0,
            a: random_at(key, 0),
            b: random_at(key, 1),
        }
    }

    fn at(&mut self, turns: f64) -> f64 {
        let t = turns + self.from;
        let k = t as i64;
        if k != self.stretch {
            self.stretch = k;
            self.a = random_at(self.key, k);
            self.b = random_at(self.key, k + 1);
        }
        let f = t - k as f64;
        self.a + (self.b - self.a) * f * f * (3.0 - 2.0 * f)
    }
}

/// What does not change of a partial, and where it stands.
struct Voice {
    /// Its place in the list.
    number: usize,
    partial: Partial,
    /// Its ratio, in octaves.
    octave: f64,
    /// Its level before `tilt_db`, in doublings.
    level: f64,
    odd: bool,
    /// The share of its slow part at the start.
    share: f64,
    /// The highest its level can be, without the decay.
    loudest: f64,
    /// For how long it is heard at most, in seconds.
    life: f64,
    /// Its sine, on the way from one lane to another.
    sine: [f64; 6],
    detune: f64,
    wander: Wander,
    /// The ratio with `stretch`, `detune_cents` and `inharmonicity`.
    tuned: f64,
    /// The level with all that sets it but the decay.
    gain: f64,
    /// Doublings of the level it loses a sample, and its factor for a block.
    fall: f64,
    fall_block: f64,
    env: f64,
    /// The same of the slow part.
    slow_fall: f64,
    slow_fall_block: f64,
    slow_env: f64,
    /// Samples until it is at its level: at a new note, or after its attack.
    rise: f64,
}

impl Voice {
    fn set(&mut self, p: Partial, most: &Most) {
        self.partial = p;
        self.octave = p.ratio.log2();
        self.level = p.level_db / OCTAVE_DB;
        self.share = p.share();
        self.loudest = (most.level(&p) / OCTAVE_DB).exp2();
    }

    /// Sets how long it takes to its level, in seconds of `rate` samples: its
    /// attack, unless it stays under `floor`.
    fn climb(&mut self, least: f64, floor: f64, rate: f64) {
        let heard = self.loudest >= floor;
        let attack = if heard { self.partial.attack_s() } else { 0.0 };
        self.rise = attack.max(least) * rate;
    }

    /// Its level against its highest.
    fn left(&self) -> f64 {
        self.env * (1.0 - self.share) + self.slow_env * self.share
    }
}

/// How far down a partial goes in a block of `n` samples.
fn fallen(fall: f64, block: f64, n: usize) -> f64 {
    if n == BLOCK {
        block
    } else {
        (-fall * n as f64).exp2()
    }
}

/// The running sines of [`LANE`] partials: each a point on the unit circle
/// and its turn from one sample to the next.
#[derive(Clone, Copy)]
struct Lane {
    re: [f64; LANE],
    im: [f64; LANE],
    cos: [f64; LANE],
    sin: [f64; LANE],
    hz: [f64; LANE],
    amp: [f64; LANE],
    /// The turn of a whole block, and the frequencies it is for.
    leap: ([f64; LANE], [f64; LANE]),
    leap_hz: [f64; LANE],
}

impl Lane {
    const ZERO: Lane = Lane {
        re: [1.0; LANE],
        im: [0.0; LANE],
        cos: [1.0; LANE],
        sin: [0.0; LANE],
        hz: [0.0; LANE],
        amp: [0.0; LANE],
        leap: ([1.0; LANE], [0.0; LANE]),
        leap_hz: [0.0; LANE],
    };

    /// What a partial takes along to another lane.
    fn parts(&mut self) -> [&mut [f64; LANE]; 6] {
        [
            &mut self.re,
            &mut self.im,
            &mut self.cos,
            &mut self.sin,
            &mut self.hz,
            &mut self.amp,
        ]
    }

    /// Adds `n` samples to `mix` on the way to `amp`. With `BEND`, the turn
    /// itself turns by `(c, s)` before each sample.
    fn run<const BEND: bool>(
        &mut self,
        mix: &mut [[f64; LANE]; BLOCK],
        n: usize,
        amp: &[f64; LANE],
        (c, s): (&[f64; LANE], &[f64; LANE]),
    ) {
        let mut x = *self;
        let mut step = [0.0; LANE];
        for j in 0..LANE {
            step[j] = (amp[j] - x.amp[j]) / n as f64;
        }
        for (i, mix) in mix.iter_mut().enumerate().take(n) {
            let t = (i + 1) as f64;
            for j in 0..LANE {
                mix[j] += x.im[j] * (x.amp[j] + step[j] * t);
                if BEND {
                    let cos = x.cos[j] * c[j] - x.sin[j] * s[j];
                    x.sin[j] = x.cos[j] * s[j] + x.sin[j] * c[j];
                    x.cos[j] = cos;
                }
                let re = x.re[j] * x.cos[j] - x.im[j] * x.sin[j];
                x.im[j] = x.re[j] * x.sin[j] + x.im[j] * x.cos[j];
                x.re[j] = re;
            }
        }
        // Rounding must not move them off the circle.
        for j in 0..LANE {
            let g = 1.5 - 0.5 * (x.re[j] * x.re[j] + x.im[j] * x.im[j]);
            self.re[j] = x.re[j] * g;
            self.im[j] = x.im[j] * g;
            if BEND {
                let g = 1.5 - 0.5 * (x.cos[j] * x.cos[j] + x.sin[j] * x.sin[j]);
                self.cos[j] = x.cos[j] * g;
                self.sin[j] = x.sin[j] * g;
            }
        }
        self.amp = *amp;
    }

    /// The same for a whole block at a frequency that stays, in half the
    /// time: each sample of a sine comes from the two before it.
    fn hold(&mut self, mix: &mut [[f64; LANE]; BLOCK], amp: &[f64; LANE], rate: f64) {
        if self.leap_hz != self.hz {
            self.leap_hz = self.hz;
            for j in 0..LANE {
                let turn = TAU * self.hz[j] * BLOCK as f64 / rate;
                (self.leap.1[j], self.leap.0[j]) = turn.sin_cos();
            }
        }
        let x = *self;
        let (mut now, mut before) = (x.im, [0.0; LANE]);
        let (mut twice, mut level, mut step) = ([0.0; LANE], x.amp, [0.0; LANE]);
        for j in 0..LANE {
            before[j] = x.im[j] * x.cos[j] - x.re[j] * x.sin[j];
            twice[j] = 2.0 * x.cos[j];
            step[j] = (amp[j] - x.amp[j]) / BLOCK as f64;
        }
        for mix in mix.iter_mut() {
            for j in 0..LANE {
                level[j] += step[j];
                mix[j] += now[j] * level[j];
                let next = twice[j] * now[j] - before[j];
                before[j] = now[j];
                now[j] = next;
            }
        }
        let (c, s) = &x.leap;
        for j in 0..LANE {
            let (re, im) = (
                x.re[j] * c[j] - x.im[j] * s[j],
                x.re[j] * s[j] + x.im[j] * c[j],
            );
            let g = 1.5 - 0.5 * (re * re + im * im);
            (self.re[j], self.im[j]) = (re * g, im * g);
        }
        self.amp = *amp;
    }
}

/// Whether a bank lets partials go one by one as they die away, and sorts
/// them by how long they last. A patch that 0.1.0 could read has none of what
/// is asked for here: its partials stay in their order, so that their sum is
/// the same to the last bit.
fn drops(list: &[Partial]) -> bool {
    list.len() > PLAIN || list.iter().any(|p| p.slow_s.is_some())
}

/// The ends of what the parameters can make of a partial.
struct Most {
    tilt: (f64, f64),
    stretch: (f64, f64),
    detune: f64,
    motion: f64,
    decay: f64,
    damping: f64,
}

impl Most {
    fn new(bounds: impl Fn(&str) -> (f64, f64)) -> Self {
        Most {
            tilt: bounds("tilt_db"),
            stretch: bounds("stretch"),
            detune: bounds("detune_cents").1,
            motion: bounds("motion_db").1,
            decay: bounds("decay_s").1,
            damping: bounds("damping").0,
        }
    }

    /// The highest level of a partial, in dB.
    fn level(&self, p: &Partial) -> f64 {
        let octave = p.ratio.log2();
        p.level_db + (octave * self.tilt.0).max(octave * self.tilt.1) + self.motion
    }

    /// The seconds until a partial is under [`FLOOR_DB`], at most; none when
    /// it lies over `top` at a pitch of `hz`.
    fn life(&self, p: &Partial, hz: f64, top: f64) -> f64 {
        let octave = p.ratio.log2();
        let place = (octave * self.stretch.0).min(octave * self.stretch.1);
        if hz * (place - self.detune / 1200.0).exp2() >= top {
            return 0.0;
        }
        let over = self.level(p) - FLOOR_DB;
        let after = |t: f64, over: f64| match over {
            x if x <= 0.0 => 0.0,
            _ if Partial::holds(t) => f64::INFINITY,
            x => t * x / 60.0,
        };
        let fast = match p.decay_s {
            Some(t) => t,
            None if Partial::holds(self.decay) => self.decay,
            None => self.decay / damped(self.damping, p.ratio),
        };
        let rings = match p.slow_s {
            None => after(fast, over),
            // Where both are left, they add up.
            Some(slow) => {
                let share = 20.0 * (1.0 - p.share()).log10();
                let over = over + OCTAVE_DB;
                after(fast, over + share).max(after(slow, over + p.slow_db.unwrap_or(0.0)))
            }
        };
        if rings > 0.0 {
            p.attack_s() + rings
        } else {
            0.0
        }
    }
}

/// How many times faster than the partial at the pitch one dies.
fn damped(damping: f64, ratio: f64) -> f64 {
    1.0 + damping * 2.0 * (ratio - 1.0).max(0.0)
}

/// The partials of the lanes that sound.
fn awake<'a>(voices: &'a mut [Voice], awake: &'a [bool]) -> impl Iterator<Item = &'a mut Voice> {
    let lanes = voices.chunks_mut(LANE).zip(awake);
    lanes.filter(|(_, awake)| **awake).flat_map(|(v, _)| v)
}

struct Additive {
    pitch: Pitch,
    voices: Vec<Voice>,
    lanes: Vec<Lane>,
    /// Whether it [`drops`], and the lanes in which a partial is left.
    drops: bool,
    awake: Vec<bool>,
    /// The lists its partials are taken from at each new note, if any.
    tables: Arc<[PartialTable]>,
    /// [`FLOOR_DB`] as a factor.
    floor: f64,
    most: Most,
    inharmonicity: usize,
    tilt: usize,
    odd_even: usize,
    stretch: usize,
    detune: usize,
    decay: usize,
    damping: usize,
    motion: usize,
    motion_hz: usize,
    phase: f64,
    mode: usize,
    key: u64,
    rate: f64,
    /// The output rate.
    heard: f64,
    /// Stretches of the slow lines since the voice began.
    turns: f64,
    /// The values the parts of `voices` were worked out from.
    tuned: [f64; 3],
    levels: [f64; 2],
    decays: [f64; 2],
}

/// The partials of the longest table; `None` without tables.
fn most_partials(tables: &[PartialTable]) -> Option<usize> {
    tables.iter().map(|t| t.level_db.len()).max()
}

/// The level of a partial that no table around a note has: under
/// [`FLOOR_DB`], whatever is added.
const LACKING_DB: f64 = -1000.0;

/// The partials of a patch: its list, or a row of harmonics.
fn listed(list: &[Partial], count: usize) -> Vec<Partial> {
    if !list.is_empty() {
        return list.to_vec();
    }
    let row = (1..=count).map(|k| Partial {
        level_db: -OCTAVE_DB * (k as f64).log2(),
        ..Partial::at(k as f64)
    });
    row.collect()
}

impl Additive {
    fn new(s: &Setup) -> Self {
        let tables = s.tables("tables");
        let list = match most_partials(&tables) {
            // They are set when the first note is known.
            Some(n) => (1..=n).map(|k| Partial::at(k as f64)).collect(),
            None => listed(s.partials("partials"), s.number("count") as usize),
        };
        let most = Most::new(|p| s.bounds(p));
        let voices: Vec<Voice> = list
            .iter()
            .enumerate()
            .map(|(k, p)| Voice {
                number: k,
                partial: *p,
                octave: p.ratio.log2(),
                level: p.level_db / OCTAVE_DB,
                odd: k % 2 == 0,
                share: p.share(),
                loudest: (most.level(p) / OCTAVE_DB).exp2(),
                life: 0.0,
                sine: [0.0; 6],
                // The first keeps the note in tune.
                detune: if k == 0 {
                    0.0
                } else {
                    random_at(s.song_random ^ 0xDE7E, k as i64)
                },
                wander: Wander::new(s.random.wrapping_add((k as u64 + 1) * 0x9E37_79B9)),
                tuned: 0.0,
                gain: 0.0,
                fall: 0.0,
                fall_block: 1.0,
                env: 1.0,
                slow_fall: 0.0,
                slow_fall_block: 1.0,
                slow_env: 1.0,
                rise: 0.0,
            })
            .collect();
        Additive {
            pitch: Pitch::new(s),
            lanes: vec![Lane::ZERO; voices.len().div_ceil(LANE)],
            drops: !tables.is_empty() || drops(&list),
            tables,
            floor: db(FLOOR_DB),
            awake: vec![true; voices.len().div_ceil(LANE)],
            voices,
            most,
            inharmonicity: s.param("inharmonicity"),
            tilt: s.param("tilt_db"),
            odd_even: s.param("odd_even"),
            stretch: s.param("stretch"),
            detune: s.param("detune_cents"),
            decay: s.param("decay_s"),
            damping: s.param("damping"),
            motion: s.param("motion_db"),
            motion_hz: s.param("motion_hz"),
            phase: s.number("phase"),
            mode: s.choice("phase_mode"),
            key: s.random,
            rate: s.rate,
            heard: s.rate / s.oversample,
            turns: 0.0,
            tuned: [f64::NAN; 3],
            levels: [f64::NAN; 2],
            decays: [f64::NAN; 2],
        }
    }

    /// Works out what the parameters at sample `i` make of each partial.
    fn follow(&mut self, io: &Io, i: usize) {
        let of = |p: usize| io.params[p].at(i);
        let now = [of(self.stretch), of(self.detune), of(self.inharmonicity)];
        if now != self.tuned {
            self.tuned = now;
            let b = now[2];
            for v in awake(&mut self.voices, &self.awake) {
                v.tuned = (v.octave * now[0] + v.detune * now[1] / 1200.0).exp2();
                // A logarithm and back leaves the lowest just off it.
                if b > HARMONIC * 1.001 {
                    v.tuned *= ((1.0 + b * v.partial.ratio.powi(2)) / (1.0 + b)).sqrt();
                }
            }
        }
        let now = [of(self.tilt), of(self.odd_even)];
        let motion = of(self.motion);
        if now != self.levels || motion > 0.0 {
            // After the last block with motion they are worked out once more.
            self.levels = if motion > 0.0 { [f64::NAN; 2] } else { now };
            for v in awake(&mut self.voices, &self.awake) {
                let mut level = v.level + v.octave * now[0] / OCTAVE_DB;
                if motion > 0.0 {
                    level += v.wander.at(self.turns) * motion / OCTAVE_DB;
                }
                let left = if v.odd { 1.0 + now[1] } else { 1.0 - now[1] };
                v.gain = level.exp2() * left.min(1.0);
            }
        }
        let now = [of(self.decay), of(self.damping)];
        if now != self.decays {
            self.decays = now;
            for v in awake(&mut self.voices, &self.awake) {
                let mut t = v.partial.decay_s.unwrap_or(now[0]);
                v.fall = 0.0;
                if !Partial::holds(t) {
                    if v.partial.decay_s.is_none() {
                        t /= damped(now[1], v.partial.ratio);
                    }
                    v.fall = 60.0 / OCTAVE_DB / (t * self.rate);
                }
                v.fall_block = (-v.fall * BLOCK as f64).exp2();
                v.slow_fall = 0.0;
                if let Some(t) = v.partial.slow_s.filter(|t| !Partial::holds(*t)) {
                    v.slow_fall = 60.0 / OCTAVE_DB / (t * self.rate);
                    v.slow_fall_block = (-v.slow_fall * BLOCK as f64).exp2();
                }
            }
        }
    }

    /// The frequency and the level of partial `k` at a pitch.
    fn aim(&self, k: usize, hz: f64) -> (f64, f64) {
        let v = &self.voices[k];
        let (hz, top) = (hz * v.tuned, FADE.1 * self.heard);
        if hz >= top {
            return (top, 0.0);
        }
        let x = (hz / self.heard - FADE.0) / (FADE.1 - FADE.0);
        let x = x.max(0.0);
        (hz, v.gain * v.left() * (1.0 - x * x * (3.0 - 2.0 * x)))
    }

    /// Takes the partials of a new note from the tables.
    fn strike(&mut self, io: &Io) {
        let list = Around::new(&self.tables, io.note.midi, io.note.velocity);
        for v in &mut self.voices {
            let p = list.partial(v.number).unwrap_or(Partial {
                level_db: LACKING_DB,
                ..v.partial
            });
            v.set(p, &self.most);
        }
    }

    /// The level under which a partial is let go.
    fn least(&self) -> f64 {
        if self.drops {
            self.floor
        } else {
            0.0
        }
    }

    /// Those that end together share a lane, which then costs nothing.
    fn arrange(&mut self, hz: f64) {
        for (k, v) in self.voices.iter_mut().enumerate() {
            v.life = self.most.life(&v.partial, hz, FADE.1 * self.heard);
            v.sine = self.lanes[k / LANE].parts().map(|x| x[k % LANE]);
        }
        let order = |a: &Voice, b: &Voice| b.life.total_cmp(&a.life).then(a.number.cmp(&b.number));
        self.voices.sort_unstable_by(order);
        for (k, v) in self.voices.iter().enumerate() {
            for (x, own) in self.lanes[k / LANE].parts().into_iter().zip(v.sine) {
                x[k % LANE] = own;
            }
        }
    }

    fn start(&mut self, io: &Io, hz: f64) {
        if !self.tables.is_empty() {
            self.strike(io);
        }
        let floor = self.least();
        for v in &mut self.voices {
            v.climb(0.0, floor, self.rate);
            if v.rise > 0.0 {
                (v.env, v.slow_env) = (0.0, 0.0);
            }
        }
        if self.drops {
            self.arrange(hz);
        }
        self.follow(io, 0);
        for k in 0..self.voices.len() {
            let (f, amp) = self.aim(k, hz);
            let phase = match self.mode {
                1 => self.phase * self.voices[k].partial.ratio + io.frame as f64 * f / self.rate,
                2 => random_at(self.key, self.voices[k].number as i64) * 0.5 + 0.5,
                _ => self.phase * self.voices[k].partial.ratio,
            };
            let l = &mut self.lanes[k / LANE];
            let j = k % LANE;
            (l.im[j], l.re[j]) = (TAU * phase.rem_euclid(1.0)).sin_cos();
            (l.sin[j], l.cos[j]) = (TAU * f / self.rate).sin_cos();
            l.hz[j] = f;
            l.amp[j] = amp;
        }
    }

    fn decay(&mut self, n: usize) {
        for (lane, awake) in self.voices.chunks_mut(LANE).zip(&mut self.awake) {
            if !*awake {
                continue;
            }
            let mut left = false;
            for v in lane {
                if v.rise > 0.0 {
                    let back = (n as f64 / v.rise).min(1.0);
                    v.rise = (v.rise - n as f64).max(0.0);
                    v.env += (1.0 - v.env) * back;
                    v.slow_env += (1.0 - v.slow_env) * back;
                } else {
                    if v.fall > 0.0 && v.env > 0.0 {
                        v.env *= fallen(v.fall, v.fall_block, n);
                        if v.env < OVER {
                            v.env = 0.0;
                        }
                    }
                    if v.slow_fall > 0.0 {
                        v.slow_env *= fallen(v.slow_fall, v.slow_fall_block, n);
                    }
                    if self.drops && v.loudest * v.left() < self.floor {
                        (v.env, v.slow_env) = (0.0, 0.0);
                    }
                }
                left |= v.left() > 0.0;
            }
            *awake = left || !self.drops;
        }
    }
}

impl Module for Additive {
    fn restart(&mut self, key: u64, _: f64) -> bool {
        self.key = key;
        self.turns = 0.0;
        self.awake.fill(true);
        self.lanes.fill(Lane::ZERO);
        self.tuned = [f64::NAN; 3];
        self.levels = [f64::NAN; 2];
        self.decays = [f64::NAN; 2];
        for v in &mut self.voices {
            v.env = 1.0;
            v.slow_env = 1.0;
            v.wander = Wander::new(key.wrapping_add((v.number as u64 + 1) * 0x9E37_79B9));
        }
        true
    }

    fn run(&mut self, io: &mut Io) {
        let n = io.n;
        let mut hz = [0.0; BLOCK];
        self.pitch.fill(io, &mut hz);
        let mut struck = false;
        if io.age == 0 {
            self.start(io, hz[0]);
        } else if io.note.on.is_some() {
            if self.drops {
                // What fell asleep has missed what moved since.
                self.awake.fill(true);
                self.tuned = [f64::NAN; 3];
                self.levels = [f64::NAN; 2];
                self.decays = [f64::NAN; 2];
            }
            if !self.tables.is_empty() {
                struck = true;
                for v in &mut self.voices {
                    v.env = v.gain * v.left();
                }
                self.strike(io);
            }
            let floor = self.least();
            for v in &mut self.voices {
                v.climb(RISE, floor, self.rate);
            }
            if self.drops {
                self.arrange(hz[0]);
            }
        }
        self.turns += io.params[self.motion_hz].at(n - 1) * n as f64 / self.rate;
        self.follow(io, n - 1);
        if struck {
            // Each goes on from the level it has to that of its new note.
            for v in &mut self.voices {
                v.env = if v.gain > 0.0 { v.env / v.gain } else { 0.0 };
                v.slow_env = v.env;
                // An attack is a way up.
                if v.env > 1.0 {
                    v.rise = RISE * self.rate;
                }
            }
        }
        self.decay(n);

        let mut mix = [[0.0; LANE]; BLOCK];
        for lane in 0..self.lanes.len() {
            if !self.awake[lane] && self.lanes[lane].amp == [0.0; LANE] {
                continue;
            }
            let from = lane * LANE;
            let (mut to, mut amp) = ([0.0; LANE], [0.0; LANE]);
            for j in 0..LANE.min(self.voices.len() - from) {
                (to[j], amp[j]) = self.aim(from + j, hz[n - 1]);
            }
            let l = &mut self.lanes[lane];
            if self.drops {
                if amp == [0.0; LANE] && l.amp == amp {
                    continue;
                }
                if to == l.hz && n == BLOCK {
                    l.hold(&mut mix, &amp, self.rate);
                    continue;
                }
            }
            if to == l.hz {
                if amp != [0.0; LANE] || l.amp != amp {
                    l.run::<false>(&mut mix, n, &amp, (&amp, &amp));
                }
                continue;
            }
            // The frequency goes straight to where it is at the end.
            let mut bend = [0.0; LANE];
            for j in 0..LANE {
                bend[j] = TAU * (to[j] - l.hz[j]) / (self.rate * n as f64);
            }
            let (s, c) = turn(&bend);
            l.run::<true>(&mut mix, n, &amp, (&c, &s));
            l.hz = to;
        }
        for (o, m) in io.out.l.iter_mut().zip(&mix).take(n) {
            *o = m.iter().sum();
        }
    }
}

/// Sines and cosines of angles that are small unless the pitch jumps.
fn turn(x: &[f64; LANE]) -> ([f64; LANE], [f64; LANE]) {
    let (mut s, mut c) = ([0.0; LANE], [0.0; LANE]);
    if x.iter().all(|x| x.abs() < 0.01) {
        for j in 0..LANE {
            let q = x[j] * x[j];
            s[j] = x[j] * (1.0 - q / 6.0 * (1.0 - q / 20.0 * (1.0 - q / 42.0)));
            c[j] = 1.0 - q / 2.0 * (1.0 - q / 12.0 * (1.0 - q / 30.0));
        }
    } else {
        for j in 0..LANE {
            (s[j], c[j]) = x[j].sin_cos();
        }
    }
    (s, c)
}

pub(super) fn additive() -> ModuleDef {
    let mut params = vec![
        ParamDef {
            id: "partials",
            holds: Holds::Partials,
            audio_rate: false,
            moves: Moves::Fixed,
            help: "up to 128 sines, each a `ratio` to the pitch, a `level_db` (0 is as loud as a sine `osc`) and, if it needs one, an `attack_ms` in which it rises and a `decay_s` of its own; `slow_s` and `slow_db` add a second, slower decay, as strings have; left out, a row of harmonics",
        },
        ParamDef {
            id: "tables",
            holds: Holds::Tables,
            audio_rate: false,
            moves: Moves::Fixed,
            help: "lists of up to 128 partials, each taken at a `key` and a `velocity`, with a column of numbers for each field of `partials`: `level_db` and, if need be, `ratio` (left out, 1, 2, 3 and on), `attack_ms`, `decay_s`, `slow_s` and `slow_db`. A new note takes what lies between those around it, partial by partial, and keeps it whatever bends; used in place of `partials`",
        },
        ParamDef::count("count", (1.0, limits::PARTIALS as f64), 32.0, "harmonics of the row, each at 1/n of the first as in a saw"),
        ParamDef::linear(
            "tilt_db",
            (-24.0, 6.0),
            0.0,
            "dB",
            "added to the level for every octave above the pitch",
        ),
        ParamDef::linear(
            "odd_even",
            (-1.0, 1.0),
            0.0,
            "",
            "at 1 only the odd partials are left, hollow; at -1 only the even; counted along the list",
        ),
        ParamDef::linear(
            "stretch",
            (0.7, 1.3),
            1.0,
            "",
            "the partials pushed together or apart: the power of their ratios",
        ),
        ParamDef::log(
            "inharmonicity",
            (HARMONIC, 0.1),
            HARMONIC,
            "",
            "how stiff the string is: B in n × sqrt(1 + B n²), which takes the place of each ratio n, with the partial at the pitch kept there; at its lowest there is none. A route from `note.key` lets it rise with the key",
        )
        .per_note(),
        ParamDef::linear(
            "detune_cents",
            (0.0, 100.0),
            0.0,
            "cents",
            "how far the partials, except the first, are detuned at random by the seed; the same in every note",
        ),
        ParamDef::log(
            "decay_s",
            Partial::DECAY_S,
            Partial::DECAY_S.1,
            "s",
            "how long the partial at the pitch rings, to -60 dB; at 100 all hold",
        ),
        ParamDef::linear(
            "damping",
            (0.0, 1.0),
            0.3,
            "",
            "how much faster the high partials die",
        ),
        ParamDef::linear(
            "motion_db",
            (0.0, 24.0),
            0.0,
            "dB",
            "how far the level of each partial wanders up and down by itself, by the seed",
        ),
        ParamDef::log("motion_hz", (0.01, 10.0), 0.3, "Hz", "how often it takes a new aim"),
    ];
    params.extend(pitch_params());
    params.extend(phase_params());
    ModuleDef {
        id: "additive",
        group: "source",
        summary: "up to 128 sines, harmonic, listed or listed for several keys and velocities, with tilt, stretch, the stiffness of a string, detune, an attack and one or two decays of each and a slow motion",
        params,
        ends: Ends::At(|r, _| {
            if !r.tables("tables").is_empty() {
                return longest(r);
            }
            let list = listed(r.partials("partials"), r.bounds("count").1 as usize);
            if drops(&list) {
                let most = Most::new(|p| r.bounds(p));
                let lives = list.iter().map(|p| most.life(p, 0.0, f64::INFINITY));
                return lives.fold(0.0, f64::max);
            }
            let of = |p: &Partial| match p.decay_s.unwrap_or(r.bounds("decay_s").1) {
                t if Partial::holds(t) => f64::INFINITY,
                t => p.attack_s() + t * TAIL,
            };
            list.iter().map(of).fold(0.0, f64::max)
        }),
        cost,
        once: |r| {
            if let Some(n) = most_partials(r.tables("tables")) {
                return TAKE_NS * n as f64;
            }
            let list = listed(r.partials("partials"), r.bounds("count").1 as usize);
            let one = if drops(&list) { ONCE_NS } else { 0.0 };
            one * list.len() as f64
        },
        make: |s| Box::new(Additive::new(s)),
        ..ModuleDef::blank()
    }
}

/// Nanoseconds to make a partial of a bank that [`drops`], and to sort it.
const ONCE_NS: f64 = 200.0;
/// The same with what it takes to work it out from tables.
const TAKE_NS: f64 = 600.0;

/// For how long a note is heard at most that takes its partials from tables:
/// each as if it had the highest of all it lies between.
fn longest(r: &Reach) -> f64 {
    let tables = r.tables("tables");
    let (from, to) = r.key.map_or((0, tables.len()), |key| {
        let (a, b) = keys(tables, key);
        let from = tables.partition_point(|t| t.key.0 < a);
        (from, tables.partition_point(|t| t.key.0 <= b))
    });
    let mut lives = r.lives.lock().unwrap();
    *lives
        .entry((from, to))
        .or_insert_with(|| longest_of(r, &tables[from..to]))
}

fn longest_of(r: &Reach, tables: &[PartialTable]) -> f64 {
    let most = Most::new(|p| r.bounds(p));
    let max = |a: Option<f64>, b: Option<f64>| a.into_iter().chain(b).reduce(f64::max);
    let life = |k: usize| {
        let all = tables.iter().filter_map(|t| t.partial(k));
        let (mut top, mut level) = (Partial::at(f64::INFINITY), f64::NEG_INFINITY);
        let mut least: Option<f64> = None;
        for p in all {
            level = level.max(most.level(&p));
            top.ratio = top.ratio.min(p.ratio);
            top.attack_ms = max(top.attack_ms, p.attack_ms);
            top.decay_s = max(top.decay_s, p.decay_s);
            top.slow_s = max(top.slow_s, p.slow_s);
            top.slow_db = max(top.slow_db, p.slow_db);
            least = least.into_iter().chain(p.slow_db).reduce(f64::min);
        }
        top.level_db = level - most.level(&top);
        // What the slow part leaves to the fast one is most where it is least.
        [top.slow_db, least]
            .map(|slow_db| most.life(&Partial { slow_db, ..top }, 0.0, f64::INFINITY))
            .into_iter()
            .fold(0.0, f64::max)
    };
    (0..most_partials(tables).unwrap_or(0))
        .map(life)
        .fold(0.0, f64::max)
}

fn cost(r: &Reach) -> f64 {
    let tables = r.tables("tables");
    let list = match r.sung {
        Some(s) if !tables.is_empty() => {
            let around = Around::new(tables, s.key, s.velocity);
            let all = (0..limits::PARTIALS).filter_map(|k| around.partial(k));
            all.collect()
        }
        _ => match most_partials(tables) {
            Some(n) => vec![Partial::at(1.0); n],
            None => listed(r.partials("partials"), r.bounds("count").1 as usize),
        },
    };
    let moves = |p| r.moves(p);
    let still = r.bounds("motion_db").1 <= 0.0
        && ![
            "tilt_db",
            "odd_even",
            "stretch",
            "detune_cents",
            "tune_st",
            "fine_cents",
        ]
        .into_iter()
        .any(moves);
    let Some(sung) = r.sung.filter(|_| !tables.is_empty() || drops(&list)) else {
        return 10.0 + list.len() as f64 * if still { 1.3 } else { 3.0 };
    };
    // Each lane until its last partial is gone, at the lowest pitch.
    let lowest = |p| r.bounds(p).0;
    let hz = match lowest("fixed_hz") {
        x if x > 0.0 => x,
        _ if r.wanders => r.hz.0 * lowest("ratio"),
        _ => midi_hz(f64::from(sung.key)) * r.bent.0 * lowest("ratio"),
    };
    let hz = hz * ((lowest("tune_st") + lowest("fine_cents") * 0.01) / 12.0).exp2();
    let most = Most::new(|p| r.bounds(p));
    let top = FADE.1 * r.rate / sung.oversample;
    let mut lives: Vec<f64> = list.iter().map(|p| most.life(p, hz, top)).collect();
    lives.sort_unstable_by(|a, b| b.total_cmp(a));
    let sounding = lives.chunks(LANE).map(|l| (l[0] / sung.seconds).min(1.0));
    // The short way through a block is for partials that keep their pitch.
    let bent = [
        "stretch",
        "detune_cents",
        "tune_st",
        "fine_cents",
        "ratio",
        "fixed_hz",
    ];
    let bends = r.wanders || sung.bends || bent.into_iter().any(moves);
    let one = if bends { 2.0 } else { 0.8 } + if still { 0.0 } else { 0.8 };
    20.0 + sounding.sum::<f64>() * LANE as f64 * one
}
