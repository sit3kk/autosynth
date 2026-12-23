use super::like_input;
use crate::dsp::db;
use crate::registry::*;

struct Compressor {
    p: [usize; 6],
    rate: f64,
    /// Gain reduction in dB.
    down: f64,
    channels: usize,
}

impl Module for Compressor {
    fn run(&mut self, io: &mut Io) {
        let [threshold, ratio, attack, release, makeup, mix] =
            self.p.map(|p| io.params[p].at(io.n - 1));
        let coef = |ms: f64| 1.0 - (-1.0 / (ms * 0.001 * self.rate)).exp();
        let (a, r) = (coef(attack), coef(release));
        let up = db(makeup);
        for i in 0..io.n {
            let mut peak = io.ports[0].l[i].abs();
            if self.channels == 2 {
                peak = peak.max(io.ports[0].r[i].abs());
            }
            let over = 20.0 * peak.max(1e-7).log10() - threshold;
            // A knee 6 dB wide.
            let want = (1.0 - 1.0 / ratio)
                * if over <= -3.0 {
                    0.0
                } else if over >= 3.0 {
                    over
                } else {
                    (over + 3.0).powi(2) / 12.0
                };
            self.down += (want - self.down) * if want > self.down { a } else { r };
            let g = db(-self.down) * up;
            for c in 0..self.channels {
                let x = io.ports[0].ch(c)[i];
                io.out.ch_mut(c)[i] = x + (x * g - x) * mix;
            }
        }
    }
}

pub(super) fn compressor() -> ModuleDef {
    ModuleDef {
        id: "compressor",
        group: "dynamics",
        scope: Scope::Shared,
        summary: "evens out the level of this sound by its own peaks, both sides together",
        inputs: vec![PortDef::audio("in", "what is compressed")],
        params: vec![
            ParamDef::linear("threshold_db", (-60.0, 0.0), -18.0, "dB", "where it starts"),
            ParamDef::log(
                "ratio",
                (1.0, 20.0),
                3.0,
                "",
                "how many dB in make one dB out",
            ),
            ParamDef::log(
                "attack_ms",
                (0.05, 200.0),
                8.0,
                "ms",
                "how fast it turns down; slow lets the attack through",
            ),
            ParamDef::log(
                "release_ms",
                (5.0, 2000.0),
                120.0,
                "ms",
                "how fast it lets go",
            ),
            ParamDef::linear("makeup_db", (0.0, 24.0), 0.0, "dB", "level afterwards"),
            ParamDef::linear("mix", (0.0, 1.0), 1.0, "", "clean to compressed"),
        ],
        channels: like_input,
        ends: Ends::After(|_| 0.0),
        settles: |r| 0.008 * r.bounds("release_ms").1,
        cost: |_| 40.0,
        make: |s| {
            Box::new(Compressor {
                p: [
                    "threshold_db",
                    "ratio",
                    "attack_ms",
                    "release_ms",
                    "makeup_db",
                    "mix",
                ]
                .map(|p| s.param(p)),
                rate: s.rate,
                down: 0.0,
                channels: s.channels,
            })
        },
        ..ModuleDef::blank()
    }
}

struct Duck {
    /// Event times in frames, in order.
    events: Vec<f64>,
    round: Option<f64>,
    p: [usize; 4],
    rate: f64,
    channels: usize,
}

impl Module for Duck {
    fn run(&mut self, io: &mut Io) {
        let [depth, attack, hold, release] = self.p;
        let ms = 0.001 * self.rate;
        let at = |p: usize| io.params[p].at(0) * ms;
        let (a, h, r) = (at(attack).max(1.0), at(hold), at(release).max(1.0));
        let shape = |t: f64| {
            if t < 0.0 {
                0.0
            } else if t < a {
                t / a
            } else if t < a + h {
                1.0
            } else if t < a + h + r {
                let x = (t - a - h) / r;
                1.0 - x * x * (3.0 - 2.0 * x)
            } else {
                0.0
            }
        };
        let n = self.events.len();
        for i in 0..io.n {
            let mut f = (io.frame + i as i64) as f64;
            if let Some(l) = self.round {
                f = f.rem_euclid(l);
            }
            // The last event and the one before it, round the loop.
            let k = self.events.partition_point(|e| *e <= f);
            let since = |back: usize| -> f64 {
                if k >= back {
                    f - self.events[k - back]
                } else {
                    match self.round {
                        Some(l) if n >= back - k => f + l - self.events[n + k - back],
                        _ => -1.0,
                    }
                }
            };
            let s = if n == 0 {
                0.0
            } else {
                shape(since(1)).max(shape(since(2)))
            };
            let g = db(-s * io.params[depth].at(i));
            for c in 0..self.channels {
                io.out.ch_mut(c)[i] = io.ports[0].ch(c)[i] * g;
            }
        }
    }
}

pub(super) fn duck() -> ModuleDef {
    ModuleDef {
        id: "duck",
        group: "dynamics",
        scope: Scope::Shared,
        summary: "turns down at given times, for rhythm or to leave room for a kick; driven by times, not by another part's audio (it is no sidechain)",
        inputs: vec![PortDef::audio("in", "what is turned down")],
        params: vec![
            ParamDef::choice("on", &["beats", "triggers"], "beats", "`beats`: every `every_beats`; `triggers`: the performance's `triggers`"),
            ParamDef::linear("every_beats", (0.125, 64.0), 1.0, "beats", "how often").fixed(),
            ParamDef::linear("offset_beats", (0.0, 64.0), 0.0, "beats", "where the first is").fixed(),
            ParamDef::linear("depth_db", (0.0, 48.0), 9.0, "dB", "how far down"),
            ParamDef::log("attack_ms", (0.1, 200.0), 4.0, "ms", "how fast it goes down"),
            ParamDef::linear("hold_ms", (0.0, 1000.0), 30.0, "ms", "how long it stays"),
            ParamDef::log("release_ms", (1.0, 4000.0), 180.0, "ms", "how fast it comes back"),
        ],
        channels: like_input,
        ends: Ends::After(|_| 0.0),
        cost: |_| 28.0,
        make: |s| {
            let events = if s.choice("on") == 1 {
                let mut t = s.triggers.to_vec();
                t.sort_by(f64::total_cmp);
                t
            } else {
                let (every, from) = (s.number("every_beats"), s.number("offset_beats"));
                (0..)
                    .map(|k| from + k as f64 * every)
                    .take_while(|b| *b < s.beats - 1e-9)
                    .map(|b| b * s.beat * s.rate)
                    .collect()
            };
            Box::new(Duck {
                events,
                round: s.loop_frames,
                p: ["depth_db", "attack_ms", "hold_ms", "release_ms"].map(|p| s.param(p)),
                rate: s.rate,
                channels: s.channels,
            })
        },
        ..ModuleDef::blank()
    }
}
