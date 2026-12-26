//! The warps of a wavetable. One cycle is bent, its partials are taken, those
//! that would alias are left out, and it is drawn again: what is played has no
//! partial but multiples of the pitch.

use crate::convolve::Fft;
use crate::dsp::{hermite, lagrange, Wave, FINE, TOP_HARMONIC};
use crate::registry::BLOCK;
use std::f64::consts::TAU;
use std::sync::OnceLock;

pub(super) const WARPS: &[&str] = &["none", "sync", "squeeze", "mirror", "fold"];

/// The octaves that `sync` goes up.
const SYNC: f64 = 4.0;
/// The part of a cycle that `squeeze` leaves at the least.
const NARROWEST: f64 = 0.05;
/// How many times over `fold` drives the wave.
const FOLD: f64 = 8.0;

/// The part of a cycle of the faster wave in which `sync` starts again.
const OVER: f64 = 0.25;
/// The last place in a cycle.
const ALMOST: f64 = 1.0 - f64::EPSILON;

/// The fewest samples there is a transform for.
const LEAST: usize = 32;
/// The shortest and the longest cycle that is drawn.
const SIZES: (usize, usize) = (1024, 4096);
/// The longest time from one cycle to the next, in seconds.
const SLOW: f64 = 0.002;
/// How far a setting may move from one cycle to the next: for `sync`, and for
/// the other warps.
const STEPS: [f64; 2] = [0.002, 0.007];
/// A move of less than this is none.
const STILL: f64 = 1e-5;

struct Transforms {
    /// For half of each size, from `LEAST`.
    fft: Vec<Fft<f32>>,
    /// Cosine and sine of each part of the longest cycle.
    turn: Vec<(f32, f32)>,
}

impl Transforms {
    fn plan(&self, n: usize) -> &Fft<f32> {
        &self.fft[(n.ilog2() - LEAST.ilog2()) as usize]
    }

    fn turn(&self, k: usize, n: usize) -> (f32, f32) {
        self.turn[k * (SIZES.1 / n)]
    }
}

/// Where the transform of `n` real samples keeps partial `k`.
fn place(k: usize, n: usize) -> usize {
    k.reverse_bits() >> (usize::BITS - (n / 2).ilog2())
}

fn transforms() -> &'static Transforms {
    static T: OnceLock<Transforms> = OnceLock::new();
    T.get_or_init(|| Transforms {
        fft: (LEAST.ilog2()..=SIZES.1.ilog2())
            .map(|bit| Fft::new(1 << (bit - 1), |x| x as f32))
            .collect(),
        turn: (0..SIZES.1)
            .map(|k| {
                let (s, c) = (TAU * k as f64 / SIZES.1 as f64).sin_cos();
                (c as f32, s as f32)
            })
            .collect(),
    })
}

fn peak(x: impl Iterator<Item = f64>) -> f64 {
    x.fold(1e-9, |a, x| a.max(x.abs()))
}

/// The mean power, without what the cycle has of a constant.
fn power(x: &[f64]) -> f64 {
    let n = x.len() as f64;
    let mean = x.iter().sum::<f64>() / n;
    (x.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / n).max(1e-18)
}

/// A cycle with partial `k` divided by `k` squared, in the same phase and at
/// any level: summed up twice, once from each side of a sample.
fn round(y: &mut [f64]) {
    let level = |y: &mut [f64], times: f64| {
        let mean = y.iter().sum::<f64>() / y.len() as f64;
        y.iter_mut().for_each(|y| *y = (*y - mean) * times);
    };
    level(y, 1.0);
    let mut sum = 0.0;
    for y in &mut *y {
        sum += *y;
        *y = sum;
    }
    level(y, -1.0);
    sum = 0.0;
    for y in &mut *y {
        sum += std::mem::replace(y, sum);
    }
    level(y, 1.0);
}

fn size_for(partials: usize, times: usize) -> usize {
    (partials * times)
        .next_power_of_two()
        .clamp(SIZES.0, SIZES.1)
}

/// The settings a cycle is drawn for.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct Want {
    pub(super) amount: f64,
    pub(super) position: f64,
    /// The table of [`Wave::level`].
    pub(super) level: f64,
}

/// One cycle as it is played.
struct Cycle {
    want: Want,
    /// Where the cycle bends: the ratio of `sync`, or the part of the cycle
    /// before the rest or the way back.
    shape: f64,
    /// The samples, with the two before them and the three after them; none
    /// where the wave is as it was.
    y: Vec<f32>,
    /// The same with the lower half of the partials, and half of these, down to
    /// one, for a phase that is bent.
    fewer: Vec<Vec<f32>>,
    used: usize,
}

impl Cycle {
    fn new(bent: bool) -> Self {
        let mut fewer = Vec::new();
        let mut left = TOP_HARMONIC / 2;
        while bent && left > 0 {
            let drawn = (8 * left).next_power_of_two().clamp(LEAST, SIZES.1);
            fewer.push(Vec::with_capacity(drawn + 6));
            left /= 2;
        }
        Self {
            want: Want {
                amount: 0.0,
                position: 0.0,
                level: 0.0,
            },
            shape: 1.0,
            y: Vec::with_capacity(SIZES.1 + 6),
            fewer,
            used: 0,
        }
    }

    #[inline]
    fn read(&self, phase: f64) -> f64 {
        Self::one(&self.y, phase)
    }

    #[inline]
    fn one(y: &[f32], phase: f64) -> f64 {
        let size = y.len() - 5;
        let x = phase * size as f64;
        let i = (x as usize).min(size - 1);
        let y = &y[i..i + 6];
        lagrange(x - i as f64, |k| f64::from(y[k]))
    }

    /// With the partials that an [`octave`](crate::dsp::octave) has room for.
    #[inline]
    fn read_at(&self, phase: f64, (k, f): (usize, f64)) -> f64 {
        let first = 0.5 * self.want.level;
        let table = |k: usize| match k.saturating_sub(first as usize).min(self.used) {
            0 => &self.y,
            k => &self.fewer[k - 1],
        };
        let (a, b) = (Self::one(table(k), phase), Self::one(table(k + 1), phase));
        a + (b - a) * f
    }
}

/// A cycle of the wave without a warp, with the sample before it and the two
/// after it.
struct Plain(Vec<f32>);

impl Plain {
    #[inline]
    fn read(&self, phase: f64) -> f64 {
        let size = self.0.len() - 3;
        let x = phase * size as f64;
        let i = (x as usize).min(size - 1);
        let y = &self.0[i..i + 4];
        let [a, b, c, d] = [y[0], y[1], y[2], y[3]].map(f64::from);
        hermite(x - i as f64, a, b, c, d)
    }
}

pub(super) struct Warp {
    drawing: Drawing,
    from: Cycle,
    to: Cycle,
    /// Samples from one to the other, and how many of them have passed.
    span: f64,
    at: f64,
    /// The most blocks from one to the other.
    slow: f64,
    started: bool,
}

struct Drawing {
    kind: usize,
    plain: [Plain; 2],
    round: Vec<f64>,
    partials: Vec<(f32, f32)>,
    x: Vec<f64>,
    re: Vec<f32>,
    im: Vec<f32>,
}

impl Warp {
    // Two full input tables, FFT work space and two sets of output octaves.
    pub(super) const BYTES: usize = 2 * FINE * 4 + 14 * SIZES.1 * 4 + 1024;

    pub(super) fn new(kind: usize, rate: f64, bent: bool) -> Self {
        transforms();
        Warp {
            drawing: Drawing {
                kind,
                plain: std::array::from_fn(|_| Plain(Vec::with_capacity(FINE + 3))),
                round: Vec::with_capacity(SIZES.1),
                partials: Vec::with_capacity(TOP_HARMONIC),
                x: Vec::with_capacity(SIZES.1),
                re: Vec::with_capacity(SIZES.1 / 2),
                im: Vec::with_capacity(SIZES.1 / 2),
            },
            from: Cycle::new(bent),
            to: Cycle::new(bent),
            span: 1.0,
            at: 1.0,
            slow: (rate * SLOW / BLOCK as f64).round().max(1.0),
            started: false,
        }
    }

    pub(super) fn restart(&mut self) {
        self.started = false;
        self.span = 1.0;
        self.at = 1.0;
    }

    /// The level a cycle is drawn for whose phase is bent, at a step a sample:
    /// where it is slow, two octaves more of its partials are heard.
    pub(super) fn widest(step: f64) -> f64 {
        2.0 * (0.5 * Wave::level(0.25 * step)).floor()
    }

    /// Gets ready for a block that starts with one setting and ends with
    /// another. `wave(out, position, level)` gives a cycle of the wave without a
    /// warp, with the sample before it and the two after it.
    pub(super) fn aim(&mut self, start: Want, end: Want, wave: &impl Fn(&mut Vec<f32>, f64, f64)) {
        if !self.started {
            self.started = true;
            self.drawing.draw(&mut self.to, start, wave);
            self.at = self.span;
        }
        // Half an octave up, the partials of the old pitch would alias.
        let level = end.level;
        let still = self.at >= self.span;
        if level > self.to.want.level + 0.9 || !still && level > self.from.want.level + 0.9 {
            if !still {
                let want = self.from.want;
                self.drawing
                    .draw(&mut self.from, Want { level, ..want }, wave);
            }
            let want = self.to.want;
            self.drawing
                .draw(&mut self.to, Want { level, ..want }, wave);
        }
        if !still {
            return;
        }
        let was = self.to.want;
        let moved = (end.amount - was.amount)
            .abs()
            .max((end.position - was.position).abs());
        if moved < STILL
            && (end.level - was.level).abs() < 0.25
            && (end.amount == 0.0) == (was.amount == 0.0)
        {
            return;
        }
        let time = if self.at < self.span + BLOCK as f64 {
            self.span
        } else {
            BLOCK as f64
        };
        std::mem::swap(&mut self.from, &mut self.to);
        self.drawing.draw(&mut self.to, end, wave);
        self.at = 0.0;
        // As fast as it moved since the last cycle, or in the last block.
        let step = STEPS[usize::from(self.drawing.kind > 1)];
        let blocks = step / moved * time / BLOCK as f64;
        self.span = BLOCK as f64 * blocks.floor().clamp(1.0, self.slow);
    }

    /// Moves on by a block.
    pub(super) fn pass(&mut self, n: usize) {
        self.at += n as f64;
    }

    /// The sample `i` of the block; `plain` is the wave without a warp.
    #[inline]
    pub(super) fn read(&self, phase: f64, i: usize, plain: impl Fn(f64) -> f64) -> f64 {
        self.at(phase, (i + 1) as f64, plain, Cycle::read)
    }

    /// The same at any time of the block, for a phase that is bent.
    #[inline]
    pub(super) fn read_at(
        &self,
        phase: f64,
        time: f64,
        octave: (usize, f64),
        plain: impl Fn(f64) -> f64,
    ) -> f64 {
        self.at(phase, time, plain, |c, phase| c.read_at(phase, octave))
    }

    #[inline]
    fn at(
        &self,
        phase: f64,
        time: f64,
        plain: impl Fn(f64) -> f64,
        read: impl Fn(&Cycle, f64) -> f64,
    ) -> f64 {
        let one = |c: &Cycle, phase: f64| {
            if c.y.is_empty() {
                plain(phase)
            } else {
                read(c, phase)
            }
        };
        let t = (self.at + time) / self.span;
        if t >= 1.0 || self.from.y.is_empty() && self.to.y.is_empty() {
            return one(&self.to, phase);
        }
        // Both are read where they stand in the cycle as this one does, or
        // what moves along the cycle would be heard twice.
        let shape = self.from.shape + (self.to.shape - self.from.shape) * t;
        let a = one(&self.from, self.along(phase, shape, self.from.shape));
        let b = one(&self.to, self.along(phase, shape, self.to.shape));
        a + (b - a) * t
    }

    /// The place in a cycle of shape `to` that `phase` has in one of `from`.
    #[inline]
    fn along(&self, phase: f64, from: f64, to: f64) -> f64 {
        let (knee, there) = match self.drawing.kind {
            1 => {
                let knee = 1.0 - OVER / from;
                (knee, (knee * from / to).min(1.0))
            }
            2 | 3 => (from, to),
            _ => return phase,
        };
        let p = if phase < knee {
            phase * there / knee
        } else {
            there + (phase - knee) * (1.0 - there) / (1.0 - knee)
        };
        p.min(ALMOST)
    }
}

impl Drawing {
    fn draw(&mut self, cycle: &mut Cycle, want: Want, wave: &impl Fn(&mut Vec<f32>, f64, f64)) {
        let a = want.amount;
        let shape = match self.kind {
            1 => (SYNC * a).exp2(),
            2 => 1.0 - (1.0 - NARROWEST) * a,
            3 => 1.0 - 0.5 * a,
            _ => 1.0,
        };
        cycle.want = want;
        cycle.shape = shape;
        cycle.y.clear();
        cycle.used = 0;
        if want.amount == 0.0 {
            return;
        }
        let most = Wave::highest(want.level);
        let size = size_for(most, 4);
        self.bend(size, want, shape, wave);
        self.partials(size, most, want.level);
        self.sum(most, size_for(most, 8), &mut cycle.y);
        let mut left = most / 2;
        for y in &mut cycle.fewer {
            if left == 0 {
                break;
            }
            let drawn = (8 * left).next_power_of_two().clamp(LEAST, SIZES.1);
            self.sum(left, drawn, y);
            cycle.used += 1;
            left /= 2;
        }
    }

    /// One cycle of the bent wave in `x`. Each stretch is read from a table
    /// that holds no more than its speed allows.
    fn bend(
        &mut self,
        size: usize,
        want: Want,
        shape: f64,
        wave: &impl Fn(&mut Vec<f32>, f64, f64),
    ) {
        let step = 1.0 / size as f64;
        let phases = (0..size).map(|i| i as f64 * step);
        let table = |y: &mut Plain, speed: f64| {
            y.0.clear();
            wave(&mut y.0, want.position, Wave::level(speed * step));
        };
        let [y, other] = &mut self.plain;
        self.x.clear();
        match self.kind {
            1 => {
                // At the end of the cycle it goes over to the run that leads
                // into the next one, so that it starts again without a jump.
                let over = OVER / shape;
                table(y, shape);
                self.x.extend(phases.map(|p| {
                    let run = p * shape;
                    let now = y.read(run - run as u32 as f64);
                    let t = (p - 1.0 + over) / over;
                    if t <= 0.0 {
                        return now;
                    }
                    let next = y.read(run - shape + 1.0);
                    now + (next - now) * t * t * (3.0 - 2.0 * t)
                }));
            }
            2 => {
                table(y, 1.0 / shape);
                self.x
                    .extend(phases.map(|p| y.read(if p < shape { p / shape } else { 0.0 })));
            }
            3 => {
                table(y, 1.0 / shape);
                table(other, 1.0 / (1.0 - shape));
                self.x.extend(phases.map(|p| {
                    if p < shape {
                        y.read(p / shape)
                    } else {
                        other.read(((1.0 - p) / (1.0 - shape)).min(ALMOST))
                    }
                }));
            }
            _ => {
                table(y, 1.0);
                self.x.extend(phases.map(|p| y.read(p)));
                // From the whole wave: the peak of what a pitch leaves of it
                // changes with the pitch.
                table(other, 0.0);
                let top = peak(other.0.iter().map(|x| f64::from(*x)));
                // What drives it on has no flat stretch: those of a square
                // would meet in the middle of a fold and leave silence.
                self.round.clear();
                self.round.extend_from_slice(&self.x);
                round(&mut self.round);
                let more = (FOLD - 1.0) * want.amount / peak(self.round.iter().copied());
                let was = power(&self.x);
                for (x, r) in self.x.iter_mut().zip(&self.round) {
                    let u = (*x / top + r * more + 1.0) * 0.25;
                    *x = 1.0 - (4.0 * (u - u.floor()) - 2.0).abs();
                }
                let gain = (was / power(&self.x)).sqrt();
                self.x.iter_mut().for_each(|x| *x *= gain);
            }
        }
    }

    /// Partials 1 to `most` of `x`, as cosine and sine.
    fn partials(&mut self, size: usize, most: usize, level: f64) {
        let t = transforms();
        let share = Wave::shares(level);
        let (re, im) = (&mut self.re, &mut self.im);
        re.clear();
        im.clear();
        re.extend(self.x.iter().step_by(2).map(|x| *x as f32));
        im.extend(self.x.iter().skip(1).step_by(2).map(|x| *x as f32));
        t.plan(size).forward(re, im);
        // Two real samples went in as one complex one: parted here.
        let one = |k: usize| {
            let (a, b) = (place(k, size), place(size / 2 - k, size));
            let (c, s) = t.turn(k, size);
            let (er, ei) = (re[a] + re[b], im[a] - im[b]);
            let (or, oi) = (im[a] + im[b], re[b] - re[a]);
            let g = (share(k) * 0.5 / size as f64) as f32;
            (g * (er + or * c + oi * s), g * (ei + oi * c - or * s))
        };
        self.partials.clear();
        self.partials.extend((1..=most).map(one));
    }

    /// Draws a cycle of these partials as `drawn` samples, with those round it.
    fn sum(&mut self, count: usize, drawn: usize, y: &mut Vec<f32>) {
        let partials = &self.partials[..count];
        let t = transforms();
        let (re, im) = (&mut self.re, &mut self.im);
        re.clear();
        im.clear();
        re.resize(drawn / 2, 0.0);
        im.resize(drawn / 2, 0.0);
        for (k, (r, i)) in (1..).zip(partials) {
            let (c, s) = t.turn(k, drawn);
            let (a, b) = (place(k, drawn), place(drawn / 2 - k, drawn));
            // The turn by which odd samples differ from even ones.
            let (or, oi) = (r * c - i * s, r * s + i * c);
            re[a] += r - oi;
            im[a] += i + or;
            re[b] += r + oi;
            im[b] += or - i;
        }
        t.plan(drawn).inverse(re, im);
        // Even samples are in `re` and odd ones in `im`.
        let round = re.iter().zip(&*im).cycle();
        let round = round.skip(drawn / 2 - 1).take(drawn / 2 + 3);
        y.clear();
        y.extend(round.flat_map(|(a, b)| [*a, *b]));
        y.truncate(drawn + 5);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dsp::bank;

    #[test]
    fn a_moving_cycle_is_near_one_drawn_for_every_sample() {
        const RATE: f64 = 96_000.0;
        let saw = |out: &mut Vec<f32>, _: f64, level: f64| bank(0)[2].cycle(level, 1.0, out);
        let step = 110.0 / RATE;
        let want = |i: usize| Want {
            amount: 0.2 + 0.5 * i as f64 / RATE,
            position: 0.0,
            level: Wave::level(step),
        };
        for (kind, name) in WARPS.iter().enumerate().skip(1) {
            let (mut moving, mut exact) =
                (Warp::new(kind, RATE, false), Warp::new(kind, RATE, false));
            let (mut off, mut all) = (0.0, 0.0);
            moving.aim(want(0), want(0), &saw);
            moving.pass(BLOCK);
            for start in (0..RATE as usize / 2).step_by(BLOCK) {
                moving.aim(want(start), want(start + BLOCK - 1), &saw);
                let i = start / BLOCK % BLOCK;
                let phase = (step * (start + i) as f64).fract();
                let is = moving.read(phase, i, |_| 0.0);
                // A cycle comes after the setting it is drawn for.
                let t = ((moving.at + (i + 1) as f64) / moving.span).min(1.0);
                let now = |f: fn(&Cycle) -> f64| f(&moving.from) * (1.0 - t) + f(&moving.to) * t;
                let amount = match kind {
                    1 => now(|c| c.shape).log2() / SYNC,
                    _ => now(|c| c.want.amount),
                };
                let there = Want { amount, ..want(0) };
                exact.drawing.draw(&mut exact.to, there, &saw);
                let should = exact.to.read(phase);
                off += (is - should).powi(2);
                all += should * should;
                moving.pass(BLOCK);
            }
            let db = 10.0 * (off / all).log10();
            assert!(db < -48.0, "{name}: {db:.1} dB");
        }
    }

    #[test]
    fn a_jump_up_leaves_no_partial_of_the_old_pitch() {
        let saw = |out: &mut Vec<f32>, _: f64, level: f64| bank(0)[2].cycle(level, 1.0, out);
        let want = |amount: f64, level: f64| Want {
            amount,
            position: 0.0,
            level,
        };
        for (kind, name) in WARPS.iter().enumerate().skip(1) {
            // From rest, and from the middle of a move.
            for moves in [false, true] {
                let mut warp = Warp::new(kind, 96_000.0, false);
                warp.aim(want(0.5, 1.0), want(0.5, 1.0), &saw);
                warp.pass(2 * BLOCK);
                if moves {
                    warp.aim(want(0.5005, 1.0), want(0.5005, 1.0), &saw);
                    warp.pass(BLOCK);
                }
                let last = want(warp.to.want.amount, 7.0);
                warp.aim(last, last, &saw);
                assert_eq!(warp.at < warp.span, moves, "{name}");
                let mut fresh = Warp::new(kind, 96_000.0, false);
                for c in [&warp.from, &warp.to].into_iter().skip(usize::from(!moves)) {
                    fresh
                        .drawing
                        .draw(&mut fresh.to, want(c.want.amount, 7.0), &saw);
                    assert!(c.y == fresh.to.y, "{name}");
                }
            }
        }
    }
}
