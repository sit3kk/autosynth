//! Small DSP parts shared by the modules: `f64`, single threaded, no state
//! outside the structs (the wavetables are constants computed once).

use crate::convolve::Fft;
use std::f64::consts::PI;
use std::sync::OnceLock;

/// SplitMix64's finaliser: a well-mixed 64-bit hash of `z`.
pub fn mix64(z: u64) -> u64 {
    let mut z = z.wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// A hash of a name (FNV-1a), the stable identity of a random stream.
pub fn name_key(name: &str) -> u64 {
    name.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

/// The number `index` of the random stream `key`, uniform in `[-1, 1)`. A
/// pure function: no order of calls can change it.
pub fn random_at(key: u64, index: i64) -> f64 {
    let z = mix64(key ^ mix64(index as u64));
    (z >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0
}

/// dB to a linear factor.
pub fn db(x: f64) -> f64 {
    10f64.powf(x / 20.0)
}

/// `tan(pi * hz / rate)`, the cutoff kept below 0.49 of the rate.
pub fn prewarp(hz: f64, rate: f64) -> f64 {
    (PI * (hz / rate).clamp(1e-6, 0.49)).tan()
}

/// A topology-preserving state-variable filter (12 dB/octave).
#[derive(Default, Clone, Copy)]
pub struct Svf {
    s1: f64,
    s2: f64,
}

impl Svf {
    /// One sample: low-pass, band-pass and high-pass. `k` is `1 / Q`.
    #[inline]
    pub fn tick(&mut self, x: f64, g: f64, k: f64) -> (f64, f64, f64) {
        let a1 = 1.0 / (1.0 + g * (g + k));
        let v3 = x - self.s2;
        let v1 = a1 * (self.s1 + g * v3);
        let v2 = self.s2 + g * v1;
        self.s1 = rest(2.0 * v1 - self.s1);
        self.s2 = rest(2.0 * v2 - self.s2);
        (v2, v1, x - k * v1 - v2)
    }
}

/// A state that has died away comes to 0: denormal numbers are slow.
#[inline]
pub fn rest(x: f64) -> f64 {
    if x.abs() < 1e-30 {
        0.0
    } else {
        x
    }
}

/// A one-pole low-pass.
#[derive(Default, Clone, Copy)]
pub struct OnePole {
    s: f64,
}

impl OnePole {
    /// The coefficient for a cutoff.
    pub fn coef(hz: f64, rate: f64) -> f64 {
        let g = prewarp(hz, rate);
        g / (1.0 + g)
    }

    /// One sample of the low-pass (the high-pass is `x - lp`).
    #[inline]
    pub fn lp(&mut self, x: f64, a: f64) -> f64 {
        let v = (x - self.s) * a;
        let y = v + self.s;
        self.s = rest(y + v);
        y
    }
}

/// Second-order allpasses of a half-band filter, the most one has.
const HALF: usize = 12;

/// Halves or doubles a rate without a pre-ring or a fixed delay: two chains of allpasses whose sum passes the
/// lower half of the band and whose difference passes the upper one.
#[derive(Clone)]
struct HalfBand {
    a: [f64; HALF],
    n: usize,
    x: [f64; HALF],
    y: [f64; HALF],
}

impl HalfBand {
    /// `edge` is the highest frequency to keep, against the higher rate (under
    /// 0.25); what lies over `0.5 - edge` is stopped by about 100 dB or more.
    /// An elliptic design in closed form (Valenzuela and Constantinides 1983).
    fn new(edge: f64) -> Self {
        let k = (PI * edge).tan().powi(2);
        let root = (1.0 - k * k).powf(0.25);
        let e = 0.5 * (1.0 - root) / (1.0 + root);
        let q = e + 2.0 * e.powi(5) + 15.0 * e.powi(9);
        // The stopband of an order is 4 q^(order / 2) in power.
        let mut n = 2;
        while n < HALF && 4.0 * q.powf(n as f64 + 0.5) > 1e-11 {
            n += 1;
        }
        let order = (2 * n + 1) as f64;
        let mut a = [0.0; HALF];
        for (c, a) in a.iter_mut().enumerate().take(n) {
            let w = (c + 1) as f64 * PI / order;
            let (mut num, mut den, mut sign) = (0.0, 0.5, 1.0);
            for i in 0..8 {
                let i = f64::from(i);
                num += sign * q.powf(i * (i + 1.0)) * ((2.0 * i + 1.0) * w).sin();
                sign = -sign;
                den += sign * q.powf((i + 1.0) * (i + 1.0)) * (2.0 * (i + 1.0) * w).cos();
            }
            let ww = (num * q.powf(0.25) / den).powi(2);
            let x = ((1.0 - ww * k) * (1.0 - ww / k)).sqrt() / (1.0 + ww);
            *a = (1.0 - x) / (1.0 + x);
        }
        HalfBand {
            a,
            n,
            x: [0.0; HALF],
            y: [0.0; HALF],
        }
    }

    #[inline]
    fn section(&mut self, i: usize, x: f64) -> f64 {
        let y = (x - self.y[i]) * self.a[i] + self.x[i];
        self.x[i] = x;
        self.y[i] = rest(y);
        y
    }

    /// The two chains, each fed one of two neighbouring samples.
    #[inline]
    fn chains(&mut self, mut even: f64, mut odd: f64) -> (f64, f64) {
        for i in (0..self.n - 1).step_by(2) {
            even = self.section(i, even);
            odd = self.section(i + 1, odd);
        }
        if self.n % 2 == 1 {
            even = self.section(self.n - 1, even);
        }
        (even, odd)
    }
}

/// Runs a part of a module at a multiple of the engine's rate.
#[derive(Clone)]
pub struct Oversampler {
    up: Vec<HalfBand>,
    down: Vec<HalfBand>,
}

impl Oversampler {
    pub(crate) fn clear(&mut self) {
        for s in self.up.iter_mut().chain(&mut self.down) {
            s.x.fill(0.0);
            s.y.fill(0.0);
        }
    }

    /// The power of two that brings `rate` to 352.8 kHz or more, at most `MOST`.
    pub fn factor(rate: f64) -> usize {
        ((352_800.0 / rate).ceil().max(1.0) as usize)
            .next_power_of_two()
            .min(Self::MOST)
    }

    /// The highest factor.
    pub const MOST: usize = 8;

    /// Runs at `factor(rate)` times `rate`.
    pub fn new(rate: f64) -> Self {
        let mut stages = Vec::new();
        let mut r = rate;
        for _ in 0..Self::factor(rate).trailing_zeros() {
            r *= 2.0;
            stages.push(HalfBand::new((20_500.0 / r).min(0.225)));
        }
        Oversampler {
            up: stages.clone(),
            down: stages,
        }
    }

    /// One sample through `f`, which is called for each sample of the higher
    /// rate in order.
    #[inline]
    pub fn run(&mut self, x: f64, mut f: impl FnMut(f64) -> f64) -> f64 {
        let mut b = self.up(x);
        for v in &mut b[..1 << self.up.len()] {
            *v = f(*v);
        }
        self.down(b)
    }

    /// How many samples of the lower rate `up` and `down` are late, at low
    /// frequencies.
    pub fn lag(&self) -> (f64, f64) {
        let (mut up, mut down, mut size) = (0.0, 0.0, 1.0);
        for s in &self.up {
            let all: f64 = s.a[..s.n].iter().map(|a| (1.0 - a) / (1.0 + a)).sum();
            up += (0.5 * all + 0.25) * size;
            down += (0.5 * all - 0.25) * size;
            size *= 0.5;
        }
        (up, down)
    }

    /// One sample as those of the higher rate; the first `factor` are used.
    #[inline]
    pub fn up(&mut self, x: f64) -> [f64; Self::MOST] {
        let mut b = [0.0; Self::MOST];
        b[0] = x;
        let mut n = 1;
        for s in &mut self.up {
            for i in (0..n).rev() {
                // Written from the back: the place of `i` is read first.
                b[2 * i] = b[i];
            }
            for i in 0..n {
                (b[2 * i], b[2 * i + 1]) = s.chains(b[2 * i], b[2 * i]);
            }
            n *= 2;
        }
        b
    }

    /// The samples of the higher rate as one.
    #[inline]
    pub fn down(&mut self, mut b: [f64; Self::MOST]) -> f64 {
        let mut n = 1 << self.down.len();
        for s in self.down.iter_mut().rev() {
            n /= 2;
            for i in 0..n {
                let (p, q) = s.chains(b[2 * i + 1], b[2 * i]);
                b[i] = 0.5 * (p + q);
            }
        }
        b[0]
    }
}

/// Takes out what lies over hearing, down to what a rate of 48 kHz has room
/// for. It has no part at a rate that low.
pub(crate) struct Cut {
    /// Each halves the band: a filter for each of the samples that lie so
    /// many apart that it reads them alone, and the last samples.
    stages: Vec<(Vec<HalfBand>, Vec<f64>)>,
    at: usize,
}

impl Cut {
    pub(crate) fn clear(&mut self) {
        self.at = 0;
        for (halves, last) in &mut self.stages {
            last.fill(0.0);
            for h in halves {
                h.x.fill(0.0);
                h.y.fill(0.0);
            }
        }
    }

    pub(crate) fn new(rate: f64) -> Self {
        let mut stages = Vec::new();
        let (mut r, mut apart) = (rate, 1);
        while r > 64_000.0 {
            let half = HalfBand::new((20_500.0 / r).min(0.225));
            stages.push((vec![half; 2 * apart], vec![0.0; apart]));
            r *= 0.5;
            apart *= 2;
        }
        Cut { stages, at: 0 }
    }

    /// How many samples it is late, at low frequencies.
    pub(crate) fn lag(&self) -> f64 {
        let one = |(halves, last): &(Vec<HalfBand>, Vec<f64>)| {
            let s = &halves[0];
            let all: f64 = s.a[..s.n].iter().map(|a| (1.0 - a) / (1.0 + a)).sum();
            (all + 0.5) * last.len() as f64
        };
        self.stages.iter().map(one).sum()
    }

    #[inline]
    pub(crate) fn run(&mut self, mut x: f64) -> f64 {
        for (halves, last) in &mut self.stages {
            let (which, place) = (self.at % halves.len(), self.at % last.len());
            let (p, q) = halves[which].chains(x, std::mem::replace(&mut last[place], x));
            x = 0.5 * (p + q);
        }
        self.at = self.at.wrapping_add(1);
        x
    }
}

/// How much of a voltage gets through a transistor pair or a diode: a curve
/// that bends like `tanh`, as a factor.
#[inline]
pub fn bend(v: f64) -> f64 {
    1.0 / (1.0 + v * v).sqrt()
}

/// A delay line read at a fractional distance (4-point Hermite).
#[derive(Clone)]
pub struct Delay {
    buf: Vec<f64>,
    at: usize,
}

impl Delay {
    /// A line that can be read up to `max` samples back.
    pub fn new(max: usize) -> Self {
        Delay {
            buf: vec![0.0; Self::len(max)],
            at: 0,
        }
    }

    fn len(max: usize) -> usize {
        (max + 8).next_power_of_two()
    }

    /// Bytes held by a line of so many samples.
    pub(crate) fn memory(max: usize) -> f64 {
        8.0 * Self::len(max) as f64
    }

    /// Empties it.
    pub fn clear(&mut self) {
        self.buf.fill(0.0);
    }

    /// Writes the newest sample.
    #[inline]
    pub fn push(&mut self, x: f64) {
        self.at = (self.at + 1) & (self.buf.len() - 1);
        self.buf[self.at] = x;
    }

    /// The sample `d` samples before the newest (whole).
    #[inline]
    pub fn back(&self, d: usize) -> f64 {
        self.buf[self.at.wrapping_sub(d) & (self.buf.len() - 1)]
    }

    /// The same at a fractional distance of at least 1.
    #[inline]
    pub fn read(&self, d: f64) -> f64 {
        let d = d.max(1.0);
        let i = d as usize;
        hermite(
            d - i as f64,
            self.back(i - 1),
            self.back(i),
            self.back(i + 1),
            self.back(i + 2),
        )
    }

    /// The same at a distance of at least 2, on the curve through six points:
    /// for a reading that moves fast, which a shorter curve makes noisy.
    #[inline]
    pub fn read_fine(&self, d: f64) -> f64 {
        let d = d.max(2.0);
        let i = d as usize;
        let t = d - i as f64;
        lagrange(t, |k| self.back(i + k - 2))
    }
}

/// The curve through six points `y`, at `t` from the third to the fourth.
#[inline]
pub(crate) fn lagrange(t: f64, y: impl Fn(usize) -> f64) -> f64 {
    let x: [f64; 6] = std::array::from_fn(|k| t + 2.0 - k as f64);
    // The products that the weights share are taken once.
    let (a, b, c) = (x[0] * x[1], x[2] * x[3], x[4] * x[5]);
    b * c * (5.0 * x[0] * y(1) - x[1] * y(0)) / 120.0
        + a * c * (x[2] * y(3) - x[3] * y(2)) / 12.0
        + a * b * (x[4] * y(5) - 5.0 * x[5] * y(4)) / 120.0
}

/// 4-point, 3rd-order Hermite interpolation between `b` and `c`.
#[inline]
pub fn hermite(t: f64, a: f64, b: f64, c: f64, d: f64) -> f64 {
    let c1 = 0.5 * (c - a);
    let c2 = a - 2.5 * b + 2.0 * c - 0.5 * d;
    let c3 = 0.5 * (d - a) + 1.5 * (b - c);
    ((c3 * t + c2) * t + c1) * t + b
}

/// In-place radix-2 FFT (`re.len()` a power of two); `inverse` leaves out
/// the division by the length.
pub fn fft(re: &mut [f64], im: &mut [f64], inverse: bool) {
    let n = re.len();
    debug_assert!(n.is_power_of_two() && im.len() == n);
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let sign = if inverse { 1.0 } else { -1.0 };
    let mut len = 2;
    while len <= n {
        let half = len / 2;
        let tw: Vec<(f64, f64)> = (0..half)
            .map(|k| (sign * 2.0 * PI * k as f64 / len as f64).sin_cos())
            .collect();
        for start in (0..n).step_by(len) {
            for (k, &(s, c)) in tw.iter().enumerate() {
                let (a, b) = (start + k, start + k + half);
                let (xr, xi) = (re[b] * c - im[b] * s, re[b] * s + im[b] * c);
                re[b] = re[a] - xr;
                im[b] = im[a] - xi;
                re[a] += xr;
                im[a] += xi;
            }
        }
        len *= 2;
    }
}

pub(crate) const TABLE: usize = 4096;
/// The size for a wave in which a high partial may be as loud as the first: it
/// is drawn as cleanly.
pub(crate) const FINE: usize = 4 * TABLE;
pub(crate) const TOP_HARMONIC: usize = 1024;
/// Two tables an octave, down to one harmonic.
const LEVELS: usize = 21;

/// One cycle stored band-limited at every half octave of pitch, so that no
/// harmonic above half the sample rate is ever read. A cycle is of `N` samples.
#[derive(Clone)]
pub struct Wave<const N: usize = TABLE> {
    levels: Vec<Vec<f32>>,
}

impl Wave {
    /// Builds the tables from harmonics given as (sine, cosine) amplitudes,
    /// harmonic 1 first, scaled so that the fullest table peaks at 1.
    pub fn from_harmonics(h: impl Fn(usize) -> (f64, f64)) -> Self {
        let amps: Vec<(f64, f64)> = (1..=TOP_HARMONIC).map(h).collect();
        let mut scale = 0.0;
        let levels = (0..LEVELS)
            .map(|l| {
                let (mut re, mut im) = (vec![0.0; TABLE], vec![0.0; TABLE]);
                for (i, &(s, c)) in amps.iter().take(Self::top(l)).enumerate() {
                    re[i + 1] = c;
                    im[i + 1] = -s;
                }
                fft(&mut re, &mut im, true);
                if l == 0 {
                    let peak = re.iter().fold(0.0f64, |a, x| a.max(x.abs()));
                    scale = if peak > 0.0 { 1.0 / peak } else { 0.0 };
                }
                let mut t: Vec<f32> = Vec::with_capacity(TABLE + 3);
                t.push((re[TABLE - 1] * scale) as f32);
                t.extend(re.iter().map(|x| (x * scale) as f32));
                t.push((re[0] * scale) as f32);
                t.push((re[1] * scale) as f32);
                t
            })
            .collect();
        Wave { levels }
    }

    /// Scales partials to the loudness of a [`bank`]. Those above hearing at A3
    /// count only where they are most of it, or low notes would be too loud.
    pub(crate) fn even(partials: &mut [(f64, f64)]) {
        const HEARD: usize = 90;
        let power = |from: usize, all: &[(f64, f64)]| -> f64 {
            let one = |(n, (s, c)): (usize, &(f64, f64))| heard(n, 0.5 * (s * s + c * c));
            (from + 1..).zip(all).map(one).sum()
        };
        let (low, high) = partials.split_at(HEARD);
        let (low, high) = (power(0, low), power(HEARD, high));
        let power = low.max(0.25 * (low + high)).max(1e-30);
        let g = (0.25 / power).sqrt();
        partials.iter_mut().for_each(|p| *p = (p.0 * g, p.1 * g));
    }

    /// The highest harmonic that is read at a `level`.
    pub(crate) fn highest(level: f64) -> usize {
        Self::top((level as usize + 1).min(LEVELS - 1))
    }

    /// How much of each harmonic is read at a `level`.
    pub(crate) fn shares(level: f64) -> impl Fn(usize) -> f64 {
        let l = level as usize;
        let f = level - l as f64;
        let [a, b] = [l + 1, l + 2].map(|l| Self::top(l.min(LEVELS - 1)));
        move |n| {
            let holds = |top: usize| if n <= top { 1.0 } else { 0.0 };
            holds(a) * (1.0 - f) + holds(b) * f
        }
    }

    /// The highest harmonic of a table.
    fn top(l: usize) -> usize {
        ((TOP_HARMONIC as f64 / 2f64.powf(l as f64 / 2.0) + 1e-9) as usize).max(1)
    }

    /// The (fractional) table for a phase step of `dt` cycles a sample.
    #[inline]
    pub fn level(dt: f64) -> f64 {
        (2.0 * (dt.abs() * 2.0 * TOP_HARMONIC as f64).max(0.5).log2())
            .clamp(-1.0, LEVELS as f64)
            .max(0.0)
    }
}

/// The octave of the tables for a phase that is bent and moves by `dt` cycles
/// a sample now, and how far the next one has faded in. A harmonic comes and
/// goes with the bends, so it takes an octave and starts and ends softly.
#[inline]
pub(crate) fn octave(dt: f64) -> (usize, f64) {
    let x = (dt * 2.0 * TOP_HARMONIC as f64).clamp(1.0, 1e6);
    let k = x.to_bits() >> 52 & 0x7FF;
    let f = x / f64::from_bits(k << 52) - 1.0;
    (k as usize - 1023, f * f * (3.0 - 2.0 * f))
}

impl Wave<FINE> {
    /// Bytes that one of [`Wave::from_partials`] holds.
    pub(crate) const BYTES: usize = (LEVELS - 1) * (FINE + 3) * size_of::<f32>();

    /// The tables of partials given as (sine, cosine), as large as they are.
    /// The first table is left out, as none is read under the second.
    pub(crate) fn from_partials(partials: &[(f64, f64)]) -> Self {
        static T: OnceLock<Fft<f64>> = OnceLock::new();
        let fft = T.get_or_init(|| Fft::new(FINE, |x| x));
        let place = |k: usize| k.reverse_bits() >> (usize::BITS - FINE.ilog2());
        let mut levels = vec![Vec::new()];
        for l in (1..LEVELS).step_by(2) {
            // Two tables at once, one in each part of a complex signal.
            let (mut re, mut im) = (vec![0.0; FINE], vec![0.0; FINE]);
            for (k, (s, c)) in (1..=Wave::top(l)).zip(partials) {
                let (s, c) = (0.5 * s, 0.5 * c);
                let (a, b) = (place(k), place(FINE - k));
                (re[a], im[a], re[b], im[b]) = (c, -s, c, s);
                if k <= Wave::top(l + 1) {
                    (re[a], im[a]) = (c + s, c - s);
                    (re[b], im[b]) = (c - s, c + s);
                }
            }
            fft.inverse(&mut re, &mut im);
            for x in [re, im] {
                let round = [x[FINE - 1], x[0], x[1]];
                let all = round[..1].iter().chain(&x).chain(&round[1..]);
                levels.push(all.map(|x| *x as f32).collect());
            }
        }
        Wave { levels }
    }
}

impl<const N: usize> Wave<N> {
    /// The four points round `phase` in `[0, 1)`, blended between the two
    /// tables of `level`, and how far past the second the phase lies. Both
    /// tables hold no harmonic above half the rate; the blend keeps a sweep
    /// from stepping. Blending the points before the curve is drawn is the
    /// same sum for a fraction of the work.
    #[inline]
    pub fn around(&self, phase: f64, level: f64) -> ([f64; 4], f64) {
        let l = level as usize;
        let f = level - l as f64;
        let x = phase * N as f64;
        let i = (x as usize).min(N - 1);
        let a = &self.levels[(l + 1).min(LEVELS - 1)][i..i + 4];
        let b = &self.levels[(l + 2).min(LEVELS - 1)][i..i + 4];
        let mix = |k: usize| f64::from(a[k]) + (f64::from(b[k]) - f64::from(a[k])) * f;
        ([mix(0), mix(1), mix(2), mix(3)], x - i as f64)
    }

    /// Like [`Wave::around`] for a phase that is bent, at an [`octave`].
    #[inline]
    pub(crate) fn bent(&self, phase: f64, (k, f): (usize, f64)) -> ([f64; 4], f64) {
        let table = |k: usize| &self.levels[(2 * k + 1).min(LEVELS - 1)];
        let x = phase * N as f64;
        let i = (x as usize).min(N - 1);
        let (a, b) = (&table(k)[i..i + 4], &table(k + 1)[i..i + 4]);
        let mix = |k: usize| f64::from(a[k]) + (f64::from(b[k]) - f64::from(a[k])) * f;
        ([mix(0), mix(1), mix(2), mix(3)], x - i as f64)
    }

    /// Adds `gain` times the cycle of a `level` to `out`, with the sample
    /// before it and the two after it.
    pub(crate) fn cycle(&self, level: f64, gain: f64, out: &mut Vec<f32>) {
        out.resize(N + 3, 0.0);
        let l = level as usize;
        let f = level - l as f64;
        let a = &self.levels[(l + 1).min(LEVELS - 1)];
        let b = &self.levels[(l + 2).min(LEVELS - 1)];
        let (ga, gb) = ((gain * (1.0 - f)) as f32, (gain * f) as f32);
        for ((y, a), b) in out.iter_mut().zip(a).zip(b) {
            *y += ga * a + gb * b;
        }
    }

    /// The wave at `phase` in `[0, 1)`; `level` from [`Wave::level`].
    #[inline]
    pub fn read(&self, phase: f64, level: f64) -> f64 {
        let ([a, b, c, d], t) = self.around(phase, level);
        hermite(t, a, b, c, d)
    }
}

/// The classic waves.
pub struct Classic {
    /// Rising saw.
    pub saw: Wave,
    /// Triangle.
    pub triangle: Wave,
}

/// The saw and the triangle, computed once.
pub fn classic() -> &'static Classic {
    static W: OnceLock<Classic> = OnceLock::new();
    W.get_or_init(|| Classic {
        saw: Wave::from_harmonics(|n| (-1.0 / n as f64, 0.0)),
        triangle: Wave::from_harmonics(|n| {
            let odd = n % 2 == 1;
            let s = if n % 4 == 1 { 1.0 } else { -1.0 };
            (if odd { s / (n * n) as f64 } else { 0.0 }, 0.0)
        }),
    })
}

/// The names of the wavetable banks, in the order of [`bank`].
pub const BANKS: &[&str] = &["classic", "vowel", "glass", "digital"];

/// The power of partial `n` of A3 with the lift of the ear's curve.
fn heard(n: usize, power: f64) -> f64 {
    let x = (n as f64 * 220.0 / 1500.0).powi(2);
    power * (1.0 + 2.5 * x) / (1.0 + x)
}

/// Scales the frames of a bank to one loudness, that of a sine at -6 dB, so
/// that a move through it changes the colour and not the level. It is
/// reckoned for A3, with the lift of the ear's curve above 1.5 kHz.
fn even(mut frames: Vec<Wave>) -> Vec<Wave> {
    for w in &mut frames {
        let mut re: Vec<f64> = (0..TABLE).map(|i| f64::from(w.levels[0][i + 1])).collect();
        let mut im = vec![0.0; TABLE];
        fft(&mut re, &mut im, false);
        let power: f64 = (1..TABLE / 2)
            .map(|n| heard(n, re[n].powi(2) + im[n].powi(2)))
            .sum::<f64>()
            * 2.0
            / (TABLE * TABLE) as f64;
        let scale = (0.25 / power).sqrt() as f32;
        for x in w.levels.iter_mut().flatten() {
            *x *= scale;
        }
    }
    frames
}

/// A bank of single-cycle frames to morph through, computed from formulas
/// (no recorded or third-party table) and as loud as each other.
pub fn bank(index: usize) -> &'static [Wave] {
    static B: [OnceLock<Vec<Wave>>; 4] = [const { OnceLock::new() }; 4];
    let index = index.min(3);
    B[index].get_or_init(|| even(frames(index)))
}

/// A bank whose partials all start in one phase, so that a mix of two frames
/// cancels none, and the size of every partial of each frame.
pub(crate) struct Aligned<const N: usize = TABLE> {
    pub(crate) frames: Vec<Wave<N>>,
    pub(crate) partials: Vec<Vec<f64>>,
    /// Where the frames lie; none for equally far apart.
    pub(crate) places: Vec<f64>,
}

/// The [`Aligned`] form of a [`bank`].
pub(crate) fn aligned(index: usize) -> &'static Aligned {
    static A: [OnceLock<Aligned>; 4] = [const { OnceLock::new() }; 4];
    let index = index.min(3);
    A[index].get_or_init(|| {
        let sizes = |w: &Wave| -> Vec<f64> {
            let mut re: Vec<f64> = w.levels[0][1..=TABLE]
                .iter()
                .map(|x| f64::from(*x))
                .collect();
            let mut im = vec![0.0; TABLE];
            fft(&mut re, &mut im, false);
            let size = |n: usize| re[n].hypot(im[n]) * 2.0 / TABLE as f64;
            (1..=TOP_HARMONIC).map(size).collect()
        };
        let in_phase = |w: &Wave| {
            let sizes = sizes(w);
            Wave::from_harmonics(|n| (sizes[n - 1], 0.0))
        };
        let frames = even(bank(index).iter().map(in_phase).collect());
        let partials = frames.iter().map(sizes).collect();
        Aligned {
            frames,
            partials,
            places: Vec::new(),
        }
    })
}

/// The frames of a bank. Their partials keep one phase from frame to frame,
/// or they would cancel halfway between two.
fn frames(index: usize) -> Vec<Wave> {
    let formant = |n: usize, peaks: [(f64, f64); 3]| -> (f64, f64) {
        let f = n as f64;
        let tilt = 0.15 / f;
        let a: f64 = peaks
            .iter()
            .map(|&(c, g)| g * (-((f - c) / (0.12 * c + 0.8)).powi(2)).exp())
            .sum();
        (tilt + a, 0.0)
    };
    match index {
        0 => vec![
            Wave::from_harmonics(|n| (if n == 1 { 1.0 } else { 0.0 }, 0.0)),
            Wave::from_harmonics(|n| {
                let s = if n % 4 == 1 { 1.0 } else { -1.0 };
                (if n % 2 == 1 { s / (n * n) as f64 } else { 0.0 }, 0.0)
            }),
            Wave::from_harmonics(|n| (1.0 / n as f64, 0.0)),
            Wave::from_harmonics(|n| (if n % 2 == 1 { 1.0 / n as f64 } else { 0.0 }, 0.0)),
            Wave::from_harmonics(|n| ((PI * n as f64 * 0.1).sin() / n as f64, 0.0)),
        ],
        1 => [
            [(5.0, 1.0), (9.0, 0.6), (20.0, 0.25)],
            [(3.5, 1.0), (15.0, 0.6), (21.0, 0.3)],
            [(2.0, 1.0), (19.0, 0.5), (25.0, 0.35)],
            [(3.5, 1.0), (6.5, 0.7), (21.0, 0.15)],
            [(2.2, 1.0), (5.0, 0.5), (19.0, 0.1)],
        ]
        .into_iter()
        .map(|p| Wave::from_harmonics(|n| formant(n, p)))
        .collect(),
        2 => [
            &[(1, 1.0)][..],
            &[(1, 1.0), (4, 0.35), (9, 0.12)],
            &[(1, 0.8), (3, 0.3), (8, 0.35), (13, 0.2)],
            &[(1, 0.6), (5, 0.4), (11, 0.35), (18, 0.25), (27, 0.12)],
            &[
                (1, 0.45),
                (7, 0.4),
                (16, 0.35),
                (25, 0.3),
                (39, 0.2),
                (56, 0.1),
            ],
        ]
        .into_iter()
        .map(|p| Wave::from_harmonics(|n| (p.iter().find(|x| x.0 == n).map_or(0.0, |x| x.1), 0.0)))
        .collect(),
        _ => (0..5u64)
            .map(|k| {
                Wave::from_harmonics(move |n| {
                    let r = random_at(0x5EED + k, n as i64);
                    let s = random_at(0xFACE, n as i64).signum();
                    let keep = n == 1 || r > 0.2 - 0.25 * k as f64;
                    let tilt = (n as f64).powf(-1.6 + 0.2 * k as f64);
                    (if keep && n < 200 { s * tilt } else { 0.0 }, 0.0)
                })
            })
            .collect(),
    }
}

/// The linear-phase low-pass that brings the engine rate down by `factor`:
/// flat to 0.45 of the output rate, more than 90 dB down from 0.55. Odd
/// length, its centre at `taps.len() / 2`, sum 1.
pub fn decimator(factor: usize) -> Vec<f64> {
    if factor <= 1 {
        return vec![1.0];
    }
    let half = 32 * factor;
    let beta = 9.0;
    let i0 = |x: f64| {
        let (mut s, mut t, mut k) = (1.0, 1.0, 1.0);
        while t > 1e-14 * s {
            t *= (x / (2.0 * k)).powi(2);
            s += t;
            k += 1.0;
        }
        s
    };
    let fc = 0.5 / factor as f64;
    let mut h: Vec<f64> = (0..=2 * half)
        .map(|i| {
            let x = i as f64 - half as f64;
            let sinc = if x == 0.0 {
                2.0 * fc
            } else {
                (2.0 * PI * fc * x).sin() / (PI * x)
            };
            let r = x / half as f64;
            sinc * i0(beta * (1.0 - r * r).max(0.0).sqrt()) / i0(beta)
        })
        .collect();
    let sum: f64 = h.iter().sum();
    h.iter_mut().for_each(|x| *x /= sum);
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_come_to_rest() {
        let (mut one, mut svf) = (OnePole::default(), Svf::default());
        for i in 0..96_000 {
            let x = if i == 0 { 1.0 } else { 0.0 };
            one.lp(x, 0.01);
            svf.tick(x, 0.01, 1.0);
        }

        assert_eq!((one.s, svf.s1, svf.s2), (0.0, 0.0, 0.0));
    }

    #[test]
    fn an_oversampler_comes_to_rest() {
        let mut o = Oversampler::new(48_000.0);
        o.run(1.0, |v| v);
        for _ in 0..48_000 {
            o.run(0.0, |v| v);
        }

        assert!(o.up.iter().chain(&o.down).all(|s| s.y == [0.0; HALF]));
    }

    #[test]
    fn an_oversampler_is_flat_and_clean() {
        for rate in [44_100.0, 48_000.0, 96_000.0, 192_000.0] {
            let gain = |hz: f64, f: &dyn Fn(f64, usize) -> f64, read: f64| {
                let mut o = Oversampler::new(rate);
                let (mut re, mut im, mut n) = (0.0, 0.0, 0);
                let len = (rate / 5.0) as usize;
                for i in 0..2 * len {
                    let x = (2.0 * PI * hz * i as f64 / rate).sin();
                    let y = o.run(x, |v| {
                        n += 1;
                        f(v, n)
                    });
                    if i >= len {
                        let (s, c) = (2.0 * PI * read * i as f64 / rate).sin_cos();
                        re += y * s;
                        im += y * c;
                    }
                }
                20.0 * (2.0 * re.hypot(im) / len as f64).max(1e-12).log10()
            };
            for hz in [50.0, 1000.0, 10_000.0, 20_000.0] {
                let g = gain(hz, &|x, _| x, hz);
                assert!(g.abs() < 0.01, "{rate}: {hz} Hz at {g:.3} dB");
            }
            // What is made over the engine's rate must not come back.
            let f = Oversampler::factor(rate);
            for hz in [500.0, 5000.0, 19_000.0] {
                let w = 2.0 * PI * (rate - hz) / (rate * f as f64);
                let g = gain(hz, &|_, n| (w * n as f64).sin(), hz);
                assert!(
                    f == 1 || g < -95.0,
                    "{rate}: {hz} Hz comes back at {g:.1} dB"
                );
            }
        }
    }
}
