use autosynth::Live;
use std::f64::consts::PI;

#[derive(Clone, Copy)]
pub struct Rate {
    pub host: f64,
    pub engine: u32,
}

impl Rate {
    pub fn new(host: f64) -> Self {
        Self {
            host,
            engine: host.round().clamp(22_050.0, 192_000.0) as u32,
        }
    }

    fn step(self) -> f64 {
        f64::from(self.engine) / self.host
    }

    fn radius(self) -> usize {
        if self.step() == 1.0 {
            0
        } else {
            (24.0 * self.step().max(1.0)).ceil() as usize
        }
    }

    pub fn latency(self) -> usize {
        // Allow for the longest factory limiter, rounding and the decimator.
        let frames = self.engine.div_ceil(100) as usize + 64 + self.radius();
        (frames as f64 / self.step()).ceil() as usize
    }

    pub fn output(self, latency: usize) -> Option<Output> {
        let delay = self
            .latency()
            .checked_sub(((latency + self.radius()) as f64 / self.step()).round() as usize)?;
        Some(Output {
            converter: (self.radius() > 0).then(|| Converter::new(self)),
            delay: vec![[0.0; 2]; delay],
            cursor: 0,
        })
    }
}

pub struct Output {
    converter: Option<Converter>,
    delay: Vec<[f32; 2]>,
    cursor: usize,
}

impl Output {
    pub fn reset(&mut self) {
        self.delay.fill([0.0; 2]);
        self.cursor = 0;
        if let Some(c) = &mut self.converter {
            c.phase = 1.0;
            c.history.fill([0.0; 2]);
        }
    }

    pub fn render(&mut self, live: &mut Live, left: &mut [f32], right: &mut [f32]) {
        if let Some(converter) = &mut self.converter {
            for (l, r) in left.iter_mut().zip(right.iter_mut()) {
                [*l, *r] = converter.frame(live);
            }
        } else {
            live.process(left, right);
        }
        if !self.delay.is_empty() {
            for (l, r) in left.iter_mut().zip(right) {
                [*l, *r] = std::mem::replace(&mut self.delay[self.cursor], [*l, *r]);
                self.cursor = (self.cursor + 1) % self.delay.len();
            }
        }
    }
}

// Only fractional rates and rates outside Live's range need conversion.
struct Converter {
    step: f64,
    phase: f64,
    history: Vec<[f32; 2]>,
    kernels: Vec<f32>,
}

const PHASES: usize = 512;

impl Converter {
    fn new(rate: Rate) -> Self {
        let step = rate.step();
        let cut = 0.94 / step.max(1.0);
        let radius = rate.radius();
        let size = 2 * radius;
        let mut kernels = vec![0.0; size * (PHASES + 1)];
        for (i, kernel) in kernels.chunks_exact_mut(size).enumerate() {
            let frac = i as f64 / PHASES as f64;
            for (k, h) in kernel.iter_mut().enumerate() {
                let x = PI * (k as f64 + frac - radius as f64);
                let angle = x / radius as f64;
                let window = 0.42 + 0.5 * angle.cos() + 0.08 * (2.0 * angle).cos();
                let sinc = if x == 0.0 { cut } else { (x * cut).sin() / x };
                *h = (window * sinc) as f32;
            }
            let sum: f32 = kernel.iter().sum();
            for h in kernel {
                *h /= sum;
            }
        }
        Self {
            step,
            phase: 1.0,
            history: vec![[0.0; 2]; size],
            kernels,
        }
    }

    fn frame(&mut self, live: &mut Live) -> [f32; 2] {
        let size = self.history.len();
        let frames = self.phase as usize;
        self.phase -= frames as f64;
        if frames > 0 {
            // At most 23 input samples per frame at the lowest supported rate.
            let (mut l, mut r) = ([0.0; 24], [0.0; 24]);
            live.process(&mut l[..frames], &mut r[..frames]);
            self.history.copy_within(..size - frames, frames);
            for k in 0..frames {
                self.history[frames - k - 1] = [l[k], r[k]];
            }
        }
        let start = (self.phase * PHASES as f64).round() as usize * size;
        self.phase += self.step;
        let mut out = [0.0; 2];
        for (x, h) in self.history.iter().zip(&self.kernels[start..]) {
            out[0] += x[0] * h;
            out[1] += x[1] * h;
        }
        out
    }
}
