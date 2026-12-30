//! Lists of partials taken at some keys and velocities, and what lies
//! between them.

use crate::patch::{Partial, PartialTable};

/// The lists around a note, each with its part in it; the parts add up to 1.
pub(super) struct Around<'a>([(&'a PartialTable, f64); 4]);

/// The two of `n` places in rising order that lie around `x`, and how far it
/// is from the first to the second. Beyond the ends it is the last one.
fn between(n: usize, at: impl Fn(usize) -> f64, x: f64) -> (usize, usize, f64) {
    let after = (0..n).find(|i| at(*i) >= x).unwrap_or(n - 1);
    let before = (0..n).rfind(|i| at(*i) <= x).unwrap_or(0);
    let (a, b) = (at(before), at(after));
    let far = if b > a { (x - a) / (b - a) } else { 0.0 };
    (before, after, far)
}

/// The lists of one key.
fn of_key(tables: &[PartialTable], key: i32) -> &[PartialTable] {
    let from = tables.partition_point(|t| t.key.0 < key);
    &tables[from..tables.partition_point(|t| t.key.0 <= key)]
}

/// The keys with lists that a note lies between.
pub(super) fn keys(tables: &[PartialTable], key: i32) -> (i32, i32) {
    let at = |i: usize| f64::from(tables[i].key.0);
    let (a, b, _) = between(tables.len(), at, f64::from(key));
    (tables[a].key.0, tables[b].key.0)
}

impl<'a> Around<'a> {
    /// The tables are in the order of their keys, then of their velocities.
    pub fn new(tables: &'a [PartialTable], key: i32, velocity: f64) -> Self {
        let (low, high) = keys(tables, key);
        let far = f64::from(key.clamp(low, high) - low) / f64::from((high - low).max(1));
        let mut out = [(&tables[0], 0.0); 4];
        for (k, (key, part)) in [(low, 1.0 - far), (high, far)].into_iter().enumerate() {
            let one = of_key(tables, key);
            let (a, b, far) = between(one.len(), |i| one[i].velocity, velocity);
            out[2 * k] = (&one[a], part * (1.0 - far));
            out[2 * k + 1] = (&one[b], part * far);
        }
        Around(out)
    }

    /// Partial `k` of the note: levels lie between in dB, attacks in ms,
    /// decays and ratios as their logarithms. In a list that lacks it, it is at the lowest level.
    /// `None` when all lack it.
    pub fn partial(&self, k: usize) -> Option<Partial> {
        let mut have = 0.0;
        let mut level = 0.0;
        // Ratio, attack, decay, slow decay, its level.
        let mut sum = [0.0; 5];
        let mut is = Partial::at(1.0);
        for (t, part) in self.0.iter().filter(|(_, part)| *part > 0.0) {
            let Some(p) = t.partial(k) else {
                level += part * Partial::LEVEL_DB.0;
                continue;
            };
            is = p;
            have += part;
            level += part * p.level_db;
            let log = |x: Option<f64>| x.map_or(0.0, f64::log2);
            let own = [
                p.ratio.log2(),
                p.attack_ms.unwrap_or(0.0),
                log(p.decay_s),
                log(p.slow_s),
                p.slow_db.unwrap_or(0.0),
            ];
            for (s, x) in sum.iter_mut().zip(own) {
                *s += part * x;
            }
        }
        if have <= 0.0 {
            return None;
        }
        let [ratio, attack, decay, slow, under] = sum.map(|s| s / have);
        Some(Partial {
            ratio: ratio.exp2(),
            level_db: level,
            attack_ms: is.attack_ms.map(|_| attack),
            decay_s: is.decay_s.map(|_| decay.exp2()),
            slow_s: is.slow_s.map(|_| slow.exp2()),
            slow_db: is.slow_db.map(|_| under),
        })
    }
}
