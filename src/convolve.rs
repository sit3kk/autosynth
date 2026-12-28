//! Convolution with a long impulse response, without delay.

use crate::registry::BLOCK;
use std::f64::consts::TAU;
use std::ops::{Add, Mul, Sub};

/// How many times longer the parts of a stage are than those before.
const GROWTH: usize = 8;

/// A radix-2 transform with its turns kept. The spectrum stays in the order
/// the passes leave it in, the bits of its places reversed, which a product
/// does not mind.
pub(crate) struct Fft<T> {
    /// For each half of a pass, from the shortest: cosines, then sines.
    turns: Vec<[Vec<T>; 2]>,
}

impl<T> Fft<T>
where
    T: Copy + Add<Output = T> + Sub<Output = T> + Mul<Output = T>,
{
    /// `as_t` rounds to the numbers it works with.
    pub(crate) fn new(n: usize, as_t: fn(f64) -> T) -> Self {
        let turns = (1..n.ilog2()).map(|bit| {
            let half = 1usize << bit;
            let step = TAU / (2 * half) as f64;
            [f64::cos, f64::sin].map(|f| (0..half).map(|k| as_t(f(step * k as f64))).collect())
        });
        Fft {
            turns: turns.collect(),
        }
    }

    pub(crate) fn forward(&self, re: &mut [T], im: &mut [T]) {
        for [cos, sin] in self.turns.iter().rev() {
            let half = cos.len();
            for (re, im) in re
                .chunks_exact_mut(2 * half)
                .zip(im.chunks_exact_mut(2 * half))
            {
                let ((ar, br), (ai, bi)) = (re.split_at_mut(half), im.split_at_mut(half));
                let a = ar.iter_mut().zip(ai);
                let b = br.iter_mut().zip(bi);
                for (((ar, ai), (br, bi)), (&c, &s)) in a.zip(b).zip(cos.iter().zip(sin)) {
                    let (r, i) = (*ar - *br, *ai - *bi);
                    *ar = *ar + *br;
                    *ai = *ai + *bi;
                    *br = r * c + i * s;
                    *bi = i * c - r * s;
                }
            }
        }
        pairs(re);
        pairs(im);
    }

    /// Leaves out the division by the length.
    pub(crate) fn inverse(&self, re: &mut [T], im: &mut [T]) {
        pairs(re);
        pairs(im);
        for [cos, sin] in &self.turns {
            let half = cos.len();
            for (re, im) in re
                .chunks_exact_mut(2 * half)
                .zip(im.chunks_exact_mut(2 * half))
            {
                let ((ar, br), (ai, bi)) = (re.split_at_mut(half), im.split_at_mut(half));
                let a = ar.iter_mut().zip(ai);
                let b = br.iter_mut().zip(bi);
                for (((ar, ai), (br, bi)), (&c, &s)) in a.zip(b).zip(cos.iter().zip(sin)) {
                    let (r, i) = (*br * c - *bi * s, *bi * c + *br * s);
                    *br = *ar - r;
                    *bi = *ai - i;
                    *ar = *ar + r;
                    *ai = *ai + i;
                }
            }
        }
    }
}

/// The pass over neighbours, which turns nothing.
fn pairs<T: Copy + Add<Output = T> + Sub<Output = T>>(x: &mut [T]) {
    for x in x.chunks_exact_mut(2) {
        (x[0], x[1]) = (x[0] + x[1], x[0] - x[1]);
    }
}

/// Spectra one after another: real parts, then imaginary ones.
type Spectra = [Vec<f32>; 2];

/// One stretch of the response, in parts of one length.
struct Stage {
    size: usize,
    fft: Fft<f64>,
    parts: usize,
    response: Spectra,
    past: Spectra,
    /// Whether a spectrum of `past` holds more than silence.
    loud: Vec<bool>,
    head: usize,
    at: usize,
    input: Vec<f64>,
    work: [Vec<f64>; 2],
    sum: Spectra,
    /// What this stage adds from `at` on, left and right, and after it the
    /// half that runs into the next part.
    out: [Vec<f64>; 2],
}

impl Stage {
    fn new(size: usize, h: [&[f64]; 2]) -> Self {
        let (n, parts) = (2 * size, h[0].len().div_ceil(size));
        let fft = Fft::new(n, |x| x);
        let mut response = [Vec::new(), Vec::new()];
        for part in 0..parts {
            // Both sides at once: the right one is the imaginary part.
            let mut x = h.map(|h| {
                let h = &h[part * size..h.len().min((part + 1) * size)];
                let mut x: Vec<f64> = h.iter().map(|h| h / n as f64).collect();
                x.resize(n, 0.0);
                x
            });
            let [re, im] = &mut x;
            fft.forward(re, im);
            for (all, x) in response.iter_mut().zip(&x) {
                all.extend(x.iter().map(|x| *x as f32));
            }
        }
        Stage {
            size,
            fft,
            parts,
            response,
            past: [(); 2].map(|_| vec![0.0; parts * n]),
            loud: vec![false; parts],
            head: 0,
            at: 0,
            input: vec![0.0; size],
            work: [(); 2].map(|_| vec![0.0; n]),
            sum: [(); 2].map(|_| vec![0.0; n]),
            out: [(); 2].map(|_| vec![0.0; n]),
        }
    }

    fn clear_sum(&mut self) {
        for x in &mut self.sum {
            x.fill(0.0);
        }
    }

    fn add(&mut self, head: usize, parts: std::ops::Range<usize>) {
        let n = 2 * self.size;
        let [re, im] = &mut self.sum;
        for part in parts {
            let old = (head + self.parts - part) % self.parts;
            if !self.loud[old] {
                continue;
            }
            let [xr, xi] = [0, 1].map(|c| &self.past[c][old * n..][..n]);
            let [hr, hi] = [0, 1].map(|c| &self.response[c][part * n..][..n]);
            for (((re, im), (xr, xi)), (hr, hi)) in re
                .iter_mut()
                .zip(im.iter_mut())
                .zip(xr.iter().zip(xi))
                .zip(hr.iter().zip(hi))
            {
                *re += xr * hr - xi * hi;
                *im += xr * hi + xi * hr;
            }
        }
    }

    // Only the capped live stage can have this many parts. All but part
    // zero use input already in the ring. Divide them across the blocks
    // leading up to the next turn, before it overwrites the oldest slot.
    fn ahead(&mut self, n: usize) {
        if self.at == 0 {
            self.clear_sum();
        }
        let part = |at| 1 + at * (self.parts - 1) / self.size;
        self.add(
            (self.head + 1) % self.parts,
            part(self.at)..part(self.at + n),
        );
    }

    /// Takes a full `input` in and moves `out` on by one part.
    fn turn(&mut self) {
        let (size, n) = (self.size, 2 * self.size);
        self.at = 0;
        self.head = (self.head + 1) % self.parts;
        let head = self.head;
        self.loud[head] = self.input.iter().any(|x| *x != 0.0);
        if self.loud[head] {
            let [re, im] = &mut self.work;
            re[..size].copy_from_slice(&self.input);
            re[size..].fill(0.0);
            im.fill(0.0);
            self.fft.forward(re, im);
            for (past, x) in self.past.iter_mut().zip(&self.work) {
                for (past, x) in past[head * n..].iter_mut().zip(x) {
                    *past = *x as f32;
                }
            }
        }
        for out in &mut self.out {
            out.copy_within(size.., 0);
            out[size..].fill(0.0);
        }
        if !self.loud.contains(&true) {
            return;
        }
        if self.parts > 2 * GROWTH {
            // The older spectra have already been added while input filled.
            self.add(head, 0..1);
        } else {
            self.clear_sum();
            self.add(head, 0..self.parts);
        }
        for (work, sum) in self.work.iter_mut().zip(&self.sum) {
            for (x, y) in work.iter_mut().zip(sum) {
                *x = f64::from(*y);
            }
        }
        let [re, im] = &mut self.work;
        self.fft.inverse(re, im);
        for (out, x) in self.out.iter_mut().zip(&self.work) {
            for (out, x) in out.iter_mut().zip(x) {
                *out += x;
            }
        }
    }
}

/// One input convolved with a left and a right response. The start of the
/// response is done in parts of a block, the rest in ever longer ones, each
/// ready by the time it is heard, so nothing comes late.
pub struct Convolver {
    stages: Vec<Stage>,
    length: usize,
    /// Samples until the last sound of the input has left.
    left: usize,
}

/// Length of the parts and where they end in the response, for each stage.
fn stages(length: usize, limit: usize) -> Vec<(usize, usize)> {
    let mut all = Vec::new();
    let mut size = BLOCK;
    loop {
        // Longer parts pay when there are at least two of them.
        if size >= limit || length <= 2 * GROWTH * size {
            all.push((size, length));
            return all;
        }
        all.push((size, GROWTH * size));
        size *= GROWTH;
    }
}

impl Convolver {
    pub(crate) fn clear(&mut self) {
        self.left = 0;
        for s in &mut self.stages {
            s.head = 0;
            s.at = 0;
            // Invalidate the stored spectra. Input and sums are overwritten
            // from the beginning of the next part before they are read.
            s.loud.fill(false);
            for channel in &mut s.out {
                channel.fill(0.0);
            }
        }
    }

    /// From the left and the right response, equally long and not empty.
    pub fn new(response: [&[f64]; 2]) -> Self {
        Self::with_limit(response, usize::MAX)
    }

    // Bound the forward and inverse transforms due in any one live block.
    pub(crate) fn live(response: [&[f64]; 2]) -> Self {
        Self::with_limit(response, 2048)
    }

    fn with_limit(response: [&[f64]; 2], limit: usize) -> Self {
        let length = response[0].len();
        assert!(length > 0 && response[1].len() == length);
        let mut from = 0;
        let stage = |(size, end)| {
            let s = Stage::new(size, response.map(|h| &h[from..end]));
            from = end;
            s
        };
        Convolver {
            stages: stages(length, limit).into_iter().map(stage).collect(),
            length,
            left: 0,
        }
    }

    /// One block; only the last may be shorter than [`BLOCK`]. After the
    /// response to the last sample that is not 0, the output is exactly 0.
    pub fn run(&mut self, x: &[f64], out: [&mut [f64]; 2]) {
        let n = x.len();
        let [l, r] = out;
        l[..n].fill(0.0);
        r[..n].fill(0.0);
        for (k, s) in self.stages.iter_mut().enumerate() {
            s.input[s.at..s.at + n].copy_from_slice(x);
            if k == 0 {
                s.input[n..].fill(0.0);
                s.turn();
            }
            for (o, x) in [&mut *l, &mut *r].into_iter().zip(&s.out) {
                for (o, x) in o.iter_mut().zip(&x[s.at..s.at + n]) {
                    *o += x;
                }
            }
            if k > 0 {
                if s.parts > 2 * GROWTH {
                    s.ahead(n);
                }
                s.at += n;
                if s.at == s.size {
                    s.turn();
                }
            }
        }
        for i in 0..n {
            if x[i] != 0.0 {
                self.left = self.length;
            }
            if self.left == 0 {
                l[i] = 0.0;
                r[i] = 0.0;
            }
            self.left = self.left.saturating_sub(1);
        }
    }

    /// Bytes held for a response of so many samples.
    pub(crate) fn memory(length: usize) -> f64 {
        32.0 * length as f64
    }

    /// Passes of a transform and products of spectra it takes for each sample
    /// with a response of so many samples.
    pub(crate) fn work(length: usize) -> (f64, f64) {
        let mut from = 0;
        stages(length, usize::MAX)
            .into_iter()
            .fold((0.0, 0.0), |(passes, parts), (size, end)| {
                let more = (end - from).div_ceil(size);
                from = end;
                (
                    passes + 4.0 * f64::from(size.ilog2() + 1),
                    parts + 2.0 * more as f64,
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_live_responses_limit_transforms_and_spread_products() {
        let response = vec![1.0; 262_144];
        let mut live = Convolver::live([&response; 2]);
        assert!(live.stages.iter().all(|s| s.size <= 2048));
        // At DC each part of ones contributes exactly half its input
        // spectrum. Seed the history with unit spectra to count products.
        let tail = live.stages.last_mut().unwrap();
        tail.loud.fill(true);
        tail.past[0].fill(1.0);
        let blocks = tail.size / BLOCK;
        let parts = tail.parts;
        let mut previous = 0.0;
        for _ in 0..blocks {
            live.run(&[0.0; BLOCK], [&mut [0.0; BLOCK], &mut [0.0; BLOCK]]);
            let done = 2.0 * live.stages.last().unwrap().sum[0][0];
            assert!((done - previous) <= parts.div_ceil(blocks) as f32);
            previous = done;
        }
        // The newest input is silent, so only the older parts count.
        assert_eq!(previous, (parts - 1) as f32);
    }

    #[test]
    fn live_parts_bound_the_transform_and_keep_the_tail() {
        let mut h = vec![0.0; 96001];
        for i in [0, 2047, 2048, 16384, 65535, 96000] {
            h[i] = 0.25;
        }
        let mut room = Convolver::live([&h, &h]);
        assert!(room.stages.iter().all(|s| s.size <= 2048));
        let mut x = [0.; BLOCK];
        x[0] = 1.;
        for part in h.chunks(BLOCK) {
            let (mut l, mut r) = ([0.; BLOCK], [0.; BLOCK]);
            room.run(&x, [&mut l, &mut r]);
            for y in [l, r] {
                assert!(y.iter().zip(part).all(|(a, b)| (a - b).abs() < 1e-6));
            }
            x.fill(0.);
        }
    }
}
