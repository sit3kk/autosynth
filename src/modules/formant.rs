//! The resonances of a voice.

use super::filters::{HOLD, SIXTY_DB};
use super::like_input;
use crate::dsp::{db, prewarp, rest};
use crate::registry::*;
use std::f64::consts::PI;

/// Formants of a vowel.
const N: usize = 5;
/// Vowels, from the front of the mouth to the back: neighbours are near.
const VOWELS: usize = 5;
/// The first formant is widened by this many Hz (root of the squares): in a
/// narrow one the level jumps as it passes from partial to partial.
const WIDEN: f64 = 100.0;
/// The saw that keeps its level, in Hz.
const LEVEL_HZ: f64 = 220.0;

/// Centre in Hz, level in dB and width in Hz of each formant.
type Table = [[[f64; N]; 3]; VOWELS];

/// i e a o u, from the formant table of the Csound manual.
const VOICES: [Table; 4] = [
    [
        [
            [250.0, 1750.0, 2600.0, 3050.0, 3340.0],
            [0.0, -30.0, -16.0, -22.0, -28.0],
            [60.0, 90.0, 100.0, 120.0, 120.0],
        ],
        [
            [400.0, 1620.0, 2400.0, 2800.0, 3100.0],
            [0.0, -12.0, -9.0, -12.0, -18.0],
            [40.0, 80.0, 100.0, 120.0, 120.0],
        ],
        [
            [600.0, 1040.0, 2250.0, 2450.0, 2750.0],
            [0.0, -7.0, -9.0, -9.0, -20.0],
            [60.0, 70.0, 110.0, 120.0, 130.0],
        ],
        [
            [400.0, 750.0, 2400.0, 2600.0, 2900.0],
            [0.0, -11.0, -21.0, -20.0, -40.0],
            [40.0, 80.0, 100.0, 120.0, 120.0],
        ],
        [
            [350.0, 600.0, 2400.0, 2675.0, 2950.0],
            [0.0, -20.0, -32.0, -28.0, -36.0],
            [40.0, 80.0, 100.0, 120.0, 120.0],
        ],
    ],
    [
        [
            [290.0, 1870.0, 2800.0, 3250.0, 3540.0],
            [0.0, -15.0, -18.0, -20.0, -30.0],
            [40.0, 90.0, 100.0, 120.0, 120.0],
        ],
        [
            [400.0, 1700.0, 2600.0, 3200.0, 3580.0],
            [0.0, -14.0, -12.0, -14.0, -20.0],
            [70.0, 80.0, 100.0, 120.0, 120.0],
        ],
        [
            [650.0, 1080.0, 2650.0, 2900.0, 3250.0],
            [0.0, -6.0, -7.0, -8.0, -22.0],
            [80.0, 90.0, 120.0, 130.0, 140.0],
        ],
        [
            [400.0, 800.0, 2600.0, 2800.0, 3000.0],
            [0.0, -10.0, -12.0, -12.0, -26.0],
            [70.0, 80.0, 100.0, 130.0, 135.0],
        ],
        [
            [350.0, 600.0, 2700.0, 2900.0, 3300.0],
            [0.0, -20.0, -17.0, -14.0, -26.0],
            [40.0, 60.0, 100.0, 120.0, 120.0],
        ],
    ],
    [
        [
            [350.0, 1700.0, 2700.0, 3700.0, 4950.0],
            [0.0, -20.0, -30.0, -36.0, -60.0],
            [50.0, 100.0, 120.0, 150.0, 200.0],
        ],
        [
            [400.0, 1600.0, 2700.0, 3300.0, 4950.0],
            [0.0, -24.0, -30.0, -35.0, -60.0],
            [60.0, 80.0, 120.0, 150.0, 200.0],
        ],
        [
            [800.0, 1150.0, 2800.0, 3500.0, 4950.0],
            [0.0, -4.0, -20.0, -36.0, -60.0],
            [80.0, 90.0, 120.0, 130.0, 140.0],
        ],
        [
            [450.0, 800.0, 2830.0, 3500.0, 4950.0],
            [0.0, -9.0, -16.0, -28.0, -55.0],
            [70.0, 80.0, 100.0, 130.0, 135.0],
        ],
        [
            [325.0, 700.0, 2530.0, 3500.0, 4950.0],
            [0.0, -12.0, -30.0, -40.0, -64.0],
            [50.0, 60.0, 170.0, 180.0, 200.0],
        ],
    ],
    [
        [
            [270.0, 2140.0, 2950.0, 3900.0, 4950.0],
            [0.0, -12.0, -26.0, -26.0, -44.0],
            [60.0, 90.0, 100.0, 120.0, 120.0],
        ],
        [
            [350.0, 2000.0, 2800.0, 3600.0, 4950.0],
            [0.0, -20.0, -15.0, -40.0, -56.0],
            [60.0, 100.0, 120.0, 150.0, 200.0],
        ],
        [
            [800.0, 1150.0, 2900.0, 3900.0, 4950.0],
            [0.0, -6.0, -32.0, -20.0, -50.0],
            [80.0, 90.0, 120.0, 130.0, 140.0],
        ],
        [
            [450.0, 800.0, 2830.0, 3800.0, 4950.0],
            [0.0, -11.0, -22.0, -22.0, -50.0],
            [40.0, 80.0, 100.0, 120.0, 120.0],
        ],
        [
            [325.0, 700.0, 2700.0, 3800.0, 4950.0],
            [0.0, -16.0, -35.0, -40.0, -60.0],
            [50.0, 60.0, 170.0, 180.0, 200.0],
        ],
    ],
];

/// The table with its levels as factors and the first formants widened.
fn table(voice: usize) -> Table {
    let mut t = VOICES[voice];
    for [_, level, width] in &mut t {
        *level = level.map(db);
        width[0] = width[0].hypot(WIDEN);
    }
    t
}

/// The widths against the table: 1.6 times at 0, a quarter at 1.
fn widths(sharpness: f64) -> f64 {
    1.6 * (0.25f64 / 1.6).powf(sharpness)
}

/// What the five resonators run on.
#[derive(Clone, Copy, Default)]
struct Bank {
    /// Prewarped corner, `1 / (1 + g (g + k))`, and the gain on the input.
    g: [f64; N],
    a: [f64; N],
    gain: [f64; N],
}

impl Bank {
    fn new(t: &Table, [vowel, shift, sharpness]: [f64; 3], rate: f64) -> Bank {
        let at = vowel * (VOWELS - 1) as f64;
        let from = (at as usize).min(VOWELS - 2);
        let part = at - from as f64;
        let read = |what: usize, i: usize| {
            let (a, b) = (t[from][what][i], t[from + 1][what][i]);
            a + (b - a) * part
        };
        let narrow = shift * widths(sharpness);
        let mut b = Bank::default();
        let mut power = 0.0;
        for i in 0..N {
            let hz = read(0, i) * shift;
            let width = read(2, i) * narrow;
            // Gone before the highest corner there is.
            let level = read(1, i) * (9.0 - 20.0 * hz / rate).clamp(0.0, 1.0);
            let g = prewarp(hz, rate);
            // `width / hz`, warped with the corner: else it is narrower near
            // half the rate, and rings on after `ring`.
            let k = PI * width / rate * (1.0 + g * g) / g;
            b.g[i] = g;
            b.a[i] = 1.0 / (1.0 + g * (g + k));
            // Makes up for the partials of a saw, which fall as 1 / hz. The
            // levels are those of the table before the formants overlap.
            b.gain[i] = level * width;
            power += level * level * width;
        }
        let level = (PI / (3.0 * LEVEL_HZ * power)).sqrt();
        b.gain.iter_mut().for_each(|g| *g *= level);
        b
    }
}

/// The band-passes of one channel, as [`crate::dsp::Svf`].
#[derive(Clone, Copy, Default)]
struct Throat {
    s1: [f64; N],
    s2: [f64; N],
}

impl Throat {
    #[inline]
    fn tick(&mut self, x: f64, b: &Bank) -> f64 {
        let mut y = 0.0;
        for i in 0..N {
            let v = b.gain[i] * x - self.s2[i];
            let band = b.a[i] * (self.s1[i] + b.g[i] * v);
            let low = self.s2[i] + b.g[i] * band;
            self.s1[i] = rest(2.0 * band - self.s1[i]);
            self.s2[i] = rest(2.0 * low - self.s2[i]);
            y += band;
        }
        y
    }
}

struct Formant {
    table: Table,
    /// `vowel`, `shift` and `sharpness`.
    p: [usize; 3],
    mix: usize,
    rate: f64,
    /// What `bank` was made for.
    now: Option<[f64; 3]>,
    bank: Bank,
    s: Vec<Throat>,
}

impl Module for Formant {
    fn restart(&mut self, _: u64, _: f64) -> bool {
        self.now = None;
        self.bank = Bank::default();
        self.s.fill(Throat::default());
        true
    }

    fn run(&mut self, io: &mut Io) {
        let mut i = 0;
        while i < io.n {
            let end = (i + HOLD).min(io.n);
            let to = self.p.map(|p| io.params[p].at(end - 1));
            if self.now != Some(to) {
                self.bank = Bank::new(&self.table, to, self.rate);
                self.now = Some(to);
            }
            for (ch, s) in self.s.iter_mut().enumerate() {
                let x = io.ports[0].ch(ch);
                let o = io.out.ch_mut(ch);
                for j in i..end {
                    let y = s.tick(x[j], &self.bank);
                    o[j] = x[j] + (y - x[j]) * io.params[self.mix].at(j);
                }
            }
            i = end;
        }
    }
}

/// How long the narrowest formant rings, to -60 dB.
fn ring(r: &Reach) -> f64 {
    let narrowest = table(r.choice("voice"))
        .iter()
        .flat_map(|[_, _, width]| *width)
        .fold(f64::INFINITY, f64::min);
    let hz = narrowest * r.bounds("shift").0 * widths(r.bounds("sharpness").1);
    SIXTY_DB / (PI * hz)
}

pub(super) fn formant() -> ModuleDef {
    ModuleDef {
        id: "formant",
        group: "filter",
        scope: Scope::Both,
        summary: "five resonances that sing a vowel: talking basses and leads, choirs",
        inputs: vec![PortDef::audio(
            "in",
            "what is filtered; rich in partials, such as a saw",
        )],
        params: vec![
            ParamDef::choice(
                "voice",
                &["bass", "tenor", "alto", "soprano"],
                "tenor",
                "the voice whose formants these are",
            ),
            ParamDef::linear(
                "vowel",
                (0.0, 1.0),
                0.5,
                "",
                "through i (0), e (0.25), a (0.5), o (0.75) and u (1), as in Italian",
            ),
            ParamDef::log(
                "shift",
                (0.25, 4.0),
                1.0,
                "",
                "moves all formants: 2 is an octave up, a smaller head",
            ),
            ParamDef::linear(
                "sharpness",
                (0.0, 1.0),
                0.5,
                "",
                "broad to narrow; the level swings as formants pass the partials, more when narrow, and far more on high notes",
            ),
            ParamDef::linear("mix", (0.0, 1.0), 1.0, "", "clean to filtered"),
        ],
        channels: like_input,
        ends: Ends::After(ring),
        settles: |r| ring(r).max(0.3),
        cost: |r| {
            let moves = ["vowel", "shift", "sharpness"].iter().any(|p| r.moves(p));
            8.0 + 10.0 * like_input(r) as f64 + if moves { 25.0 } else { 0.0 }
        },
        make: |s| {
            Box::new(Formant {
                table: table(s.choice("voice")),
                p: ["vowel", "shift", "sharpness"].map(|p| s.param(p)),
                mix: s.param("mix"),
                rate: s.rate,
                now: None,
                bank: Bank::default(),
                s: vec![Throat::default(); s.channels],
            })
        },
        ..ModuleDef::blank()
    }
}
