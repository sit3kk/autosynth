//! Figures of a finished sound, alone and against other music. They are
//! measurements, not a verdict: louder or brighter is not better.
//!
//! What cannot be measured (the loudness of silence, the correlation of a
//! silent side) is `None`, never a made-up number.

use crate::dsp::fft;
use serde::Serialize;
use std::f64::consts::TAU;

/// A stereo sound in memory.
#[derive(Debug, Clone, Copy)]
pub struct Sound<'a> {
    /// Frames a second.
    pub rate: u32,
    /// The left side.
    pub left: &'a [f32],
    /// The right side.
    pub right: &'a [f32],
}

/// The bands every figure "by band" uses: name, from, to (Hz).
pub const BANDS: [(&str, f64, f64); 6] = [
    ("sub", 20.0, 60.0),
    ("low", 60.0, 200.0),
    ("low_mid", 200.0, 800.0),
    ("mid", 800.0, 2500.0),
    ("high", 2500.0, 8000.0),
    ("air", 8000.0, 20000.0),
];

/// Under this a sound counts as silent.
const SILENT_DB: f64 = -90.0;

/// One figure for each band.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Bands<T> {
    /// 20 to 60 Hz.
    pub sub: T,
    /// 60 to 200 Hz.
    pub low: T,
    /// 200 to 800 Hz.
    pub low_mid: T,
    /// 800 Hz to 2.5 kHz.
    pub mid: T,
    /// 2.5 to 8 kHz.
    pub high: T,
    /// 8 to 20 kHz.
    pub air: T,
}

impl<T: Copy> Bands<T> {
    fn from(a: [T; 6]) -> Self {
        Bands {
            sub: a[0],
            low: a[1],
            low_mid: a[2],
            mid: a[3],
            high: a[4],
            air: a[5],
        }
    }

    /// The six figures in the order of [`BANDS`].
    pub fn list(&self) -> [T; 6] {
        [
            self.sub,
            self.low,
            self.low_mid,
            self.mid,
            self.high,
            self.air,
        ]
    }
}

/// How the two sides stand to each other.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Stereo {
    /// 1 the same on both sides, 0 unrelated, -1 opposite.
    pub correlation: Option<f64>,
    /// The sides against the middle, dB; none on a mono sound.
    pub side_db: Option<f64>,
    /// What the level loses when the sides are summed to mono, dB.
    pub mono_loss_db: Option<f64>,
}

/// The figures of one sound.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Measures {
    /// Its length.
    pub seconds: f64,
    /// The highest sample.
    pub peak_dbfs: Option<f64>,
    /// Loudness by ITU-R BS.1770-4, gated; none under 0.4 s or in silence.
    pub loudness_lufs: Option<f64>,
    /// The peak against the mean level.
    pub crest_db: Option<f64>,
    /// The level in each band, dBFS.
    pub bands_db: Bands<Option<f64>>,
    /// The middle of its spectrum.
    pub brightness_hz: Option<f64>,
    /// Attacks a second.
    pub attacks_per_second: f64,
    /// Left against right.
    pub stereo: Stereo,
    /// The constant part of the signal, dBFS; none under -90.
    pub dc_dbfs: Option<f64>,
    /// The mean level in each of up to 16 equal parts of the time, dBFS.
    pub level_over_time_db: Vec<Option<f64>>,
    /// The spectrum's middle over the same parts, Hz.
    pub brightness_over_time_hz: Vec<Option<f64>>,
}

fn round(x: f64, places: i32) -> f64 {
    let k = 10f64.powi(places);
    (x * k).round() / k
}

/// A power in dB, or nothing when it is silent.
fn power_db(p: f64) -> Option<f64> {
    let d = 10.0 * p.max(1e-30).log10();
    (d > SILENT_DB).then(|| round(d, 1))
}

struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
    z: [f64; 2],
}

impl Biquad {
    fn run(&mut self, x: f64) -> f64 {
        let y = self.b[0] * x + self.z[0];
        self.z[0] = self.b[1] * x - self.a[0] * y + self.z[1];
        self.z[1] = self.b[2] * x - self.a[1] * y;
        y
    }
}

/// The two filters of BS.1770 for any rate.
fn k_weighting(rate: f64) -> [Biquad; 2] {
    let shelf = {
        let (f, g, q) = (1681.974450955533, 3.999843853973347, 0.7071752369554196);
        let k = (TAU / 2.0 * f / rate).tan();
        let vh = 10f64.powf(g / 20.0);
        let vb = vh.powf(0.4996667741545416);
        let a0 = 1.0 + k / q + k * k;
        Biquad {
            b: [
                (vh + vb * k / q + k * k) / a0,
                2.0 * (k * k - vh) / a0,
                (vh - vb * k / q + k * k) / a0,
            ],
            a: [2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0],
            z: [0.0; 2],
        }
    };
    let cut = {
        let (f, q) = (38.13547087602444, 0.5003270373238773);
        let k = (TAU / 2.0 * f / rate).tan();
        let a0 = 1.0 + k / q + k * k;
        Biquad {
            b: [1.0, -2.0, 1.0],
            a: [2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0],
            z: [0.0; 2],
        }
    };
    [shelf, cut]
}

/// Loudness by ITU-R BS.1770-4 with both gates, or nothing when the sound is
/// under 0.4 s or silent.
pub fn loudness(s: &Sound) -> Option<f64> {
    let rate = f64::from(s.rate);
    let step = (rate * 0.1).round() as usize;
    let n = s.left.len().min(s.right.len());
    let steps = n / step;
    if steps < 4 {
        return None;
    }
    let mut energy = vec![0.0; steps];
    for side in [s.left, s.right] {
        let [mut a, mut b] = k_weighting(rate);
        for (e, part) in energy.iter_mut().zip(side.chunks_exact(step)) {
            *e += part
                .iter()
                .map(|x| b.run(a.run(f64::from(*x))).powi(2))
                .sum::<f64>()
                / step as f64;
        }
    }
    let blocks: Vec<f64> = energy
        .windows(4)
        .map(|w| w.iter().sum::<f64>() / 4.0)
        .collect();
    let lufs = |p: f64| -0.691 + 10.0 * p.max(1e-30).log10();
    let mean = |over: f64| {
        let k: Vec<f64> = blocks.iter().copied().filter(|p| lufs(*p) > over).collect();
        (!k.is_empty()).then(|| k.iter().sum::<f64>() / k.len() as f64)
    };
    let first = mean(-70.0)?;
    mean(lufs(first) - 10.0).map(|p| round(lufs(p), 1))
}

/// Frames in a spectrum and between two of them.
const FRAME: usize = 4096;
const HOP: usize = 2048;

/// Power by band and the spectrum's middle, for every hop.
struct Spectra {
    rate: f64,
    bands: Vec<[f64; 6]>,
    centre: Vec<(f64, f64)>,
}

fn spectra(s: &Sound) -> Spectra {
    let n = s.left.len().min(s.right.len());
    let rate = f64::from(s.rate);
    let window: Vec<f64> = (0..FRAME)
        .map(|i| 0.5 - 0.5 * (TAU * i as f64 / FRAME as f64).cos())
        .collect();
    let scale = 1.0 / (window.iter().map(|w| w * w).sum::<f64>() * FRAME as f64);
    let mut out = Spectra {
        rate,
        bands: Vec::new(),
        centre: Vec::new(),
    };
    let (mut re, mut im) = (vec![0.0; FRAME], vec![0.0; FRAME]);
    let mut at = 0;
    while at < n {
        // The two sides are one complex signal; its power is their sum.
        for i in 0..FRAME {
            let (l, r) = if at + i < n {
                (f64::from(s.left[at + i]), f64::from(s.right[at + i]))
            } else {
                (0.0, 0.0)
            };
            re[i] = l * window[i];
            im[i] = r * window[i];
        }
        fft(&mut re, &mut im, false);
        let mut b = [0.0; 6];
        let mut c = (0.0, 0.0);
        for k in 1..FRAME / 2 {
            let hz = k as f64 * rate / FRAME as f64;
            let j = FRAME - k;
            let p = (re[k] * re[k] + im[k] * im[k] + re[j] * re[j] + im[j] * im[j]) * 0.5 * scale;
            if let Some(i) = BANDS.iter().position(|(_, lo, hi)| hz >= *lo && hz < *hi) {
                b[i] += p;
            }
            c.0 += p * hz;
            c.1 += p;
        }
        out.bands.push(b);
        out.centre.push(c);
        at += HOP;
    }
    out
}

impl Spectra {
    fn mean(&self, from: usize, to: usize) -> [f64; 6] {
        let mut m = [0.0; 6];
        for b in &self.bands[from..to] {
            for (m, b) in m.iter_mut().zip(b) {
                *m += b / (to - from) as f64;
            }
        }
        m
    }

    fn middle(&self, from: usize, to: usize) -> Option<f64> {
        let (a, b) = self.centre[from..to]
            .iter()
            .fold((0.0, 0.0), |s, c| (s.0 + c.0, s.1 + c.1));
        (b / (to - from).max(1) as f64 > 1e-9).then(|| (a / b).round())
    }

    /// Hops at which the power over a set of bands jumps.
    fn attacks(&self, bands: &[usize]) -> Vec<usize> {
        let p: Vec<f64> = self
            .bands
            .iter()
            .map(|b| bands.iter().map(|i| b[*i]).sum::<f64>())
            .collect();
        let top = p.iter().copied().fold(0.0, f64::max);
        if top < 1e-9 {
            return Vec::new();
        }
        let mut out: Vec<usize> = Vec::new();
        for i in 0..p.len() {
            let before = if i == 0 { 0.0 } else { p[i - 1] };
            let rise = p[i] > before * 2.0 && p[i] > top * 0.03;
            if rise && out.last().is_none_or(|l| i - l > 2) {
                out.push(i);
            }
        }
        out
    }
}

/// Measures a sound.
pub fn measure(s: &Sound) -> Measures {
    let n = s.left.len().min(s.right.len());
    let (l, r) = (&s.left[..n], &s.right[..n]);
    let count = n.max(1) as f64;
    let (mut ll, mut rr, mut lr, mut peak, mut dc) = (0.0, 0.0, 0.0, 0.0f64, 0.0);
    for (l, r) in l.iter().zip(r) {
        let (l, r) = (f64::from(*l), f64::from(*r));
        ll += l * l;
        rr += r * r;
        lr += l * r;
        dc += 0.5 * (l + r);
        peak = peak.max(l.abs()).max(r.abs());
    }
    let mean = 0.5 * (ll + rr) / count;
    let sound = power_db(mean).is_some();
    let (mid, side) = (0.25 * (ll + rr + 2.0 * lr), 0.25 * (ll + rr - 2.0 * lr));
    let sp = spectra(s);
    let hops = sp.bands.len();
    let parts = hops.min(16);
    let span = |k: usize| {
        (
            k * hops / parts,
            ((k + 1) * hops / parts).max(k * hops / parts + 1),
        )
    };
    Measures {
        seconds: round(count / f64::from(s.rate), 3),
        peak_dbfs: power_db(peak * peak),
        loudness_lufs: loudness(s),
        crest_db: sound.then(|| round(10.0 * (peak * peak / mean).log10(), 1)),
        bands_db: Bands::from(if hops > 0 {
            sp.mean(0, hops).map(power_db)
        } else {
            [None; 6]
        }),
        brightness_hz: sp.middle(0, hops),
        attacks_per_second: round(
            sp.attacks(&[0, 1, 2, 3, 4, 5]).len() as f64 * f64::from(s.rate) / count,
            2,
        ),
        stereo: Stereo {
            correlation: (ll > 1e-9 * count && rr > 1e-9 * count)
                .then(|| round(lr / (ll * rr).sqrt(), 2)),
            side_db: (sound && side > 1e-9 * mid)
                .then(|| round(10.0 * (side / mid.max(1e-30)).log10(), 1)),
            mono_loss_db: sound
                .then(|| round((-10.0 * (mid / count / mean).max(1e-9).log10()).max(0.0), 1)),
        },
        dc_dbfs: power_db((dc / count).powi(2)),
        level_over_time_db: (0..parts)
            .map(|k| {
                let (a, b) = span(k);
                power_db(sp.mean(a, b).iter().sum())
            })
            .collect(),
        brightness_over_time_hz: (0..parts)
            .map(|k| {
                let (a, b) = span(k);
                sp.middle(a, b)
            })
            .collect(),
    }
}

/// How a new sound (the guest) stands in the music around it (the host).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct InContext {
    /// Loudness of the guest against the host, LU.
    pub guest_against_host_lu: Option<f64>,
    /// The guest against the host in each band, dB; none where either is
    /// silent.
    pub guest_against_host_db: Bands<Option<f64>>,
    /// The share of the time in which guest and host are both strong in the
    /// lows (20 to 200 Hz) and within 9 dB of each other, 0 to 1.
    pub low_clash: f64,
    /// The same for each band.
    pub clash: Bands<f64>,
    /// The guest's lows on the host's low attacks (its kicks) against its
    /// lows between them, dB: below 0 it makes room for the kick. None
    /// without low attacks or lows of the guest.
    pub on_the_kick_db: Option<f64>,
    /// How many low attacks of the host that rests on.
    pub kicks: usize,
    /// How much of the guest stands clear of the host: the share of its
    /// energy that lies where it is louder than the host less 6 dB.
    pub heard: Option<f64>,
    /// The sum of both.
    pub mix: MixFigures,
}

/// Figures of guest and host together.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct MixFigures {
    /// Its highest sample, dBFS; above 0 it would clip.
    pub peak_dbfs: Option<f64>,
    /// How far the guest raises the peak of the host, dB.
    pub peak_rise_db: Option<f64>,
    /// Its loudness.
    pub loudness_lufs: Option<f64>,
    /// How far the guest raises the loudness of the host, LU.
    pub loudness_rise_lu: Option<f64>,
    /// How much its level loses in mono, dB.
    pub mono_loss_db: Option<f64>,
}

/// Measures a guest against a host of the same rate; the shorter length
/// counts.
pub fn in_context(guest: &Sound, host: &Sound) -> InContext {
    let n = guest
        .left
        .len()
        .min(guest.right.len())
        .min(host.left.len())
        .min(host.right.len());
    let cut = |s: &Sound<'_>| (s.left[..n].to_vec(), s.right[..n].to_vec());
    let (gl, gr) = cut(guest);
    let (hl, hr) = cut(host);
    let sum = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(a, b)| a + b).collect::<Vec<f32>>();
    let (ml, mr) = (sum(&gl, &hl), sum(&gr, &hr));
    let rate = guest.rate;
    let of = |l, r| Sound {
        rate,
        left: l,
        right: r,
    };
    let (g, h, m) = (of(&gl, &gr), of(&hl, &hr), of(&ml, &mr));
    let (gs, hs) = (spectra(&g), spectra(&h));
    let hops = gs.bands.len();
    let less = |a: Option<f64>, b: Option<f64>| Some(round(a? - b?, 1));

    let near = |a: f64, b: f64| a > 0.0 && b > 0.0 && (10.0 * (a / b).log10()).abs() < 9.0;
    // Strong: within 20 dB of the loudest band of either at any time.
    let top = |s: &Spectra| s.bands.iter().flatten().copied().fold(0.0, f64::max) * 0.01;
    let (gt, ht) = (top(&gs).max(1e-9), top(&hs).max(1e-9));
    let share = |pick: &dyn Fn(&[f64; 6]) -> f64| {
        let k = gs
            .bands
            .iter()
            .zip(&hs.bands)
            .filter(|(a, b)| {
                let (a, b) = (pick(a), pick(b));
                a > gt && b > ht && near(a, b)
            })
            .count();
        round(k as f64 / hops.max(1) as f64, 2)
    };
    let mut clash = [0.0; 6];
    for (i, c) in clash.iter_mut().enumerate() {
        *c = share(&|b| b[i]);
    }

    let kicks = hs.attacks(&[0, 1]);
    // An attack lasts about 90 ms.
    let long = ((0.09 * gs.rate / HOP as f64).round() as usize).max(1);
    let (mut on, mut off) = ((0.0, 0), (0.0, 0));
    for (i, b) in gs.bands.iter().enumerate() {
        let k = kicks.iter().any(|k| i >= *k && i < k + long);
        let t = if k { &mut on } else { &mut off };
        t.0 += b[0] + b[1];
        t.1 += 1;
    }
    let on_the_kick_db = (!kicks.is_empty() && on.1 > 0 && off.1 > 0).then(|| {
        let (a, b) = (on.0 / f64::from(on.1), off.0 / f64::from(off.1));
        (a.max(b) > 1e-7).then(|| {
            round(
                (10.0 * (a.max(1e-12) / b.max(1e-12)).log10()).clamp(-60.0, 60.0),
                1,
            )
        })
    });

    let (mut clear, mut all) = (0.0, 0.0);
    for (a, b) in gs.bands.iter().flatten().zip(hs.bands.iter().flatten()) {
        all += a;
        if *a > b * 0.25 {
            clear += a;
        }
    }
    let (gm, hm, mm) = (measure(&g), measure(&h), measure(&m));
    let mut by = [None; 6];
    for (b, (g, h)) in by
        .iter_mut()
        .zip(gm.bands_db.list().iter().zip(hm.bands_db.list()))
    {
        *b = less(*g, h);
    }
    InContext {
        guest_against_host_lu: less(gm.loudness_lufs, hm.loudness_lufs),
        guest_against_host_db: Bands::from(by),
        low_clash: share(&|b| b[0] + b[1]),
        clash: Bands::from(clash),
        on_the_kick_db: on_the_kick_db.flatten(),
        kicks: kicks.len(),
        heard: (all > 1e-9).then(|| round(clear / all, 2)),
        mix: MixFigures {
            peak_dbfs: mm.peak_dbfs,
            peak_rise_db: less(mm.peak_dbfs, hm.peak_dbfs),
            loudness_lufs: mm.loudness_lufs,
            loudness_rise_lu: less(mm.loudness_lufs, hm.loudness_lufs),
            mono_loss_db: mm.stereo.mono_loss_db,
        },
    }
}

/// How different two sounds are to a rough ear, their loudness set aside: the
/// mean difference in dB of six bands over sixteen parts of the time. Under
/// about 2 they are near copies.
pub fn difference(a: &Sound, b: &Sound) -> Option<f64> {
    let grid = |s: &Sound| {
        let sp = spectra(s);
        let hops = sp.bands.len();
        if hops == 0 {
            return None;
        }
        let parts = 16.min(hops);
        let all: f64 = sp.mean(0, hops).iter().sum();
        // 50 dB under the mean is out of hearing here.
        (all > 1e-9).then(|| {
            (0..16)
                .flat_map(|k| {
                    let k = k * parts / 16;
                    let from = k * hops / parts;
                    sp.mean(from, ((k + 1) * hops / parts).max(from + 1))
                        .map(|p| 10.0 * (p / all + 1e-5).log10())
                })
                .collect::<Vec<f64>>()
        })
    };
    let (a, b) = (grid(a)?, grid(b)?);
    let sum: f64 = a.iter().zip(&b).map(|(a, b)| (a - b).abs()).sum();
    Some(round(sum / a.len() as f64, 1))
}

/// Judges a finished sound from outside this crate: a taste model, a rule of
/// a style. Nothing here calls one; a program that has one ranks its own
/// variants with it.
pub trait Scorer {
    /// A score, higher is better, or nothing when it cannot tell.
    fn score(&self, guest: &Sound, host: Option<&Sound>) -> Option<f64>;
}
