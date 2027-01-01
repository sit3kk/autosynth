//! The waves of a `wavetable` or `grains`: a computed bank, or the frames of a
//! patch, drawn once for all that play them.

use crate::dsp::{aligned, bank, db, Aligned, Wave, FINE, TABLE, TOP_HARMONIC};
use crate::patch::Frame;
use crate::registry::{Setting, Setup};
use std::collections::BTreeMap;
use std::f64::consts::TAU;
use std::sync::{Arc, OnceLock};

/// The frames of a patch, and the waves drawn from them when a module first
/// asks for them.
pub struct Bank {
    frames: Vec<Frame>,
    /// As they are, and with all partials in one phase.
    drawn: [OnceLock<Arc<Aligned<FINE>>>; 2],
}

impl Bank {
    /// Nanoseconds to draw a frame, and those that each of its `points` adds.
    const DRAW_NS: (f64, f64) = (2_300_000.0, 5_000.0);

    pub(crate) fn new(frames: Vec<Frame>) -> Self {
        Bank {
            frames,
            drawn: [const { OnceLock::new() }; 2],
        }
    }

    /// The frames as they were given; none leaves the module its computed
    /// waves.
    pub fn frames(&self) -> &[Frame] {
        &self.frames
    }

    /// Nanoseconds to draw the frames, and the bytes they hold.
    pub(crate) fn weight(&self) -> [f64; 2] {
        let points: usize = self.frames.iter().map(|f| f.points.len()).sum();
        let count = match self.frames.len() {
            1 => 2,
            n => n,
        };
        let (each, more) = Self::DRAW_NS;
        [
            each * self.frames.len() as f64 + more * points as f64,
            (count * (Wave::<FINE>::BYTES + 8 * TOP_HARMONIC)) as f64,
        ]
    }

    fn drawn(&self, even: bool) -> Arc<Aligned<FINE>> {
        let drawn = self.drawn[usize::from(even)].get_or_init(|| {
            let one = |f: &Frame| {
                let mut all = partials(f);
                if even {
                    all.iter_mut().for_each(|p| *p = (p.0.hypot(p.1), 0.0));
                }
                Wave::even(&mut all);
                let sizes = all.iter().map(|p| p.0.hypot(p.1)).collect();
                (Wave::from_partials(&all), sizes)
            };
            let (mut frames, mut partials): (Vec<_>, Vec<Vec<f64>>) =
                self.frames.iter().map(one).unzip();
            // A morph takes two.
            if let ([wave], [sizes]) = (&frames[..], &partials[..]) {
                let (wave, sizes) = (wave.clone(), sizes.clone());
                frames.push(wave);
                partials.push(sizes);
            }
            let places = self.frames.iter().filter_map(|f| f.position).collect();
            Arc::new(Aligned {
                frames,
                partials,
                places,
            })
        });
        drawn.clone()
    }
}

impl PartialEq for Bank {
    fn eq(&self, other: &Self) -> bool {
        self.frames == other.frames
    }
}

impl std::fmt::Debug for Bank {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.debug_tuple("Bank").field(&self.frames).finish()
    }
}

/// Gives nodes with equal frames and the same `morph` one bank, so that it is
/// drawn once. Banks with and without `even` hold waves of their own.
pub(crate) fn share<'a>(nodes: impl Iterator<Item = (&'a mut Vec<Setting>, bool)>) {
    let mut banks: Vec<(Arc<Bank>, bool)> = Vec::new();
    for (settings, even) in nodes {
        for s in settings {
            let Setting::Frames(b) = s else { continue };
            match banks.iter().find(|(x, e)| *e == even && x == b) {
                Some((x, _)) => *b = x.clone(),
                None => banks.push((b.clone(), even)),
            }
        }
    }
}

/// What the frames among some settings take: nanoseconds, bytes. A bank that
/// several read counts once.
pub(crate) fn weight<'a>(settings: impl Iterator<Item = &'a Setting>) -> [f64; 2] {
    let mut seen = BTreeMap::new();
    for s in settings {
        if let Setting::Frames(b) = s {
            seen.insert(Arc::as_ptr(b), b.weight());
        }
    }
    seen.values()
        .fold([0.0; 2], |[ns, bytes], [a, b]| [ns + a, bytes + b])
}

/// The partials of a frame as sine and cosine, partial 1 first, at any level.
fn partials(f: &Frame) -> Vec<(f64, f64)> {
    let whole = f.tilt_db.is_some() || !f.points.is_empty();
    let mut all = match (whole, &f.points[..]) {
        (false, _) => vec![(0.0, 0.0); TOP_HARMONIC],
        (true, []) => vec![(1.0, 0.0); TOP_HARMONIC],
        (true, points) => of_points(points),
    };
    if let Some(tilt) = f.tilt_db {
        for (n, p) in (1..).zip(&mut all) {
            let g = db(tilt * f64::from(n).log2());
            *p = (p.0 * g, p.1 * g);
        }
    }
    for (k, level) in f.level_db.iter().enumerate() {
        let n = f.partial.get(k).map_or(k + 1, |n| *n as usize);
        let g = if *level > Frame::LEVEL_DB.0 {
            db(*level)
        } else {
            0.0
        };
        let p = &mut all[n - 1];
        *p = if whole { (p.0 * g, p.1 * g) } else { (g, 0.0) };
    }
    all
}

/// Whether a cycle drawn through `points` has next to nothing to hear.
pub(crate) fn flat(points: &[[f64; 2]]) -> bool {
    let all = of_points(points);
    all.iter().all(|(s, c)| s.hypot(*c) < 1e-4)
}

/// The partials of straight lines from point to point, and from the last to
/// the first of the next cycle: exact, as each jump and each corner adds a
/// known part to every partial.
fn of_points(points: &[[f64; 2]]) -> Vec<(f64, f64)> {
    /// Under this a line stands upright.
    const UPRIGHT: f64 = 1e-6;
    let mut all = vec![(0.0, 0.0); TOP_HARMONIC];
    let count = points.len();
    let line = |k: usize| {
        let ([a, from], [b, to]) = (points[k], points[(k + 1) % count]);
        let long = if k + 1 == count { b + 1.0 - a } else { b - a };
        (long, to - from)
    };
    let slope = |k: usize| match line(k) {
        (long, _) if long < UPRIGHT => 0.0,
        (long, up) => up / long,
    };
    for (k, [place, _]) in points.iter().enumerate() {
        let (long, up) = line(k);
        let jump = if long < UPRIGHT { up } else { 0.0 };
        let turn = slope(k) - slope((k + count - 1) % count);
        let (s1, c1) = (TAU * place).sin_cos();
        let (mut c, mut s) = (c1, s1);
        for (n, p) in (1..).zip(&mut all) {
            let w = TAU * f64::from(n);
            let (j, t) = (2.0 * jump / w, -2.0 * turn / (w * w));
            p.0 += j * c + t * s;
            p.1 += t * c - j * s;
            (c, s) = (c * c1 - s * s1, s * c1 + c * s1);
        }
    }
    all
}

/// The waves that a module plays.
pub(crate) enum Waves<const N: usize> {
    Mixed(&'static [Wave<N>]),
    Even(&'static Aligned<N>),
    Own(Arc<Aligned<N>>),
}

impl<const N: usize> Waves<N> {
    pub(crate) fn frames(&self) -> &[Wave<N>] {
        match self {
            Waves::Mixed(w) => w,
            Waves::Even(a) => &a.frames,
            Waves::Own(a) => &a.frames,
        }
    }

    /// The size of every partial of each frame; none for a bank as it is.
    pub(crate) fn partials(&self) -> &[Vec<f64>] {
        match self {
            Waves::Mixed(_) => &[],
            Waves::Even(a) => &a.partials,
            Waves::Own(a) => &a.partials,
        }
    }

    /// Where the frames lie, when they do not lie equally far apart.
    pub(crate) fn places(&self) -> &[f64] {
        match self {
            Waves::Own(a) if a.places.len() > 1 => &a.places,
            _ => &[],
        }
    }
}

/// Where a `position` lies when the frames at `places` are taken as equally
/// far apart.
pub(crate) fn place(places: &[f64], position: f64) -> f64 {
    let last = (places.len() - 1) as f64;
    match places.iter().position(|p| *p > position) {
        None => 1.0,
        Some(0) => 0.0,
        Some(k) => {
            let (a, b) = (places[k - 1], places[k]);
            ((k - 1) as f64 + (position - a) / (b - a)) / last
        }
    }
}

/// The waves of `bank`, or of `frames` if there are any.
pub(crate) enum Source {
    Computed(Waves<TABLE>),
    Own(Waves<FINE>),
}

impl Source {
    /// `even` starts all partials in one phase.
    pub(crate) fn new(s: &Setup, even: bool) -> Self {
        let own = s.bank("frames");
        if !own.frames.is_empty() {
            Source::Own(Waves::Own(own.drawn(even)))
        } else if even {
            Source::Computed(Waves::Even(aligned(s.choice("bank"))))
        } else {
            Source::Computed(Waves::Mixed(bank(s.choice("bank"))))
        }
    }
}
