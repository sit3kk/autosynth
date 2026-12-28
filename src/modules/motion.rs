use crate::dsp::random_at;
use crate::patch::EnvPoint;
use crate::registry::*;
use std::f64::consts::TAU;

#[derive(Clone, Copy, PartialEq)]
enum Stage {
    Idle,
    Attack,
    Hold,
    Decay,
    Release,
}

struct Adsr {
    p: [usize; 6],
    rate: f64,
    reset: bool,
    stage: Stage,
    /// Samples into the stage, and the level it began at.
    t: f64,
    from: f64,
    level: f64,
}

/// 0 to 1 over `t` from 0 to 1, bent like a capacitor when `k` is above 0.
fn bend(t: f64, k: f64) -> f64 {
    if t >= 1.0 {
        1.0
    } else if k < 0.01 {
        t
    } else {
        (1.0 - (-k * t).exp()) / (1.0 - (-k).exp())
    }
}

impl Module for Adsr {
    fn restart(&mut self, _: u64, _: f64) -> bool {
        self.level = 0.0;
        self.stage = Stage::Idle;
        true
    }

    fn silent_until_note(&self) -> bool {
        self.stage == Stage::Idle
    }

    fn run(&mut self, io: &mut Io) {
        let [a, h, d, s, r, curve] = self.p;
        let ms = self.rate * 0.001;
        let len = |p: usize| (io.params[p].at(0) * ms).max(1.0);
        let k = io.params[curve].at(0) * 6.0;
        let (al, hl, dl, rl) = (len(a), io.params[h].at(0) * ms, len(d), len(r));
        if io.note.on.is_some() {
            self.from = if self.reset { 0.0 } else { self.level };
            self.stage = Stage::Attack;
            self.t = 0.0;
        }
        if !io.note.gate && self.stage != Stage::Release && self.stage != Stage::Idle {
            self.stage = Stage::Release;
            self.from = self.level;
            self.t = 0.0;
        }
        for i in 0..io.n {
            let sus = io.params[s].at(i);
            self.t += 1.0;
            match self.stage {
                Stage::Idle => self.level = 0.0,
                Stage::Attack => {
                    self.level = self.from + (1.0 - self.from) * bend(self.t / al, k * 0.5);
                    if self.t >= al {
                        self.stage = if hl > 0.0 { Stage::Hold } else { Stage::Decay };
                        self.t = 0.0;
                    }
                }
                Stage::Hold => {
                    self.level = 1.0;
                    if self.t >= hl {
                        self.stage = Stage::Decay;
                        self.t = 0.0;
                    }
                }
                Stage::Decay => self.level = 1.0 + (sus - 1.0) * bend(self.t / dl, k),
                Stage::Release => {
                    self.level = self.from * (1.0 - bend(self.t / rl, k));
                    if self.t >= rl {
                        self.stage = Stage::Idle;
                    }
                }
            }
            io.out.l[i] = self.level;
        }
    }
}

pub(super) fn adsr() -> ModuleDef {
    ModuleDef {
        id: "adsr",
        group: "motion",
        output: Signal::Control,
        summary: "envelope of a note, 0 to 1: attack, hold, decay, sustain, release",
        params: vec![
            ParamDef::log(
                "attack_ms",
                (0.1, 20000.0),
                2.0,
                "ms",
                "time to full; under 1 ms clicks on low notes",
            )
            .per_note(),
            ParamDef::linear("hold_ms", (0.0, 10000.0), 0.0, "ms", "time at full").per_note(),
            ParamDef::log(
                "decay_ms",
                (1.0, 30000.0),
                200.0,
                "ms",
                "time from full to sustain",
            )
            .per_note(),
            ParamDef::linear(
                "sustain",
                (0.0, 1.0),
                0.7,
                "",
                "level while the note is held",
            ),
            ParamDef::log(
                "release_ms",
                (1.0, 20000.0),
                60.0,
                "ms",
                "time to silence once let go",
            )
            .per_note(),
            ParamDef::linear(
                "curve",
                (0.0, 1.0),
                0.7,
                "",
                "0 straight lines, 1 fast first and slow at the end",
            )
            .per_note(),
            ParamDef::choice(
                "retrigger",
                &["from_here", "from_zero"],
                "from_here",
                "where a new note of a sounding mono voice starts the attack",
            ),
        ],
        ends: Ends::At(|r, held| {
            let hi = |p| r.bounds(p).1 * 0.001;
            let fallen = hi("attack_ms") + hi("hold_ms") + hi("decay_ms") + 0.001;
            // With no sustain a note held past its decay is silent already.
            if r.bounds("sustain").1 == 0.0 && held >= fallen {
                fallen
            } else {
                held + hi("release_ms")
            }
        }),
        cost: |_| 7.0,
        make: |s| {
            Box::new(Adsr {
                p: [
                    "attack_ms",
                    "hold_ms",
                    "decay_ms",
                    "sustain",
                    "release_ms",
                    "curve",
                ]
                .map(|p| s.param(p)),
                rate: s.rate,
                reset: s.choice("retrigger") == 1,
                stage: Stage::Idle,
                t: 0.0,
                from: 0.0,
                level: 0.0,
            })
        },
        ..ModuleDef::blank()
    }
}

struct Points {
    // Points stay in their prepared units. Advance through them at the
    // new speed, while preserving the progress of a held note.
    base_beat: f64,
    in_beats: bool,
    repeat_beats: f64,
    until: f64,
    speed: f64,
    origin: f64,
    /// Points in samples.
    p: Vec<EnvPoint>,
    /// Length of a round in samples; 0 plays once.
    every: f64,
    at: usize,
    t: f64,
    global: bool,
    scale: usize,
}

impl Points {
    fn value(&mut self, t: f64) -> f64 {
        let p = &self.p;
        if t < p[self.at].at {
            self.at = 0;
        }
        while self.at + 1 < p.len() && p[self.at + 1].at <= t {
            self.at += 1;
        }
        let a = p[self.at];
        match p.get(self.at + 1) {
            Some(b) if t >= a.at => {
                a.value + (b.value - a.value) * a.curve.at((t - a.at) / (b.at - a.at))
            }
            _ => a.value,
        }
    }
}

impl Module for Points {
    fn tempo(&mut self, beat: f64, origin: f64) {
        if self.in_beats {
            self.speed = self.base_beat / beat;
            self.origin = origin;
        } else if self.repeat_beats > 0.0 {
            let every = self.repeat_beats * beat;
            self.until *= every / self.every;
            self.every = every;
        }
    }

    fn restart(&mut self, _: u64, _: f64) -> bool {
        self.at = 0;
        self.t = 0.0;
        self.until = 0.0;
        true
    }

    fn run(&mut self, io: &mut Io) {
        if io.note.on.is_some() {
            self.t = 0.0;
            self.until = 0.0;
        }
        if self.global && self.repeat_beats == 0.0 {
            self.t = (io.frame as f64 - self.origin) * self.speed;
        }
        for i in 0..io.n {
            let mut t = self.t;
            if self.repeat_beats > 0.0 {
                // A millisecond envelope runs at its own speed. Only its
                // next start follows a change of tempo.
                if self.until <= 0.0 {
                    t = (-self.until).rem_euclid(self.every);
                    self.t = t;
                    self.until = self.every - t;
                }
                self.until -= 1.0;
            } else if self.every > 0.0 {
                t = t.rem_euclid(self.every);
            }
            io.out.l[i] = self.value(t) * io.params[self.scale].at(i);
            self.t += self.speed;
        }
    }
}

pub(super) fn points() -> ModuleDef {
    ModuleDef {
        id: "points",
        group: "motion",
        scope: Scope::Both,
        output: Signal::Control,
        summary: "a drawn envelope of up to 512 points, once or repeating; in the shared graph it runs with the music",
        params: vec![
            ParamDef {
                id: "points",
                holds: Holds::Points {
                    min: -1.0,
                    max: 1.0,
                    default: &[(0.0, 1.0), (1.0, 0.0)],
                },
                moves: Moves::Fixed,
                audio_rate: false,
                help: "each point's time from the start, its value and the way to the next; the last value stays",
            },
            ParamDef::choice("unit", &["beats", "ms"], "beats", "what `at` counts"),
            ParamDef::linear("every", (0.0, 256.0), 0.0, "beats", "above 0: starts again every so many beats").fixed(),
            ParamDef::linear("scale", (0.0, 1.0), 1.0, "", "the whole envelope times this"),
        ],
        ends: Ends::At(|r, _| {
            let p = r.points("points");
            let last = p.last().map_or(0.0, |p| p.at);
            if r.bounds("every").1 > 0.0 || p.last().is_some_and(|p| p.value != 0.0) {
                f64::INFINITY
            } else {
                last * if r.choice("unit") == 0 { r.beat } else { 0.001 }
            }
        }),
        cost: |_| 8.0,
        make: |s| {
            let unit = s.rate * if s.choice("unit") == 0 { s.beat } else { 0.001 };
            Box::new(Points {
                base_beat: s.beat * s.rate,
                repeat_beats: if s.live && s.choice("unit") == 1 {s.number("every")} else {0.0},
                until: 0.0,
                in_beats: s.choice("unit") == 0,
                speed: 1.0,
                origin: 0.0,
                p: s.points("points")
                    .iter()
                    .map(|p| EnvPoint { at: p.at * unit, ..*p })
                    .collect(),
                every: s.number("every") * s.beat * s.rate,
                at: 0,
                t: 0.0,
                global: !s.per_voice,
                scale: s.param("scale"),
            })
        },
        ..ModuleDef::blank()
    }
}

const SHAPES: &[&str] = &[
    "sine",
    "triangle",
    "saw_up",
    "saw_down",
    "square",
    "sample_hold",
    "smooth_random",
];

/// How long a fade that starts again takes to fall to nothing.
const FALL_SECONDS: f64 = 0.01;

struct Lfo {
    next_edge: Option<f64>,
    every: f64,
    origin: f64,
    shape: usize,
    rate_hz: usize,
    depth: usize,
    /// Cycles a sample when it does not move.
    step: Option<f64>,
    turns: Option<Turns>,
    /// Cycles in the loop, for the random shapes to come round.
    round: Option<i64>,
    phase: f64,
    start: f64,
    song: bool,
    positive: bool,
    fade: f64,
    fade_param: Option<usize>,
    /// Whether every note starts the fade, not only the first of a voice.
    each: bool,
    /// Samples since the fade started, and how far in it was before.
    since: u64,
    left: f64,
    key: u64,
    rate: f64,
    /// The time of a jump in samples, and as a part of the cycle.
    edge_frames: f64,
    edge: f64,
}

/// The part of a cycle that a jump takes, both in samples.
fn edge(frames: f64, cycle: f64) -> f64 {
    (frames / cycle).clamp(1e-9, 0.45)
}

impl Lfo {
    /// How far the movement has come in.
    fn come_in(&self, since: u64) -> f64 {
        let t = since as f64;
        let rise = (t / self.fade).min(1.0);
        rise.max(self.left * (1.0 - t / (FALL_SECONDS * self.rate)))
    }

    fn shape(&self, phase: f64) -> f64 {
        let cycle = phase.floor();
        let p = phase - cycle;
        let random = |c: f64| {
            let c = c as i64;
            random_at(self.key, self.round.map_or(c, |r| c.rem_euclid(r)))
        };
        // Jumps are drawn as short lines, so that nothing clicks.
        let soft = |x: f64| (x / self.edge).min(1.0);
        match self.shape {
            0 => (TAU * p).sin(),
            1 => 1.0 - 4.0 * ((p + 0.75).fract() - 0.5).abs(),
            2 => (2.0 * p - 1.0) + (2.0 - 2.0 * p) * (1.0 - soft(p)),
            3 => -((2.0 * p - 1.0) + (2.0 - 2.0 * p) * (1.0 - soft(p))),
            4 => {
                if p < 0.5 {
                    2.0 * soft(p) - 1.0
                } else {
                    1.0 - 2.0 * soft(p - 0.5)
                }
            }
            5 => {
                let (a, b) = (random(cycle - 1.0), random(cycle));
                a + (b - a) * soft(p)
            }
            _ => {
                let (a, b) = (random(cycle), random(cycle + 1.0));
                a + (b - a) * p * p * (3.0 - 2.0 * p)
            }
        }
    }
}

impl Module for Lfo {
    fn tempo(&mut self, beat: f64, origin: f64) {
        if self.every > 0.0 {
            self.origin = origin;
            let cycle = self.every * beat;
            self.step = Some(1.0 / cycle);
            // Keep the current edge until the next discontinuity.
            let width = edge(self.edge_frames, cycle);
            if self.since == 0 {
                self.edge = width;
            }
            self.next_edge = Some(width);
        }
    }

    fn restart(&mut self, key: u64, phase: f64) -> bool {
        self.since = 0;
        self.left = 0.0;
        self.phase = phase;
        if let Some(width) = self.next_edge.take() {
            self.edge = width;
        }
        if !self.song {
            self.key = key;
        }
        true
    }

    fn run(&mut self, io: &mut Io) {
        if let (true, Some(s)) = (self.song, self.step) {
            self.phase = (io.frame as f64 - self.origin) * s;
        }
        if let Some(p) = self.fade_param.filter(|_| io.note.starts) {
            self.fade = io.params[p].at(0) * 0.001 * self.rate;
        }
        if self.each && io.note.starts && self.fade > 0.0 {
            self.left = self.come_in(self.since);
            self.since = 0;
        }
        for i in 0..io.n {
            if let Some(phase) = self.turns.as_ref().and_then(|t| t.phase(io, i)) {
                self.phase = phase;
            }
            let step = self.step.unwrap_or_else(|| {
                let step = io.params[self.rate_hz].at(i) / self.rate;
                self.edge = edge(self.edge_frames, 1.0 / step);
                step
            });
            if let Some(width) = self.next_edge {
                let p = (self.phase + self.start).fract();
                let elapsed = if self.shape == 4 { p % 0.5 } else { p };
                if elapsed < step || elapsed >= width.max(self.edge) {
                    self.edge = width;
                    self.next_edge = None;
                }
            }
            let mut x = self.shape(self.phase + self.start);
            if self.positive {
                x = 0.5 * (x + 1.0);
            }
            if self.fade > 0.0 {
                x *= self.come_in(self.since + i as u64);
            }
            io.out.l[i] = x * io.params[self.depth].at(i);
            self.phase += step;
        }
        self.since += io.n as u64;
    }
}

/// Cycles in a loop: the wanted number and the whole one it is set to.
fn cycles(rate_hz: f64, every: f64, beat: f64, beats: f64) -> (f64, f64) {
    let want = if every > 0.0 {
        beats / every
    } else {
        rate_hz * beats * beat
    };
    (want, want.round().max(1.0))
}

pub(super) fn lfo() -> ModuleDef {
    ModuleDef {
        id: "lfo",
        group: "motion",
        scope: Scope::Both,
        output: Signal::Control,
        summary: "slow movement: sine to square, sample and hold, or a smooth random drift by the seed; free or in beats",
        params: vec![
            ParamDef::choice("shape", SHAPES, "sine", "the movement"),
            ParamDef::log("rate_hz", (0.01, 40.0), 0.5, "Hz", "speed when `every` is 0"),
            ParamDef::linear("every", (0.0, 256.0), 0.0, "beats", "above 0: one cycle in so many beats, in place of rate_hz").fixed(),
            ParamDef::choice("start", &["song", "note"], "song", "`song`: every note hears the same movement; when `note.*` or a node of the voice modulates rate_hz, each note joins that movement and goes on at its own rate. `note`: it starts with each note. In the shared graph it is always `song`"),
            ParamDef::linear("phase", (0.0, 1.0), 0.0, "cycles", "where a cycle starts").fixed(),
            ParamDef::switch("positive", false, "0 to 1 in place of -1 to 1"),
            ParamDef::linear("depth", (0.0, 1.0), 1.0, "", "how much of it; automate it to bring the movement in"),
            ParamDef::linear("fade_in_ms", (0.0, 20000.0), 0.0, "ms", "in a voice: how long it takes to come in").fixed(),
            ParamDef::choice("fade_from", &["voice", "note"], "voice", "in mono, what starts fade_in_ms. `voice`: the first note after a silence; `note`: every note, tied and slid ones too: the movement falls to 0 in 10 ms and comes in again. Its phase runs on"),
            ParamDef::linear("edge_ms", (0.0, 1000.0), 3.0, "ms", "how long a jump of a square, saw or sample_hold takes").fixed(),
        ],
        cost: |_| 14.0,
        turns: |r| (r.choice("start") == 0 && r.bounds("every").1 == 0.0).then_some("rate_hz"),
        notice: |r, beats| {
            if r.choice("start") == 1 {
                return None;
            }
            let (lo, hi) = r.bounds("rate_hz");
            let every = r.bounds("every").1;
            if every == 0.0 && lo != hi {
                return Some("its rate moves, so its phase can jump where the loop comes round; use `every`, or automate `depth`".into());
            }
            let (want, got) = cycles(hi, every, r.beat, beats);
            ((want - got).abs() > 0.02 * got).then(|| {
                format!("{want:.2} cycles do not fit the loop; it runs {got} ({:.3} Hz), so that the seam is smooth", got / (beats * r.beat))
            })
        },
        make: |s| {
            let fade = if s.per_voice {
                s.number("fade_in_ms") * 0.001 * s.rate
            } else {
                0.0
            };
            let song = !s.per_voice || s.choice("start") == 0;
            let every = s.number("every");
            let hz = s.number("rate_hz");
            let mut step = if every > 0.0 {
                Some(1.0 / (every * s.beat * s.rate))
            } else {
                None
            };
            let still = every > 0.0 || !s.moves("rate_hz");
            let mut round = None;
            if still && song {
                if let Some(l) = s.loop_frames {
                    let (_, got) = cycles(hz, every, s.beat, s.beats);
                    step = Some(got / l);
                    round = Some(got as i64);
                }
            }
            if still {
                step = step.or(Some(hz / s.rate));
            }
            let edge_frames = s.number("edge_ms") * 0.001 * s.rate;
            Box::new(Lfo {
                next_edge: None,
                every,
                origin: 0.0,
                shape: s.choice("shape"),
                rate_hz: s.param("rate_hz"),
                depth: s.param("depth"),
                step,
                turns: s.turns.cloned(),
                round,
                phase: 0.0,
                start: s.number("phase"),
                song,
                positive: s.switch("positive"),
                fade,
                fade_param: s.moves("fade_in_ms").then(|| s.param("fade_in_ms")),
                each: (fade > 0.0 || s.moves("fade_in_ms")) && s.choice("fade_from") == 1,
                since: 0,
                left: 0.0,
                // One movement for the whole song, or one for each note.
                key: if song { s.song_random } else { s.random },
                rate: s.rate,
                edge_frames,
                // A rate that moves sets it at every sample.
                edge: step.map_or(0.45, |step| edge(edge_frames, 1.0 / step)),
            })
        },
        ..ModuleDef::blank()
    }
}
