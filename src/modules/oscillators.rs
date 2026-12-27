use crate::bank::{place, Source, Waves};
use crate::dsp::{classic, hermite, octave, random_at, Cut, OnePole, Oversampler, Wave, BANKS};
use crate::modules::warp::{Want, Warp, WARPS};
use crate::registry::*;
use std::f64::consts::TAU;

/// The parameters every pitched source has.
pub(super) fn pitch_params() -> Vec<ParamDef> {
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
pub(super) fn phase_params() -> Vec<ParamDef> {
    vec![
        ParamDef::choice("phase_mode", &["reset", "free", "random"], "reset", "where a note starts: at `phase`, where a free-running oscillator would be, or at random by the seed"),
        ParamDef::linear("phase", (0.0, 1.0), 0.0, "cycles", "where a cycle starts").fixed(),
    ]
}

fn pm_depth() -> ParamDef {
    ParamDef::linear(
        "pm_depth",
        (0.0, 24.0),
        0.0,
        "radians",
        "how far a source at full level on `pm` bends the phase: the FM index",
    )
}

fn fm_depth() -> ParamDef {
    ParamDef::linear(
        "fm_depth",
        (0.0, 16.0),
        0.0,
        "",
        "how far a source at full level on `fm` moves the frequency, in times the pitch; above 1 it runs backwards too; held where a full-level source would push the wave past about 55 kHz, lower at rates under 48 kHz, so a quieter source is held early",
    )
}

/// The inputs that `pm_depth` and `fm_depth` belong to.
fn bent_by() -> Vec<PortDef> {
    vec![
        PortDef::audio("pm", "bends the phase: connect an osc for FM")
            .optional()
            .one_channel(),
        PortDef::audio(
            "fm",
            "moves the frequency, linear and through zero; the pitch holds when its mean is 0",
        )
        .optional()
        .one_channel(),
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
pub(super) struct Pitch {
    tune: usize,
    fine: usize,
    ratio: usize,
    fixed: usize,
}

impl Pitch {
    pub(super) fn new(s: &Setup) -> Self {
        Pitch {
            tune: s.param("tune_st"),
            fine: s.param("fine_cents"),
            ratio: s.param("ratio"),
            fixed: s.param("fixed_hz"),
        }
    }

    /// The frequency of every sample.
    pub(super) fn fill(&self, io: &Io, hz: &mut [f64; BLOCK]) {
        let (tune, fine) = (&io.params[self.tune], &io.params[self.fine]);
        let (ratio, fixed) = (io.params[self.ratio].at(0), io.params[self.fixed].at(0));
        let moving = tune.varies() || fine.varies();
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
    initial: f64,
    random: bool,
    spread: Option<usize>,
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

                Copy {
                    phase: 0.0,
                    at,
                    pan: (1.0, 1.0),
                    key: 0,
                }
            })
            .collect();
        let mut out = Copies {
            copies,
            gain: 1.0 / (n as f64).sqrt(),
            detune: s.param("detune_cents"),
            drift: s.param("drift_cents"),
            rate: s.rate,
            free: mode == 1,
            started: false,
            initial: s.number("phase"),
            random: mode == 2,
            spread: s.moves("spread").then(|| s.param("spread")),
        };
        out.pan(spread);
        out.restart(s.random);
        out
    }

    fn restart(&mut self, seed: u64) {
        self.started = false;
        for (k, c) in self.copies.iter_mut().enumerate() {
            c.key = seed.wrapping_add(k as u64 * 0x9E37_79B9);
            let phase = self.initial
                + if self.random {
                    random_at(c.key, -1) * 0.5 + 0.5
                } else {
                    k as f64 * 0.618_033_988_75
                };
            c.phase = phase.rem_euclid(1.0);
        }
    }

    fn pan(&mut self, spread: f64) {
        let n = self.copies.len();
        for (k, c) in self.copies.iter_mut().enumerate() {
            // Neighbours in pitch go to opposite sides, and so do the two
            // copies as far above and below the note: the sides balance.
            let side = if k.min(n - 1 - k) % 2 == 0 {
                -c.at
            } else {
                c.at
            } * spread;
            c.pan = ((1.0 - side).min(1.0), (1.0 + side).min(1.0));
        }
    }

    /// The cycles a sample of copy `k` for each Hz of the pitch.
    fn step(&self, k: usize, io: &Io) -> f64 {
        let c = &self.copies[k];
        let drift = io.params[self.drift].at(0);
        let mut cents = if self.copies.len() == 1 {
            0.0
        } else {
            c.at * io.params[self.detune].at(0)
        };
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
        if cents == 0.0 {
            1.0 / self.rate
        } else {
            (cents / 1200.0).exp2() / self.rate
        }
    }

    /// The step of the highest copy, at most.
    fn highest_step(&self, io: &Io) -> f64 {
        let detune = if self.copies.len() == 1 {
            0.0
        } else {
            io.params[self.detune].at(0)
        };
        let cents = detune + io.params[self.drift].at(0);
        (cents / 1200.0).exp2() / self.rate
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
        for k in 0..self.copies.len() {
            let m = self.step(k, io);
            let c = &mut self.copies[k];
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

/// Samples of a block at the higher rate, with the three before it.
const FINE: usize = BLOCK * Oversampler::MOST + 3;
/// The highest pitch in cycles a sample of the higher rate.
const FASTEST: f64 = 0.125;
/// The highest that FM takes the frequency to, on the same scale: above it the
/// wave would alias at the higher rate itself.
const WIDEST: f64 = 0.15;
/// How many samples of the higher rate ahead a phase that turns round is taken
/// to be as fast as it is by then.
const TURN: f64 = 6.0;
/// Half the jump of a saw as high as the one of the tables, which peaks at 1
/// with its overshoot: pi / 2 over the sine integral of pi.
const SAW: f64 = 0.848_18;

/// One copy of the oscillator that takes sync and FM.
struct Line {
    /// The phase of the last four samples of the higher rate, sync left out.
    phase: [f64; 4],
    /// The cycle that restarts it, and its last step.
    master: (f64, f64),
    /// How far the cycle is moved to be in step, in cycles.
    moved: f64,
    /// The phase at the last restart.
    zero: f64,
    /// The last output of a sine, for its feedback.
    last: f64,
    /// The output of the two samples before, this one and the next.
    y: [f64; 4],
}

/// The curve through four points between the middle two: value, slope, and how
/// fast that changes.
#[inline]
fn curve(t: f64, p: &[f64; 4]) -> (f64, f64, f64) {
    let c1 = 0.5 * (p[2] - p[0]);
    let c2 = p[0] - 2.5 * p[1] + 2.0 * p[2] - 0.5 * p[3];
    let c3 = 0.5 * (p[3] - p[0]) + 1.5 * (p[1] - p[2]);
    (
        ((c3 * t + c2) * t + c1) * t + p[1],
        (3.0 * c3 * t + 2.0 * c2) * t + c1,
        6.0 * c3 * t + 2.0 * c2,
    )
}

impl Line {
    /// A jump by `h` at `t` from the last sample to this one, drawn as the
    /// integral of a cubic B-spline.
    fn jump(&mut self, t: f64, h: f64) {
        let far = |w: f64| w.powi(4) / 24.0;
        let near = |w: f64| (0.25 + w + w * w * (1.5 + w - 0.75 * w * w)) / 6.0;
        let d = 1.0 - t;
        self.y[0] += h * far(d);
        self.y[1] += h * near(d);
        self.y[2] -= h * near(t);
        self.y[3] -= h * far(t);
    }

    /// The same for a slope that changes by `h` a sample.
    fn corner(&mut self, t: f64, h: f64) {
        let far = |w: f64| w.powi(5) / 120.0;
        let near =
            |w: f64| (0.05 + w * (0.25 + w * (0.5 + w * (0.5 + w * (0.25 - 0.15 * w))))) / 6.0;
        let d = 1.0 - t;
        self.y[0] += h * far(d);
        self.y[1] += h * near(d);
        self.y[2] += h * near(t);
        self.y[3] += h * far(t);
    }

    /// The same for a bend that changes by `h` a sample a sample.
    fn bow(&mut self, t: f64, h: f64) {
        let far = |w: f64| w.powi(6) / 720.0;
        let near = |w: f64| {
            let high = 1.0 / 6.0 + w * (0.125 + w * (0.05 - 0.025 * w));
            (1.0 / 120.0 + w * (0.05 + w * (0.125 + w * high))) / 6.0
        };
        let d = 1.0 - t;
        self.y[0] += h * far(d);
        self.y[1] += h * near(d);
        self.y[2] -= h * near(t);
        self.y[3] -= h * far(t);
        // The spline lifts a bow by a sixth of its bend.
        self.jump(t, -h / 6.0);
    }

    /// The wave `kind` at the last of the middle two points of its phase `p`;
    /// `restart` is the time of a sync between them. A pulse is a saw (2) less another (3).
    #[inline]
    fn wave(&mut self, kind: usize, p: &[f64; 4], restart: Option<f64>) -> f64 {
        // Value, slope and bend a cycle.
        let read = |x: f64| {
            if kind == 0 {
                let (s, c) = (TAU * x).sin_cos();
                return (s, TAU * c, -TAU * TAU * s);
            }
            let up = |x: f64| x - x.floor();
            if kind == 1 {
                let x = up(x + 0.25);
                let slope = if x < 0.5 { 4.0 } else { -4.0 };
                (1.0 - 4.0 * (x - 0.5).abs(), slope, 0.0)
            } else {
                let size = if kind == 3 { -SAW } else { SAW };
                (size * (2.0 * up(x) - 1.0), 2.0 * size, 0.0)
            }
        };
        let (mut from, mut zero, mut a) = (0.0, self.zero, p[1] - self.zero);
        if let Some(t) = restart {
            let (now, speed, more) = curve(t, p);
            self.edges(kind, p, zero, (0.0, t), (a, now - zero));
            let end = read(now - zero);
            (from, zero) = (t, curve(t, &self.phase).0);
            a = now - zero;
            let start = read(a);
            self.jump(t, start.0 - end.0);
            let turn = start.1 - end.1;
            self.corner(t, turn * speed);
            self.bow(t, turn * more + (start.2 - end.2) * speed * speed);
        }
        let b = p[2] - zero;
        self.edges(kind, p, zero, (from, 1.0), (a, b));
        read(b).0
    }

    /// Rounds the edges of a wave that goes from `a` to `b` between two times.
    #[inline]
    fn edges(
        &mut self,
        kind: usize,
        p: &[f64; 4],
        zero: f64,
        span: (f64, f64),
        (a, b): (f64, f64),
    ) {
        if kind == 1 {
            // Corners at a quarter and at three quarters, the first the top.
            let half = |x: f64| 2.0 * x + 0.5;
            let ends = (half(a), half(b));
            self.passes(&p.map(half), 2.0 * zero, span, ends, |l, t, k, _| {
                let (_, speed, more) = curve(t, p);
                let turn = if k.rem_euclid(2.0) == 1.0 { -8.0 } else { 8.0 };
                l.corner(t, turn * speed.abs());
                l.bow(t, turn * more * speed.signum());
            });
        } else if kind > 1 {
            let h = if kind == 3 { 2.0 * SAW } else { -2.0 * SAW };
            self.passes(p, zero, span, (a, b), |l, t, _, dir| l.jump(t, h * dir));
        }
    }

    /// Calls `f` with the time, the number and the direction of every whole
    /// number that the phase `p`, counted from `zero`, passes on its way
    /// between two times.
    #[inline]
    fn passes(
        &mut self,
        p: &[f64; 4],
        zero: f64,
        (from, to): (f64, f64),
        (a, b): (f64, f64),
        mut f: impl FnMut(&mut Self, f64, f64, f64),
    ) {
        let (early, late) = (p[2] - p[0], p[3] - p[1]);
        if early * late < 0.0 {
            // It turns round: what it passes twice counts too.
            let mut t = early / (early - late);
            for _ in 0..2 {
                t -= 2.0 * curve(t, p).1 / (late - early);
            }
            if from < t && t < to {
                let top = curve(t, p).0 - zero;
                self.passes_one_way(p, zero, (from, t), (a, top), 6, &mut f);
                self.passes_one_way(p, zero, (t, to), (top, b), 6, &mut f);
                return;
            }
        }
        self.passes_one_way(p, zero, (from, to), (a, b), 2, &mut f);
    }

    #[inline]
    fn passes_one_way(
        &mut self,
        p: &[f64; 4],
        zero: f64,
        (from, to): (f64, f64),
        (a, b): (f64, f64),
        steps: usize,
        f: &mut impl FnMut(&mut Self, f64, f64, f64),
    ) {
        let (low, high) = (a.floor(), b.floor());
        // More in one sample is far over what can be heard.
        if low == high || (low - high).abs() > 8.0 {
            return;
        }
        let up = high > low;
        let (mut k, dir) = if up { (low + 1.0, 1.0) } else { (low, -1.0) };
        for _ in 0..(high - low).abs() as usize {
            let mut t = (from + (to - from) * (k - a) / (b - a)).clamp(from, to);
            for _ in 0..steps {
                let (y, slope, _) = curve(t, p);
                if slope.abs() > 1e-9 {
                    t = (t - (y - zero - k) / slope).clamp(from, to);
                }
            }
            f(self, t, k, dir);
            k += dir;
        }
    }
}

/// Whether an osc with these inputs and highest settings is an [`Edges`].
fn needs_edges(inputs: &[usize], fm_depth: f64, sync: f64, clean: bool) -> bool {
    sync > 0.0 || inputs[1] > 0 && fm_depth > 0.0 || inputs[0] > 0 && clean
}

/// Where a [`Line`] is: how far in the block, the phase at four samples of
/// the higher rate, and the time of a restart.
struct At {
    /// The sample of the block, and of the higher rate.
    i: usize,
    j: usize,
    factor: usize,
    /// The phase as it is bent; the sample is the third.
    p: [f64; 4],
    restart: Option<f64>,
}

/// The oscillator for sync, FM and clean phase modulation: it runs at a
/// multiple of the engine's rate.
struct Edges {
    lines: Vec<Line>,
    /// How far the phase is bent.
    bent: Box<[f64; FINE]>,
    /// The same with the width of a pulse on top.
    wide: Box<[f64; FINE]>,
    fm: Box<[f64; FINE]>,
    ups: [Option<Oversampler>; 2],
    /// Takes out what is over hearing in what bends a table: with it, more of
    /// the bent partials would alias the higher the engine's rate is.
    cuts: Option<[Cut; 2]>,
    down: Vec<Oversampler>,
    dc: Vec<OnePole>,
    factor: usize,
    width: Option<f64>,
    sync: Option<usize>,
    depth: usize,
    /// How many samples the cycles run ahead: as late as what bends them, or
    /// else early enough to come out on time.
    ahead: f64,
}

impl Edges {
    fn clear(&mut self) {
        self.lines.clear();
        self.width = None;
        self.bent.fill(0.0);
        self.wide.fill(0.0);
        self.fm.fill(0.0);
        for o in self.down.iter_mut().chain(self.ups.iter_mut().flatten()) {
            o.clear();
        }
        if let Some(cuts) = &mut self.cuts {
            for c in cuts {
                c.clear();
            }
        }
        self.dc.fill(OnePole::default());
    }

    fn new(s: &Setup, sync: Option<usize>, cut: bool) -> Self {
        let (pm, fm) = (s.inputs[0] > 0, s.inputs[1] > 0);
        let over = Oversampler::new(s.rate);
        let (up, down) = over.lag();
        let fine = 1.0 / Oversampler::factor(s.rate) as f64;
        let cuts = cut.then(|| [(); 2].map(|()| Cut::new(s.rate)));
        let ahead = if pm || fm {
            -up - fine - cuts.as_ref().map_or(0.0, |[c, _]| c.lag())
        } else {
            down + 2.0 * fine
        };
        Edges {
            lines: Vec::with_capacity(s.number("unison") as usize),
            bent: Box::new([0.0; FINE]),
            wide: Box::new([0.0; FINE]),
            fm: Box::new([0.0; FINE]),
            cuts,
            ups: [pm.then(|| over.clone()), fm.then(|| over.clone())],
            down: vec![over; s.channels],
            dc: vec![OnePole::default(); s.channels],
            factor: Oversampler::factor(s.rate),
            width: None,
            sync,
            depth: s.param("fm_depth"),
            ahead,
        }
    }

    /// Brings what bends the phase and the pitch to the higher rate.
    fn inputs(&mut self, io: &Io, pm: &[f64; BLOCK], width: Option<usize>) {
        let f = self.factor;
        let (bent, wide) = (&mut self.bent, &mut self.wide);
        let mut cut = |k: usize, x: f64| self.cuts.as_mut().map_or(x, |c| c[k].run(x));
        if let Some(up) = &mut self.ups[0] {
            for (i, x) in pm.iter().enumerate().take(io.n) {
                bent[3 + i * f..][..f].copy_from_slice(&up.up(cut(0, *x))[..f]);
            }
        }
        if let Some(up) = &mut self.ups[1] {
            for i in 0..io.n {
                let x = io.ports[1].l[i] * io.params[self.depth].at(i);
                self.fm[1 + i * f..][..f].copy_from_slice(&up.up(cut(1, x))[..f]);
            }
        }
        if let Some(width) = width {
            let mut last = self.width.unwrap_or_else(|| {
                wide[..3].fill(io.params[width].at(0));
                io.params[width].at(0)
            });
            for i in 0..io.n {
                let to = io.params[width].at(i);
                for k in 0..f {
                    let w = last + (to - last) * (k + 1) as f64 / f as f64;
                    wide[3 + i * f + k] = bent[3 + i * f + k] + w;
                }
                last = to;
            }
            self.width = Some(last);
        }
    }

    /// Runs every copy: `wave` gives a sample of the higher rate.
    fn run(
        &mut self,
        io: &mut Io,
        hz: &[f64; BLOCK],
        copies: &Copies,
        mut wave: impl FnMut(&mut Line, At) -> f64,
    ) {
        let f = self.factor;
        let fine = io.n * f;
        let sync = self.sync.map(|p| &io.params[p]);
        let ratio = |i: usize| sync.map_or(1.0, |t| (t.at(i) / 12.0).exp2());
        let moving = sync.is_some_and(|t| t.varies());
        let depth = &io.params[self.depth];
        let catch_up = 200.0 / copies.rate;
        if self.lines.is_empty() {
            for (k, c) in copies.copies.iter().enumerate() {
                let far = if copies.free {
                    io.frame as f64 * hz[0] * copies.step(k, io)
                } else {
                    0.0
                };
                let moved = self.ahead * hz[0] * copies.step(k, io);
                let at = (c.phase + far).rem_euclid(1.0) + moved;
                let at = if at < 1.0 { at } else { at.fract() };
                self.lines.push(Line {
                    phase: [at * ratio(0); 4],
                    master: (at, 0.0),
                    moved,
                    zero: 0.0,
                    last: 0.0,
                    y: [0.0; 4],
                });
            }
        }
        let mut out = [[0.0; FINE]; 2];
        for (k, (line, c)) in self.lines.iter_mut().zip(&copies.copies).enumerate() {
            let m = copies.step(k, io) / f as f64;
            let pan = if self.down.len() == 2 {
                [c.pan.0 * copies.gain, c.pan.1 * copies.gain]
            } else {
                [copies.gain, 0.0]
            };
            let mut r = ratio(0);
            for (i, hz) in hz.iter().enumerate().take(io.n) {
                if moving {
                    r = ratio(i);
                }
                let step = (hz * m).min(FASTEST);
                let own = (step * r).min(FASTEST);
                let depth = depth.at(i);
                let room = (WIDEST / own - 1.0).max(0.0);
                let held = if depth > room { room / depth } else { 1.0 };
                // A new pitch moves the cycle in about 5 ms, not at once.
                let late = (self.ahead * step * f as f64 - line.moved) * catch_up;
                let late = late.max(-0.5 * step * f as f64);
                line.moved += late;
                let step = step + late / f as f64;
                let slip = late * r / f as f64;
                let whole = line.phase[3].floor();
                line.phase.iter_mut().for_each(|p| *p -= whole);
                for j in i * f..(i + 1) * f {
                    let [_, a, b, c] = line.phase;
                    line.phase = [
                        a,
                        b,
                        c,
                        c + own + slip + own * held * 0.5 * (self.fm[j] + self.fm[j + 1]),
                    ];
                    let step = std::mem::replace(&mut line.master.1, step);
                    let restart = if sync.is_some() {
                        let was = line.master.0;
                        line.master.0 = was + step;
                        (line.master.0 >= 1.0).then(|| {
                            line.master.0 -= 1.0;
                            ((1.0 - was) / step).clamp(0.0, 1.0)
                        })
                    } else {
                        None
                    };
                    let p = std::array::from_fn(|i| line.phase[i] + self.bent[j + i]);
                    let y = wave(
                        line,
                        At {
                            i,
                            j,
                            factor: f,
                            p,
                            restart,
                        },
                    );
                    if let Some(t) = restart {
                        line.zero = curve(t, &line.phase).0;
                    }
                    line.y[2] += y;
                    let y = line.y[0];
                    line.y = [line.y[1], line.y[2], line.y[3], 0.0];
                    out[0][j] += y * pan[0];
                    out[1][j] += y * pan[1];
                }
            }
        }
        self.bent.copy_within(fine..fine + 3, 0);
        self.wide.copy_within(fine..fine + 3, 0);
        self.fm[0] = self.fm[fine];
        // A sound that is started again, or bent by itself, has an offset.
        let dc = OnePole::coef(5.0, copies.rate);
        for (c, down) in self.down.iter_mut().enumerate() {
            for i in 0..io.n {
                let mut b = [0.0; Oversampler::MOST];
                b[..f].copy_from_slice(&out[c][i * f..][..f]);
                let y = down.down(b);
                io.out.ch_mut(c)[i] = y - self.dc[c].lp(y, dc);
            }
        }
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
    edges: Option<Edges>,
}

impl Module for Osc {
    fn restart(&mut self, key: u64, _: f64) -> bool {
        self.copies.restart(key);
        if let Some(e) = &mut self.edges {
            e.clear();
        }
        self.last.fill(0.0);
        true
    }

    fn run(&mut self, io: &mut Io) {
        let mut hz = [0.0; BLOCK];
        self.pitch.fill(io, &mut hz);
        if let Some(p) = self.copies.spread.filter(|_| io.note.starts) {
            self.copies.pan(io.params[p].at(0));
        }
        let mut pm = [0.0; BLOCK];
        if self.pm {
            for (i, p) in pm.iter_mut().enumerate().take(io.n) {
                *p = io.ports[0].l[i] * io.params[self.depth].at(i) / TAU;
            }
        }
        if let Some(e) = &mut self.edges {
            e.inputs(io, &pm, (self.wave == 3).then_some(self.width));
            let feedback = &io.params[self.feedback];
            let back: [f64; BLOCK] = std::array::from_fn(|i| feedback.at(i) / TAU);
            match self.wave {
                0 => e.run(io, &hz, &self.copies, |line, at| {
                    let own = back[at.i] * line.last;
                    let y = line.wave(0, &at.p.map(|p| p + own), at.restart);
                    line.last = 0.5 * (line.last + y);
                    y
                }),
                3 => {
                    let wide = *e.wide;
                    e.run(io, &hz, &self.copies, |line, at| {
                        let y = line.wave(3, &at.p, at.restart);
                        let p = std::array::from_fn(|i| line.phase[i] + wide[at.j + i]);
                        y + line.wave(2, &p, at.restart)
                    });
                }
                wave => e.run(io, &hz, &self.copies, |line, at| {
                    line.wave(wave, &at.p, at.restart)
                }),
            }
            return;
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
        pm_depth(),
        ParamDef::linear(
            "feedback",
            (0.0, 2.0),
            0.0,
            "radians",
            "a sine bent by itself: towards a saw, then noise",
        ),
        ParamDef::switch(
            "clean",
            false,
            "phase modulation through `pm` without aliases, at a higher cost; always so with `fm` or `sync_st`",
        ),
        fm_depth(),
        ParamDef::linear(
            "sync_st",
            (0.0, 60.0),
            0.0,
            "semitones",
            "hard sync: the wave runs this far above the note and starts again with each of its cycles; `fm` then moves the wave, not the note",
        ),
    ]);
    params.extend(phase_params());
    params.extend(unison_params());
    ModuleDef {
        id: "osc",
        group: "source",
        summary: "oscillator: sine, triangle, saw, pulse with PWM; FM through pm or fm; hard sync; unison",
        inputs: bent_by(),
        params,
        channels: stereo,
        cost: |r| {
            let (depth, sync) = (r.bounds("fm_depth").1, r.bounds("sync_st").1);
            if needs_edges(r.inputs, depth, sync, r.switch("clean")) {
                let one = [28.0, 22.0, 16.0, 36.0][r.choice("wave")];
                let ways = stereo(r) + r.inputs.iter().filter(|c| **c > 0).count();
                let fine = 8.0 * ways as f64 + one * r.bounds("unison").1;
                return 10.0 + fine * Oversampler::factor(r.rate) as f64;
            }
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
                edges: {
                    let (depth, sync) = (s.highest("fm_depth"), s.highest("sync_st"));
                    needs_edges(s.inputs, depth, sync, s.switch("clean"))
                        .then(|| Edges::new(s, (sync > 0.0).then(|| s.param("sync_st")), false))
                },
            })
        },
        ..ModuleDef::blank()
    }
}

// One power per frame and one per adjacent pair.
const POWERS: usize = 2 * crate::patch::limits::FRAMES - 1;
type Powers = [f64; POWERS];

/// Keeps a move through a bank at one loudness, whatever partials two frames
/// share and however many of them a note has room for.
struct Steady {
    rate: f64,
    /// Half the output rate.
    top: f64,
    /// The most it lifts a wave.
    most: f64,
    /// Whether the frames are a patch's own: one may have next to nothing where
    /// a note has room.
    own: bool,
    /// Which semitone the pitch lies over, and the powers at its two ends.
    near: Option<(f64, [Powers; 2])>,
    /// The power of each frame, then of what each shares with the next.
    now: Option<Powers>,
    gain: [f64; BLOCK],
}

impl Steady {
    /// Under this pitch the ear's loss of lows is not made up for.
    const LOWEST: f64 = 30.0;
    /// The most it lifts a wave, and one that `pm` or `fm` bends or an own one
    /// that a warp bends: they bring back partials that the note has no room
    /// for, which are not reckoned with. It is what the lowest notes need.
    const MOST: [f64; 2] = [16.0, 3.0];

    fn new(s: &Setup, own: bool, bends: bool, fm: bool) -> Self {
        Steady {
            rate: s.rate,
            top: 0.5 * s.rate / s.oversample,
            most: Self::MOST[usize::from(own && bends || fm)],
            own: own || fm,
            near: None,
            now: None,
            gain: [0.0; BLOCK],
        }
    }

    fn powers(&self, partials: &[Vec<f64>], hz: f64) -> Powers {
        let share = Wave::shares(Wave::level(hz / self.rate));
        let count = partials.len();
        let mut all = [0.0; POWERS];
        let last = if self.own { 0.5 * self.rate } else { self.top };
        for n in 1..=((last / hz) as usize).clamp(1, partials[0].len()) {
            // The weights of ITU-R BS.1770: highs lifted, lows cut.
            let f = (n as f64 * hz).max(Self::LOWEST);
            let (high, low) = ((f / 1682.0).powi(4), (f / 38.1).powi(2));
            let mut ear = (1.0 + 2.51 * high) / (1.0 + high) * (low / (1.0 + low)).powi(2);
            if f > self.top {
                // Not heard, but loud before the way down to the output rate.
                ear = Self::MOST[1].powi(-2);
            }
            let w = 0.5 * share(n).powi(2) * ear;
            for (k, a) in partials.iter().enumerate() {
                all[k] += w * a[n - 1] * a[n - 1];
                if let Some(b) = partials.get(k + 1) {
                    all[count + k] += w * a[n - 1] * b[n - 1];
                }
            }
        }
        all
    }

    /// Works out the gain of every sample of a block.
    fn aim(&mut self, partials: &[Vec<f64>], hz: f64, n: usize, position: &[f64; BLOCK]) {
        let place = 12.0 * (hz.max(1.0) / 440.0).log2();
        let key = place.floor();
        if self.near.as_ref().is_none_or(|(at, _)| *at != key) {
            let near = self.near.take();
            let end = |k: f64| self.powers(partials, 440.0 * (k / 12.0).exp2());
            // A step to the next semitone keeps one end.
            let ends = match near {
                Some((at, [_, b])) if at + 1.0 == key => [b, end(key + 1.0)],
                Some((at, [a, _])) if at - 1.0 == key => [end(key), a],
                _ => [end(key), end(key + 1.0)],
            };
            self.near = Some((key, ends));
        }
        let Some((_, [a, b])) = &self.near else {
            return;
        };
        let len = 2 * partials.len() - 1;
        let aim = a[..len]
            .iter()
            .zip(b)
            .map(|(a, b)| a + (b - a) * (place - key));
        let now = self.now.get_or_insert_with(|| {
            let mut first = [0.0; POWERS];
            for (p, x) in first.iter_mut().zip(aim.clone()) {
                *p = x;
            }
            first
        });
        // A new pitch takes about 5 ms to change it.
        let c = 1.0 - (-(n as f64) / (0.005 * self.rate)).exp();
        let mut was = *now;
        if self.own {
            // Partials that come with it are loud at once: nearly all of the
            // way down is made before the block, and no step where it is short.
            for ((was, now), aim) in was.iter_mut().zip(&mut *now).zip(aim.clone()) {
                *was = was.max(0.9 * aim);
                *now = now.max(aim);
            }
        }
        for (now, aim) in now.iter_mut().zip(aim) {
            *now += (aim - *now) * c;
        }
        let count = partials.len();
        for (i, gain) in self.gain.iter_mut().enumerate().take(n) {
            let t = (i + 1) as f64 / n as f64;
            let power = |k: usize| was[k] + (now[k] - was[k]) * t;
            let x = position[i] * (count - 1) as f64;
            let k = (x as usize).min(count - 2);
            let f = x - k as f64;
            let (a, b, both) = (power(k), power(k + 1), power(count + k));
            let sum = (1.0 - f).powi(2) * a + f * f * b + 2.0 * f * (1.0 - f) * both;
            *gain = (0.25 / sum).sqrt().min(self.most);
        }
    }
}

struct Table<const N: usize> {
    pitch: Pitch,
    copies: Copies,
    waves: Waves<N>,
    steady: Option<Steady>,
    position: usize,
    amount: usize,
    warp: Option<Warp>,
    /// The engine's rate against the highest that a warped cycle is drawn for.
    spare: f64,
    stereo: bool,
    /// With `pm` or `fm`: what runs it, and the last position and gain.
    edges: Option<Edges>,
    pm: Option<usize>,
    last: Option<(f64, f64)>,
}

/// The wave of a bank at a position; `around` reads one of its waves.
#[inline]
fn morph<const N: usize>(
    bank: &[Wave<N>],
    position: f64,
    around: impl Fn(&Wave<N>) -> ([f64; 4], f64),
) -> f64 {
    let x = position * (bank.len() - 1) as f64;
    let k = (x as usize).min(bank.len() - 2);
    let f = x - k as f64;
    let (a, t) = around(&bank[k]);
    let (b, _) = around(&bank[k + 1]);
    let mix = |i: usize| a[i] + (b[i] - a[i]) * f;
    hermite(t, mix(0), mix(1), mix(2), mix(3))
}

impl<const N: usize> Module for Table<N> {
    fn restart(&mut self, key: u64, _: f64) -> bool {
        self.copies.restart(key);
        if let Some(e) = &mut self.edges {
            e.clear();
        }
        self.last = None;
        if let Some(s) = &mut self.steady {
            s.now = None;
        }
        if let Some(w) = &mut self.warp {
            w.restart();
        }
        true
    }

    fn run(&mut self, io: &mut Io) {
        let mut hz = [0.0; BLOCK];
        self.pitch.fill(io, &mut hz);
        if let Some(p) = self.copies.spread.filter(|_| io.note.starts) {
            self.copies.pan(io.params[p].at(0));
        }
        let mut pos = io.params[self.position].v;
        let places = self.waves.places();
        if !places.is_empty() {
            pos.iter_mut().for_each(|x| *x = place(places, *x));
        }
        let bank = self.waves.frames();
        if let Some(steady) = &mut self.steady {
            steady.aim(self.waves.partials(), hz[io.n - 1], io.n, &pos);
        }
        if let Some(warp) = &mut self.warp {
            let amount = &io.params[self.amount];
            let last = io.n - 1;
            let step = hz[0].max(hz[last]) * self.copies.highest_step(io);
            let level = match &self.edges {
                Some(e) => Warp::widest(step / e.factor as f64),
                None => Wave::level(step * self.spare),
            };
            // A move from frame to frame is no longer than in a bank of five.
            let part = (bank.len() - 1).min(4) as f64;
            let far = (bank.len() - 1) as f64 / part;
            let want = |i: usize| Want {
                amount: amount.at(i),
                position: pos[i] * far,
                level,
            };
            warp.aim(want(0), want(last), &|out, position, level| {
                let x = position * part;
                let k = (x as usize).min(bank.len() - 2);
                bank[k].cycle(level, 1.0 - (x - k as f64), out);
                bank[k + 1].cycle(level, x - k as f64, out);
            });
        }
        let gain = self.steady.as_ref().map(|s| &s.gain);
        if let Some(e) = &mut self.edges {
            let mut pm = [0.0; BLOCK];
            if let Some(depth) = self.pm {
                for (i, p) in pm.iter_mut().enumerate().take(io.n) {
                    *p = io.ports[0].l[i] * io.params[depth].at(i) / TAU;
                }
            }
            e.inputs(io, &pm, None);
            let now = |i: usize| (pos[i], gain.map_or(1.0, |g| g[i]));
            let last = self.last.unwrap_or(now(0));
            self.last = Some(now(io.n - 1));
            let part = 1.0 / e.factor as f64;
            let warp = &self.warp;
            e.run(io, &hz, &self.copies, |_, at| {
                let t = (at.j - at.i * at.factor + 1) as f64 * part;
                let (a, b) = (if at.i > 0 { now(at.i - 1) } else { last }, now(at.i));
                let (position, gain) = (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
                // How fast the phase is, and how fast it turns round, tell
                // which partials there is room for.
                let [p, q, r, s] = at.p;
                let (speed, turn) = (0.5 * (s - q), 0.5 * (s - r - q + p));
                let octave = octave((speed * speed + TURN * TURN * turn * turn).sqrt());
                let phase = r - r.floor();
                let plain = |p| morph(bank, position, |w| w.bent(p, octave));
                gain * match warp {
                    None => plain(phase),
                    Some(w) => w.read_at(phase, at.i as f64 + t, octave, plain),
                }
            });
            if let Some(warp) = &mut self.warp {
                warp.pass(io.n);
            }
            return;
        }
        match (&self.warp, gain) {
            (None, None) => self.copies.run(io, &hz, self.stereo, |p, l, i| {
                morph(bank, pos[i], |w| w.around(p, l))
            }),
            (None, Some(gain)) => self.copies.run(io, &hz, self.stereo, |p, l, i| {
                morph(bank, pos[i], |w| w.around(p, l)) * gain[i]
            }),
            (Some(warp), gain) => self.copies.run(io, &hz, self.stereo, |p, l, i| {
                warp.read(p, i, |p| morph(bank, pos[i], |w| w.around(p, l)))
                    * gain.map_or(1.0, |g| g[i])
            }),
        }
        if let Some(warp) = &mut self.warp {
            warp.pass(io.n);
        }
    }
}

/// Whether a `wavetable` is ever bent.
fn warps(r: &Reach) -> bool {
    r.choice("warp") > 0 && r.bounds("warp_amount").1 > 0.0
}

fn table<const N: usize>(s: &Setup, waves: Waves<N>) -> Box<dyn Module> {
    let bends = s.choice("warp") > 0 && s.highest("warp_amount") > 0.0;
    let even = s.choice("morph") == 1;
    let own = matches!(waves, Waves::Own(_));
    let bent = |port: usize, depth: &str| s.inputs[port] > 0 && s.highest(depth) > 0.0;
    let (pm, fm) = (bent(0, "pm_depth"), bent(1, "fm_depth"));
    Box::new(Table {
        pitch: Pitch::new(s),
        copies: Copies::new(s),
        waves,
        steady: even.then(|| Steady::new(s, own, bends, pm || fm)),
        position: s.param("position"),
        amount: s.param("warp_amount"),
        warp: bends.then(|| Warp::new(s.choice("warp"), s.rate, pm || fm)),
        spare: (0.5 * s.oversample).max(1.0),
        stereo: s.channels == 2,
        edges: (pm || fm).then(|| Edges::new(s, None, true)),
        pm: pm.then(|| s.param("pm_depth")),
        last: None,
    })
}

pub(super) fn wavetable() -> ModuleDef {
    let mut params = vec![
        ParamDef::choice("bank", BANKS, "classic", "the waves to morph through: classic (sine, triangle, saw, square, thin pulse), vowel (a e i o u), glass (few high partials), digital (uneven spectra)"),
        ParamDef::frames("frames", "waves of your own to morph through, in place of `bank`: by the levels of their partials, by points of a drawn cycle, or both; all are made as loud as each other"),
        ParamDef::linear("position", (0.0, 1.0), 0.0, "", "where in the bank; move it for a changing colour"),
        ParamDef::choice("morph", &["blend", "even"], "blend", "between two frames: blend mixes them as they are, so partials of opposite phase cancel; even puts all partials in one phase and keeps the loudness"),
        ParamDef::choice("warp", WARPS, "none", "bends the wave by `warp_amount`: sync (runs faster and starts again with each cycle), squeeze (the wave in a part of the cycle, then a rest), mirror (there and back), fold (driven on and folded over, at the same power)"),
        ParamDef::linear("warp_amount", (0.0, 1.0), 0.0, "", "how far; at 0 the wave as it is; sync goes 4 octaves up, squeeze down to a twentieth of the cycle, mirror until the way back is as long as the way there, fold adds up to 7 times the peak"),
    ];
    params.extend(pitch_params());
    params.push(pm_depth());
    params.push(fm_depth());
    params.extend(phase_params());
    params.extend(unison_params());
    ModuleDef {
        id: "wavetable",
        group: "source",
        summary: "oscillator that morphs smoothly through a bank of waves, computed or your own, and bends them: sync, squeeze, mirror, fold; FM through pm or fm",
        inputs: bent_by(),
        params,
        channels: stereo,
        cost: |r| {
            let unison = r.bounds("unison").1;
            // By how much the pitch moves, in semitones.
            let sweep = {
                let ends = |p| if r.moves(p) { r.bounds(p) } else { (1.0, 1.0) };
                let span = |p, st: f64| (ends(p).1 - ends(p).0) * st;
                let times = |p| 12.0 * (ends(p).1 / ends(p).0.max(1e-3)).max(1.0).log2();
                span("tune_st", 1.0) + span("fine_cents", 0.01) + times("ratio") + times("fixed_hz")
            };
            // With `even`, each semitone on the way asks for the powers of all
            // partials of all frames.
            let even = if r.choice("morph") == 1 {
                let far = if r.bends { 1.0 } else { (sweep / 24.0).min(1.0) };
                let own = r.frames("frames");
                let (frames, top) = if own > 0 { (own, 0.5) } else { (5, 0.25) };
                let partials = (top * r.rate / r.hz.0.max(1.0)).min(1024.0);
                8.0 + 0.012 * far * partials * frames as f64
            } else {
                0.0
            };
            // The time of a cycle at about 55 Hz, where it takes the longest,
            // drawn in every block; a pitch moves less far in one.
            let drawn = if !warps(r) {
                0.0
            } else if r.moves("warp_amount") || r.moves("position") {
                144_000.0 / BLOCK as f64
            } else if r.bends || sweep > 1.5 {
                38_400.0 / BLOCK as f64
            } else {
                0.0
            };
            let depths = ["pm_depth", "fm_depth"].map(|d| r.bounds(d).1);
            let ways = (r.inputs.iter().zip(depths)).filter(|(n, d)| **n > 0 && *d > 0.0);
            let ways = ways.count();
            if ways > 0 {
                // Of a warped wave two cycles are read while it moves.
                let one = match (warps(r), drawn > 0.0) {
                    (false, _) => 42.0,
                    (_, false) => 54.0,
                    _ => 108.0,
                };
                let fine = 8.0 * (stereo(r) + ways) as f64 + one * unison;
                return 10.0 + 15.0 * ways as f64 + even + fine * Oversampler::factor(r.rate) as f64 + drawn;
            }
            10.0 + even + 19.0 * unison + drawn
        },
        memory: |r| if warps(r) { Warp::BYTES as f64 } else { 0.0 },
        make: |s| {
            match Source::new(s, s.choice("morph") == 1) {
                Source::Computed(waves) => table(s, waves),
                Source::Own(waves) => table(s, waves),
            }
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
    fn restart(&mut self, key: u64, _: f64) -> bool {
        self.key = key;
        self.state = [[0.0; 6]; 2];
        true
    }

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

struct Grains<const N: usize> {
    pitch: Pitch,
    waves: Waves<N>,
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

impl<const N: usize> Module for Grains<N> {
    fn restart(&mut self, key: u64, _: f64) -> bool {
        self.key = key;
        self.live.clear();
        self.count = 0;
        self.wait = 0.0;
        true
    }

    fn run(&mut self, io: &mut Io) {
        let mut hz = [0.0; BLOCK];
        self.pitch.fill(io, &mut hz);
        let [density, size, position, scatter, jitter, spread] = self.p;
        *io.out = Buf::ZERO;
        let (bank, places) = (self.waves.frames(), self.waves.places());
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
                    let at = (v(position) + r(4) * v(scatter)).clamp(0.0, 1.0);
                    self.live.push(Grain {
                        phase: r(2) * 0.5 + 0.5,
                        ratio: (r(3) * v(jitter) / 1200.0).exp2(),
                        t: 0.0,
                        step: 1.0 / len.max(16.0),
                        place: if places.is_empty() {
                            at
                        } else {
                            place(places, at)
                        },
                        pan: ((1.0 - side).min(1.0), (1.0 + side).min(1.0)),
                    });
                }
                self.count += 1;
            }
            let (mut l, mut r) = (0.0, 0.0);
            for g in &mut self.live {
                let dt = hz * g.ratio / self.rate;
                let x = g.place * (bank.len() - 1) as f64;
                let wave = &bank[(x + 0.5) as usize];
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

fn cloud<const N: usize>(s: &Setup, waves: Waves<N>) -> Box<dyn Module> {
    Box::new(Grains {
        pitch: Pitch::new(s),
        waves,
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
}

pub(super) fn grains() -> ModuleDef {
    let mut params = vec![
        ParamDef::choice("bank", BANKS, "glass", "the waves a grain is cut from"),
        ParamDef::frames(
            "frames",
            "waves of your own, in place of `bank`, as in `wavetable`; a grain takes the nearest",
        ),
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
        make: |s| match Source::new(s, false) {
            Source::Computed(waves) => cloud(s, waves),
            Source::Own(waves) => cloud(s, waves),
        },
        ..ModuleDef::blank()
    }
}
