//! Renders a [`Plan`]: every voice over its whole life into its buses, the
//! shared graph over the buses, then down to the output rate.
//!
//! A loop is rendered as it sounds when it has been playing for a while: a
//! tail that runs past the end is in the start already, and the shared
//! effects are run up on the end of the loop before the first frame. A
//! preview renders part of the same thing: the same voices at the same times
//! with the same automation.

mod live;
pub use live::Live;

use crate::compile::{Base, NodePlan, ParamPlan, Plan, Src};
use crate::dsp::{db, decimator, mix64, name_key, random_at};
use crate::issue::Rejected;
use crate::patch::{limits, midi_hz, EnvPoint, Guard, Tail};
use crate::registry::{Buf, Io, Module, NoteNow, Setup, Sung, Track, Turns, BLOCK, TICK};
use crate::schedule::{schedule, NoteOn, Schedule, VoicePlan, What};
use serde::Serialize;

/// Samples between two values of a moving parameter that no audio moves.
const STEP: usize = 4;
/// The longest the shared graph is run up before the first frame.
const LONGEST_SETTLE: f64 = 30.0;
/// The most estimated work of one render, in seconds of the machine the
/// costs were measured on.
pub const MOST_WORK: f64 = 60.0;
/// The most bytes the modules of one render may hold by their own estimate
/// ([`crate::registry::ModuleDef::memory`]). It leaves room for two of the
/// longest responses at the highest rate. The other buffers are not in it:
/// the limits on the frames and the buses bound those.
pub const MOST_HELD: f64 = 512e6;

/// How to render.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Options {
    /// The output rate in Hz.
    pub rate: u32,
    /// Only this part, as a start and a length in beats.
    pub window: Option<(f64, f64)>,
    /// The most estimated work, in seconds; [`MOST_WORK`] is the ceiling.
    pub most_work: f64,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            rate: 48_000,
            window: None,
            most_work: MOST_WORK,
        }
    }
}

/// What a render will take, known before it starts.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Cost {
    /// Frames of the output.
    pub frames: u64,
    /// The most voices at once.
    pub voices: usize,
    /// Voices that give way because `polyphony` is reached.
    pub stolen_voices: usize,
    /// Estimated seconds of work on the machine the costs were measured on;
    /// a guide, not a promise.
    pub estimated_seconds: f64,
    /// Bytes of the working buffers.
    pub memory_bytes: u64,
}

/// Rendered audio with what there is to know about it.
#[derive(Debug, Clone)]
pub struct Rendered {
    /// The rate in Hz.
    pub rate: u32,
    /// The left channel.
    pub left: Vec<f32>,
    /// The right channel, as long as the left.
    pub right: Vec<f32>,
    /// The report.
    pub report: Report,
}

/// What a render found.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Report {
    /// The cost as it was estimated.
    pub cost: Cost,
    /// Whether both channels are the same.
    pub mono: bool,
    /// The peak before the guard, in dBFS; `None` for silence.
    pub peak_before_guard_dbfs: Option<f64>,
    /// Things worth knowing that are not wrong.
    pub notices: Vec<String>,
}

struct Frames {
    /// Engine rate.
    rate: f64,
    over: i64,
    /// The whole performance at the output rate, or zero for live input.
    total: i64,
    /// The part to give, at the output rate.
    from: i64,
    to: i64,
    /// Whether what passes the end comes round.
    round: bool,
}

impl Plan<'_> {
    fn frames(&self, o: &Options) -> Result<Frames, Rejected> {
        if !(limits::RATES.0..=limits::RATES.1).contains(&o.rate) {
            return Err(Rejected::one(
                "rate",
                format!(
                    "{} Hz is out of range {} to {}",
                    o.rate,
                    limits::RATES.0,
                    limits::RATES.1
                ),
            ));
        }
        let over = i64::from(self.instrument.oversample);
        let rate = f64::from(o.rate);
        let total = ((self.performance.seconds() * rate).round() as i64).max(1);
        if (total * over) as u64 > limits::ENGINE_FRAMES {
            return Err(Rejected::one(
                "instrument.oversample",
                format!(
                    "{} frames at {} Hz with oversample {over} are {} at the engine's rate, over {}: lower oversample, the rate or the length",
                    total, o.rate, total * over, limits::ENGINE_FRAMES
                ),
            ));
        }
        let beats = f64::from(self.performance.total_beats());
        let (from, to) = match o.window {
            None => (0, total),
            Some((at, len)) => {
                if !(at.is_finite()
                    && len.is_finite()
                    && at >= 0.0
                    && len > 0.0
                    && at + len <= beats + 1e-9)
                {
                    return Err(Rejected::one(
                        "window",
                        format!("the window must lie inside the {beats} beats of the performance"),
                    ));
                }
                let f = |b: f64| ((b * self.beat() * rate).round() as i64).clamp(0, total);
                (
                    f(at).min(total - 1),
                    f(at + len).max(f(at).min(total - 1) + 1),
                )
            }
        };
        Ok(Frames {
            rate: rate * over as f64,
            over,
            total,
            from,
            to,
            round: self.performance.is_loop() && self.instrument.tail == Tail::Ring,
        })
    }

    /// Seconds the shared graph is run up before the first frame.
    fn settle(&self) -> f64 {
        self.shared
            .iter()
            .map(|n| (n.def.settles)(&n.reach(self.beat())))
            .sum::<f64>()
            .min(LONGEST_SETTLE)
    }

    /// Frames the input and the output of each shared node are late by: it
    /// waits for the slowest of what it reads.
    fn late(&self, rate: f64) -> Vec<Late> {
        let mut nodes: Vec<Late> = Vec::new();
        for n in &self.shared {
            let sources = n.inputs.iter().flatten();
            let into = sources.map(|(s, _)| late_by(*s, &nodes)).max().unwrap_or(0);
            let out = into + n.latency(self.beat(), rate);
            nodes.push(Late { into, out });
        }
        nodes
    }

    fn bus(&self, f: &Frames) -> Bus {
        let dry = self.shared.is_empty();
        let late = late_by(self.out, &self.late(f.rate));
        Bus::range(f, self.settle(), late, dry)
    }

    fn cost_of(&self, f: &Frames, s: &Schedule, bus: &Bus) -> Cost {
        let beat = self.beat();
        // The first output is in the 12.
        let more = 5.0 * self.taps.len().saturating_sub(1) as f64;
        let bend = if self.bends.is_empty() { 0.0 } else { 13.0 };
        let voice = |sung: Sung| -> f64 {
            let nodes = self.voice.iter().map(|n| n.cost(beat, f.rate, Some(sung)));
            bend + nodes.sum::<f64>() + 12.0 + more
        };
        let shared: f64 = self
            .shared
            .iter()
            .map(|n| n.cost(beat, f.rate, None))
            .sum::<f64>()
            + 4.0;
        let global: f64 = self
            .globals
            .iter()
            .map(|n| n.cost(beat, f.rate, None) + 2.0)
            .sum();
        let fixed = self.fixed(f, s);
        let turns = self.voice.iter().chain(&self.shared);
        let turns = turns.filter(|n| n.turns(beat).is_some()).count();
        let lanes = (self.lanes.len() * 20 + turns * 80) as f64;
        let strikes = |v: &VoicePlan| v.strikes(bus.needed(v));
        let sung: f64 = (s.voices.iter().flat_map(strikes))
            .map(|(on, frames)| {
                frames as f64
                    * voice(Sung {
                        key: on.midi,
                        velocity: on.velocity,
                        bends: on.bend.is_some(),
                        seconds: frames as f64 / f.rate,
                        oversample: f.over as f64,
                    })
            })
            .sum();
        let ticks = (f.total * f.over / TICK) as f64;
        let ns = fixed[0]
            + sung
            + shared * bus.shared_frames as f64
            + (global + lanes) * ticks
            + 60.0 * ((f.to - f.from) * f.over) as f64;
        let tables = (self.lanes.len() + self.globals.len() + 2 * turns) as f64 * ticks * 4.0;
        Cost {
            frames: (f.to - f.from) as u64,
            voices: s.most,
            stolen_voices: s.stolen,
            estimated_seconds: ns * 1e-9,
            memory_bytes: (bus.len as usize * self.taps.len()) as u64 * 8
                + tables as u64
                + fixed[1] as u64
                + bus.shared_out as u64 * 8
                + (f.to - f.from) as u64 * 8,
        }
    }

    /// Nanoseconds to make the modules and the bytes they hold.
    fn fixed(&self, f: &Frames, s: &Schedule) -> [f64; 2] {
        let mut fixed = [0.0; 2];
        for (nodes, times) in [(&self.voice, s.voices.len()), (&self.shared, 1)] {
            for n in nodes {
                for (all, x) in fixed.iter_mut().zip(n.fixed(self.beat(), f.rate)) {
                    *all += x * times as f64;
                }
            }
        }
        // Every voice reads the same recordings, lists of partials and frames.
        let nodes = self.voice.iter().chain(&self.shared);
        let settings = nodes.flat_map(|n| &n.settings);
        fixed[1] += crate::sample::bytes(settings.clone()) as f64;
        let [ns, bytes] = crate::bank::weight(settings);
        fixed[0] += ns;
        fixed[1] += bytes;
        fixed
    }

    /// What a render with these options would take, without rendering; an
    /// error when it would be refused.
    pub fn cost(&self, o: &Options) -> Result<Cost, Rejected> {
        let f = self.frames(o)?;
        let s = schedule(self, f.rate, f.total * f.over);
        let c = self.cost_of(&f, &s, &self.bus(&f));
        let most = o.most_work.min(MOST_WORK);
        if c.estimated_seconds > most {
            return Err(Rejected::one(
                "instrument",
                format!(
                    "the render is too heavy: about {:.1} s of work, over {most} s; lower oversample, polyphony, unison, the releases or the length",
                    c.estimated_seconds
                ),
            ));
        }
        self.holds(&f, &s)?;
        Ok(c)
    }

    /// An error when its modules would hold too much.
    fn holds(&self, f: &Frames, s: &Schedule) -> Result<(), Rejected> {
        let [_, held] = self.fixed(f, s);
        if held > MOST_HELD {
            return Err(Rejected::one(
                "instrument",
                format!(
                    "the modules would hold about {:.0} MB, over {:.0} MB; lower oversample or the rate, take out a room or a long delay, make a room smaller or its absorb higher, or use fewer samples",
                    held * 1e-6,
                    MOST_HELD * 1e-6
                ),
            ));
        }
        Ok(())
    }

    /// Extra working memory for a constrained host. Offline voices run one
    /// at a time. Shared graph inputs can also wait for a slower source.
    pub(crate) fn extra_buffers(&self, o: &Options) -> u64 {
        let mut bytes = 0;
        let over = self.instrument.oversample as usize;
        let rate = f64::from(o.rate) * over as f64;
        for n in self.voice.iter().chain(&self.shared) {
            bytes += crate::modules::buffers(n, self.beat(), rate, over);
        }
        let late = self.late(rate);
        for (n, l) in self.shared.iter().zip(&late) {
            for (s, _) in n.inputs.iter().flatten() {
                bytes += (l.into - late_by(*s, &late)) as u64 * 16;
            }
        }
        bytes
    }

    /// The same, however much work it is.
    pub(crate) fn estimate(&self, o: &Options) -> Result<Cost, Rejected> {
        let f = self.frames(o)?;
        let s = schedule(self, f.rate, f.total * f.over);
        self.holds(&f, &s)?;
        Ok(self.cost_of(&f, &s, &self.bus(&f)))
    }

    /// Renders it.
    pub fn render(&self, o: &Options) -> Result<Rendered, Rejected> {
        self.render_until(o, &|| false)
            .map(|r| r.expect("nothing stops it"))
    }

    /// Renders it unless `stop` says so between two voices or two stretches
    /// of the shared graph; then `Ok(None)`.
    pub fn render_until(
        &self,
        o: &Options,
        stop: &dyn Fn() -> bool,
    ) -> Result<Option<Rendered>, Rejected> {
        let cost = self.cost(o)?;
        let f = self.frames(o)?;
        let whole = f.total * f.over;
        let s = schedule(self, f.rate, whole);
        let mut notices = self.notices.clone();
        if s.gate_ended {
            notices.push(if self.instrument.voice_buses.is_empty() {
                "nothing in the voice graph ends a note: each is faded out in 5 ms when it is let go; put an amp with an adsr on its gain before voice_out to shape it".into()
            } else {
                format!(
                    "nothing ends a note in {}: each voice is faded out in 5 ms on every bus when it is let go; put an amp with an adsr on its gain there to shape it",
                    self.endless().join(", ")
                )
            });
        }
        if s.stolen > 0 {
            notices.push(format!(
                "{} notes are cut short because voice.polyphony is {}",
                s.stolen, self.instrument.voice.polyphony
            ));
        }

        let seed = mix64(u64::from(self.performance.seed));
        let mut env = Env {
            lanes: Vec::new(),
            globals: Vec::new(),
            live: false,
            whole,
            round: self.performance.is_loop(),
        };
        env.lanes = self.lanes(&f, env.round);
        self.run_globals(&f, seed, &mut env, &mut notices);

        let voice_turns = self.turns(&self.voice, &f, &env);
        let shared_turns = self.turns(&self.shared, &f, &env);

        // The voices.
        let mut bus = self.bus(&f);
        bus.data = vec![vec![[0.0; 2]; bus.len as usize]; self.taps.len()];
        for v in &s.voices {
            if stop() {
                return Ok(None);
            }
            self.run_voice(v, &f, seed, &env, &voice_turns, &mut bus);
        }

        // The shared graph.
        let taps = decimator(f.over as usize);
        let half = (taps.len() / 2) as i64;
        let (lo, hi) = (f.from * f.over - half, f.to * f.over + half);
        let mut mixed = Vec::new();
        let mut dry = 0;
        let stereo = match self.out {
            Src::Node(k) => {
                mixed = vec![[0.0f32; 2]; (hi - lo) as usize];
                if !self.run_shared(k, &f, seed, &env, &shared_turns, &bus, lo, &mut mixed, stop) {
                    return Ok(None);
                }
                self.shared[k].channels == 2
            }
            Src::Voices(k) => {
                dry = k;
                self.stereo(k)
            }
            _ => false,
        };
        let frame = |i: i64| -> [f32; 2] {
            if mixed.is_empty() {
                bus.read(dry, i)
            } else {
                mixed[(i - lo) as usize]
            }
        };

        // Down to the output rate, the level, the ends, the guard.
        let n = (f.to - f.from) as usize;
        let gain = db(self.performance.gain_db);
        let mut out = [vec![0.0f32; n], vec![0.0f32; if stereo { n } else { 0 }]];
        let edge = ((0.005 * f64::from(o.rate)) as i64).min(f.total / 4).max(1);
        let mut peak = 0.0f64;
        let guard = self.instrument.guard;
        for i in 0..n {
            let at = f.from + i as i64;
            let c = at * f.over;
            let mut x = [0.0f64; 2];
            if f.over == 1 {
                let y = frame(c);
                x = [f64::from(y[0]), f64::from(y[1])];
            } else {
                for (k, t) in taps.iter().enumerate() {
                    let y = frame(c + k as i64 - half);
                    x[0] += t * f64::from(y[0]);
                    if stereo {
                        x[1] += t * f64::from(y[1]);
                    }
                }
            }
            let mut g = gain;
            if !f.round && f.total - at <= edge {
                g *= (f.total - at) as f64 / edge as f64;
            }
            for (c, o) in out.iter_mut().enumerate().take(if stereo { 2 } else { 1 }) {
                let y = x[c] * g;
                peak = peak.max(y.abs());
                o[i] = match guard {
                    Guard::Soft => soften(y),
                    Guard::Off => y,
                } as f32;
            }
        }
        if !peak.is_finite() || out.iter().flatten().any(|x| !x.is_finite()) {
            return Err(Rejected::one(
                "instrument",
                "the sound ran away (a value that is not finite); this is a fault of a module, not of the patch",
            ));
        }
        if peak == 0.0 {
            notices.push("the render is silent".into());
        } else if guard == Guard::Soft && peak > GUARD_KNEE {
            notices.push(format!(
                "the peak was {:.1} dBFS and the guard bent it under -1; lower gain_db for a clean level",
                20.0 * peak.log10()
            ));
        } else if peak > 1.0 {
            notices.push(format!(
                "the peak is {:.1} dBFS: it clips where samples stop at full scale; lower gain_db",
                20.0 * peak.log10()
            ));
        }
        let [left, right] = out;
        let right = if stereo { right } else { left.clone() };
        Ok(Some(Rendered {
            rate: o.rate,
            report: Report {
                cost,
                mono: left == right,
                peak_before_guard_dbfs: (peak > 0.0).then(|| 20.0 * peak.log10()),
                notices,
            },
            left,
            right,
        }))
    }

    fn stereo(&self, tap: usize) -> bool {
        self.voice[self.taps[tap]].channels == 2
    }

    /// Every lane as a value a tick.
    fn lanes(&self, f: &Frames, round: bool) -> Vec<Vec<f32>> {
        let whole = f.total * f.over;
        let ticks = (whole / TICK) as usize + 2;
        let per_beat = self.beat() * f.rate / TICK as f64;
        let total = f64::from(self.performance.total_beats());
        self.lanes
            .iter()
            .map(|l| {
                let p = &l.points;
                let mut k = 0;
                let raw: Vec<f64> = (0..ticks)
                    .map(|i| {
                        let mut b = i as f64 / per_beat;
                        if b >= total && round {
                            b -= total;
                            k = 0;
                        }
                        while k + 1 < p.len() && p[k + 1].at <= b {
                            k += 1;
                        }
                        if b < p[0].at || k + 1 == p.len() {
                            return p[k].value;
                        }
                        let (a, z) = (p[k], p[k + 1]);
                        a.value + (z.value - a.value) * a.curve.at((b - a.at) / (z.at - a.at))
                    })
                    .collect();
                let w = (l.smooth_ms * 0.001 * f.rate / TICK as f64).round() as i64;
                if w < 1 {
                    return raw.iter().map(|x| *x as f32).collect();
                }
                // The mean of the last `w` ticks: a jump becomes a line.
                let n = whole / TICK;
                let at = |i: i64| {
                    raw[if i >= 0 {
                        i
                    } else if round {
                        i.rem_euclid(n.max(1))
                    } else {
                        0
                    } as usize]
                };
                let mut sum: f64 = (1..=w).map(|i| at(-i)).sum();
                (0..ticks as i64)
                    .map(|i| {
                        sum += at(i) - at(i - w);
                        (sum / w as f64) as f32
                    })
                    .collect()
            })
            .collect()
    }

    /// For each node, the cycles of its rate from the start, a value a tick,
    /// without what the voice adds to it.
    fn turns(&self, nodes: &[NodePlan], f: &Frames, env: &Env) -> Vec<Option<Turns>> {
        let of = |p: &ParamPlan| {
            let mut p = p.clone();
            let mods = p.mods.len();
            let song = |s: Src| matches!(s, Src::Global(_));
            p.mods.retain(|m| song(m.from) && m.via.is_none_or(song));
            let rate = |at: i64| {
                let at = at.min(env.whole - 1);
                p.value(env, at, |s| match s {
                    Src::Global(j) => env.read(&env.globals[j], at),
                    _ => 0.0,
                })
            };
            let (mut sum, mut a) = (0.0, rate(0));
            let mut at = vec![0.0];
            for i in 0..=env.whole / TICK {
                // Simpson's rule.
                let (mid, b) = (rate(i * TICK + TICK / 2), rate((i + 1) * TICK));
                sum += (a + 4.0 * mid + b) / 6.0 * TICK as f64 / f.rate;
                at.push(sum);
                a = b;
            }
            Turns {
                at: at.into(),
                round: env.round.then_some(env.whole),
                own: p.mods.len() < mods,
            }
        };
        nodes.iter().map(|n| n.turns(self.beat()).map(of)).collect()
    }

    #[allow(clippy::too_many_arguments)]
    fn setup<'a>(
        &self,
        n: &'a NodePlan,
        f: &Frames,
        rate: f64,
        random: u64,
        per_voice: bool,
        triggers: &'a [f64],
        turns: Option<&'a Turns>,
    ) -> Setup<'a> {
        Setup {
            rate,
            beat: self.beat(),
            loop_frames: self
                .performance
                .is_loop()
                .then(|| (f.total * f.over) as f64 * rate / f.rate),
            beats: f64::from(self.performance.total_beats()),
            live: f.total == 0,
            random,
            song_random: mix64(mix64(u64::from(self.performance.seed)) ^ name_key(&n.id)),
            oversample: f.over as f64,
            latency: n.latency(self.beat(), rate) as usize,
            per_voice,
            inputs: &n.in_channels,
            channels: n.channels,
            triggers,
            turns,
            bends: n.bends,
            def: n.def,
            settings: &n.settings,
            bounds: &n.bounds,
            moving: &n.moving,
        }
    }

    fn graph(
        &self,
        nodes: &[NodePlan],
        f: &Frames,
        rate: f64,
        random: impl Fn(&str) -> u64,
        per_voice: bool,
        turns: &[Option<Turns>],
    ) -> Graph {
        let triggers: Vec<f64> = self
            .performance
            .triggers
            .iter()
            .map(|b| b * self.beat() * rate)
            .collect();
        Graph {
            nodes: nodes
                .iter()
                .enumerate()
                .map(|(k, n)| NodeRun {
                    module: (n.def.make)(&self.setup(
                        n,
                        f,
                        rate,
                        random(&n.id),
                        per_voice,
                        &triggers,
                        turns.get(k).and_then(Option::as_ref),
                    )),
                    params: n.params.iter().map(ParamRun::new).collect(),
                    values: n.params.iter().map(first_track).collect(),
                    inputs: n.inputs.clone(),
                    waits: n.inputs.iter().map(|p| vec![None; p.len()]).collect(),
                    late: 0,
                    in_channels: n.in_channels.clone(),
                    ports: vec![Buf::ZERO; n.inputs.len()],
                    mono: n.channels == 1,
                })
                .collect(),
            outs: vec![Buf::ZERO; nodes.len()],
        }
    }

    /// Shared controls, one value a tick over the whole performance.
    fn run_globals(&self, f: &Frames, seed: u64, env: &mut Env, notices: &mut Vec<String>) {
        if env.round {
            let beats = f64::from(self.performance.total_beats());
            for n in self.voice.iter().chain(&self.globals).chain(&self.shared) {
                if let Some(m) = (n.def.notice)(&n.reach(self.beat()), beats) {
                    notices.push(format!("{}: {m}", n.id));
                }
            }
        }
        if self.globals.is_empty() {
            return;
        }
        let rate = f.rate / TICK as f64;
        let mut g = self.graph(
            &self.globals,
            f,
            rate,
            |id| mix64(seed ^ name_key(id)),
            false,
            &[],
        );
        let ticks = (env.whole / TICK) as usize + 2;
        let mut out = vec![vec![0.0f32; ticks]; self.globals.len()];
        let note = held();
        let mut at = 0;
        while at < ticks {
            let n = BLOCK.min(ticks - at);
            g.run(
                n,
                at as i64,
                at as u64,
                TICK,
                &note,
                0.0,
                env,
                &[],
                at == 0,
                [false; 2],
            );
            for (o, b) in out.iter_mut().zip(&g.outs) {
                for (o, x) in o[at..at + n].iter_mut().zip(&b.l) {
                    *o = *x as f32;
                }
            }
            at += n;
        }
        env.globals = out;
    }

    fn run_voice(
        &self,
        v: &VoicePlan,
        f: &Frames,
        seed: u64,
        env: &Env,
        turns: &[Option<Turns>],
        bus: &mut Bus,
    ) {
        let last = bus.needed(v);
        if last <= 0 {
            return;
        }
        // Where the whole render leaves the voice: a part cuts its blocks at
        // the same places, as the length of a block is heard.
        let whole = if f.round {
            v.end
        } else {
            let after = (f.total - f.to) * f.over;
            v.end.min(bus.from + bus.len + after - v.start)
        };
        let What::On(first) = v.events[0].1 else {
            return;
        };
        let mut g = self.graph(
            &self.voice,
            f,
            f.rate,
            |id| mix64(seed ^ name_key(id) ^ first.random.rotate_left(17)),
            true,
            turns,
        );
        let glide = (self.instrument.voice.glide_ms * 0.001 * f.rate).max(1.0);
        let mut note = held();
        let mut now: NoteOn = first;
        // The pitch in MIDI numbers: where a glide began, where it ends.
        let (mut from, mut to, mut since) = (f64::from(first.midi), f64::from(first.midi), glide);
        // How the note bends: its points, the last one passed, its start.
        let mut bend = Bend::default();
        let per_beat = self.beat() * f.rate;
        let mut next = 0;
        let mut at = 0i64;
        // Whether the last block was a whole one in which nothing of the note
        // moved, but for its pitch, and whether its pitch stood still too.
        let mut stood = [false; 2];
        // The last sample of the last block.
        let mut ended = 0;
        while at < last {
            let events = next;
            note.on = None;
            note.starts = false;
            while next < v.events.len() && v.events[next].0 <= at {
                match v.events[next].1 {
                    What::On(on) => {
                        if on.glide {
                            from += (to - from) * (since / glide).min(1.0);
                            from += bend.at((at - bend.start) as f64 / per_beat);
                            since = 0.0;
                        } else {
                            from = f64::from(on.midi);
                            since = glide;
                        }
                        to = f64::from(on.midi);
                        bend = Bend {
                            points: on.bend.map_or(&[], |k| &self.bends[k]),
                            passed: 0,
                            start: v.events[next].0,
                        };
                        note.velocity = on.velocity;
                        note.accent = on.accent;
                        note.midi = on.midi;
                        note.random = 0.5 + 0.5 * random_at(on.random, 7);
                        note.nth = on.nth;
                        note.gate = true;
                        if on.retrigger {
                            note.on = Some(at > 0);
                        }
                        now = on;
                        note.starts = true;
                    }
                    What::Off => note.gate = false,
                }
                next += 1;
            }
            let mut n = (whole - at).min(BLOCK as i64);
            if let Some(e) = v.events.get(next) {
                n = n.min(e.0 - at);
            }
            let n = n as usize;
            let same = next == events;
            let before = note.hz[ended];
            if !bend.points.is_empty() {
                let begun = at - bend.start;
                for (i, hz) in note.hz.iter_mut().enumerate().take(n) {
                    let st = from + (to - from) * (since / glide).min(1.0);
                    *hz = midi_hz(st + bend.at((begun + i as i64) as f64 / per_beat));
                    since += 1.0;
                }
            } else if since >= glide {
                note.hz = [midi_hz(to); BLOCK];
            } else {
                for hz in &mut note.hz {
                    *hz = midi_hz(from + (to - from) * (since / glide).min(1.0));
                    since += 1.0;
                }
                since -= (BLOCK - n) as f64;
            }
            let still = [same, same && note.hz[..n].iter().all(|hz| *hz == before)];
            ended = n - 1;
            let random = random_at(now.random, 7);
            let frame = v.start + at;
            g.run(
                n,
                frame,
                at as u64,
                1,
                &note,
                random,
                env,
                &[],
                note.starts,
                [still[0] && stood[0], still[1] && stood[1]],
            );
            stood = still.map(|s| s && n == BLOCK);
            for (k, &tap) in self.taps.iter().enumerate() {
                let out = &g.outs[tap];
                let stereo = self.stereo(k);
                for i in 0..n {
                    let p = at + i as i64;
                    if p < v.skip {
                        continue;
                    }
                    let mut w = 1.0;
                    let left = v.end - p;
                    if left <= v.fade {
                        w = left as f64 / v.fade as f64;
                    } else if v.skip > 0 && p - v.skip < v.fade {
                        // The far side of the seam fades the way it came.
                        w = (p - v.skip) as f64 / v.fade as f64;
                    }
                    let l = out.l[i] * w;
                    let r = if stereo { out.r[i] * w } else { l };
                    bus.add(k, v.start + p, [l as f32, r as f32]);
                }
            }
            at += n as i64;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn run_shared(
        &self,
        out: usize,
        f: &Frames,
        seed: u64,
        env: &Env,
        turns: &[Option<Turns>],
        bus: &Bus,
        lo: i64,
        mixed: &mut [[f32; 2]],
        stop: &dyn Fn() -> bool,
    ) -> bool {
        let mut g = self.graph(
            &self.shared,
            f,
            f.rate,
            |id| mix64(seed ^ name_key(id)),
            false,
            turns,
        );
        let late = self.late(f.rate);
        g.align(&late);
        let late = late[out].out;
        let note = held();
        let start = bus.shared_from;
        let hi = lo + mixed.len() as i64 + late;
        let mut at = start;
        let mut voices: Vec<(Buf, bool)> = (0..self.taps.len())
            .map(|k| (Buf::ZERO, self.stereo(k)))
            .collect();
        while at < hi {
            if (at - start) % (BLOCK as i64 * 4096) == 0 && stop() {
                return false;
            }
            let n = (BLOCK as i64).min(hi - at) as usize;
            for (k, (b, stereo)) in voices.iter_mut().enumerate() {
                for i in 0..n {
                    let x = bus.read(k, at + i as i64);
                    b.l[i] = f64::from(x[0]);
                    if *stereo {
                        b.r[i] = f64::from(x[1]);
                    }
                }
            }
            g.run(
                n,
                at,
                (at - start) as u64,
                1,
                &note,
                0.0,
                env,
                &voices,
                at == start,
                [false; 2],
            );
            let o = &g.outs[out];
            let stereo = self.shared[out].channels == 2;
            for i in 0..n {
                let k = at + i as i64 - late - lo;
                if k >= 0 {
                    let l = o.l[i] as f32;
                    mixed[k as usize] = [l, if stereo { o.r[i] as f32 } else { l }];
                }
            }
            at += n as i64;
        }
        true
    }
}

#[derive(Default)]
struct Bend<'a> {
    points: &'a [EnvPoint],
    passed: usize,
    /// The frame of the voice its note starts at.
    start: i64,
}

impl Bend<'_> {
    /// Semitones at a beat of the note, asked for in order.
    fn at(&mut self, beat: f64) -> f64 {
        let p = self.points;
        while self.passed + 1 < p.len() && p[self.passed + 1].at <= beat {
            self.passed += 1;
        }
        let Some(a) = p.get(self.passed) else {
            return 0.0;
        };
        match p.get(self.passed + 1) {
            Some(z) if beat >= a.at => {
                a.value + (z.value - a.value) * a.curve.at((beat - a.at) / (z.at - a.at))
            }
            _ => a.value,
        }
    }
}

const GUARD_KNEE: f64 = 0.707_945_784_384_137_9;

/// Linear up to -3 dBFS, then bent to stay under -1 dBFS.
pub(crate) fn soften(x: f64) -> f64 {
    let top = 0.891_250_938_133_745_6 - GUARD_KNEE;
    let a = x.abs();
    if a <= GUARD_KNEE {
        x
    } else {
        (GUARD_KNEE + top * ((a - GUARD_KNEE) / top).tanh()).copysign(x)
    }
}

struct Late {
    into: i64,
    out: i64,
}

/// Frames a source of the shared graph is late by; the voices never are.
fn late_by(s: Src, nodes: &[Late]) -> i64 {
    match s {
        Src::Node(k) => nodes[k].out,
        _ => 0,
    }
}

fn held() -> NoteNow {
    NoteNow {
        hz: [midi_hz(60.0); BLOCK],
        gate: true,
        on: None,
        starts: false,
        velocity: 1.0,
        accent: 0.0,
        midi: 60,
        random: 0.0,
        nth: 0,
    }
}

/// The sums of the voices over the frames that are needed.
struct Bus {
    /// One for each of `Plan::taps`.
    data: Vec<Vec<[f32; 2]>>,
    /// The first frame it holds.
    from: i64,
    len: i64,
    whole: i64,
    round: bool,
    /// Whether it holds one whole round, read with any frame.
    all: bool,
    /// Where the shared graph starts and how far it runs.
    shared_from: i64,
    shared_frames: i64,
    shared_out: i64,
}

impl Bus {
    fn range(f: &Frames, settle: f64, late: i64, dry: bool) -> Bus {
        let whole = f.total * f.over;
        let half = decimator(f.over as usize).len() as i64 / 2;
        let (lo, end) = (f.from * f.over - half, f.to * f.over + half);
        let hi = end + late;
        let run = if dry {
            0
        } else {
            (settle * f.rate) as i64 + BLOCK as i64
        };
        let block = BLOCK as i64;
        let mut from = (lo - run).div_euclid(block) * block;
        if !f.round {
            from = from.max(-half.div_euclid(block) * block - block);
        }
        let all = f.round && hi - from >= whole;
        Bus {
            data: Vec::new(),
            from: if all { 0 } else { from },
            len: if all { whole } else { hi - from },
            whole,
            round: f.round,
            all,
            shared_from: from,
            shared_frames: if dry { 0 } else { hi - from },
            shared_out: if dry { 0 } else { end - lo },
        }
    }

    /// How many frames of a voice are needed, from its start.
    fn needed(&self, v: &VoicePlan) -> i64 {
        if self.all {
            return v.end;
        }
        let hi = self.from + self.len;
        let first = if self.round {
            // The earliest round in which it still sounds in the range.
            (self.from - v.start - v.end).div_euclid(self.whole) + 1
        } else {
            0
        };
        let s = v.start + first * self.whole;
        let reach = (hi - s - v.skip.min(0)).min(v.end);
        if s + v.end <= self.from || s + v.skip >= hi {
            return 0;
        }
        if v.skip > 0 {
            v.end
        } else {
            reach.max(0)
        }
    }

    #[inline]
    fn add(&mut self, tap: usize, frame: i64, x: [f32; 2]) {
        let data = &mut self.data[tap];
        let mut put = |i: i64| {
            let o = &mut data[i as usize];
            o[0] += x[0];
            o[1] += x[1];
        };
        if self.all {
            put(frame.rem_euclid(self.whole));
        } else if self.round {
            let mut i = (frame - self.from).rem_euclid(self.whole);
            while i < self.len {
                put(i);
                i += self.whole;
            }
        } else {
            let i = frame - self.from;
            if (0..self.len).contains(&i) {
                put(i);
            }
        }
    }

    #[inline]
    fn read(&self, tap: usize, frame: i64) -> [f32; 2] {
        let i = if self.all {
            let i = frame - self.from;
            if (0..self.len).contains(&i) {
                i
            } else {
                i.rem_euclid(self.whole)
            }
        } else {
            frame - self.from
        };
        self.data[tap].get(i as usize).copied().unwrap_or([0.0; 2])
    }
}

/// What a graph reads from outside.
struct Env {
    lanes: Vec<Vec<f32>>,
    globals: Vec<Vec<f32>>,
    live: bool,
    whole: i64,
    round: bool,
}

impl Env {
    /// A table at an engine frame.
    #[inline]
    fn read(&self, t: &[f32], frame: i64) -> f64 {
        let f = if self.round {
            frame.rem_euclid(self.whole)
        } else {
            frame.clamp(0, self.whole)
        };
        let (i, r) = ((f / TICK) as usize, f % TICK);
        let a = f64::from(t[i]);
        if r == 0 {
            return a;
        }
        a + (f64::from(t[i + 1]) - a) * r as f64 / TICK as f64
    }
}

impl ParamPlan {
    /// The value at an engine frame, given its sources there.
    #[inline]
    fn value(&self, env: &Env, at: i64, control: impl Fn(Src) -> f64) -> f64 {
        let mut x = match self.base {
            Base::Still(v) => v,
            Base::Lane(l) => env.read(&env.lanes[l], at),
            Base::Macro(l, m) => m.at(env.read(&env.lanes[l], at), self.log),
        };
        for m in &self.mods {
            let mut a = m.amount * control(m.from);
            if let Some(v) = m.via {
                a *= control(v);
            }
            x += a;
        }
        if self.log {
            x = x.exp2();
        }
        x.clamp(self.min, self.max)
    }
}

struct ParamRun {
    plan: ParamPlan,
    follows_note: bool,
    reads_key: bool,
    last: f64,
}

impl ParamRun {
    fn new(p: &Option<ParamPlan>) -> Option<ParamRun> {
        let p = p.as_ref()?;
        p.moves().then(|| ParamRun {
            plan: p.clone(),
            follows_note: p.follows_note(),
            reads_key: p.reads_key(),
            last: 0.0,
        })
    }
}

fn first_track(p: &Option<ParamPlan>) -> Track {
    let v = match p {
        Some(ParamPlan {
            base: Base::Still(v),
            log,
            ..
        }) => {
            if *log {
                v.exp2()
            } else {
                *v
            }
        }
        _ => 0.0,
    };
    let moving = p.as_ref().is_some_and(ParamPlan::moves);
    Track {
        v: [v; BLOCK],
        moving,
        rests: false,
        audio: p.as_ref().is_some_and(|p| p.audio),
    }
}

/// Holds a source back until the slowest one beside it is there.
#[derive(Clone)]
struct Wait {
    line: Vec<[f64; 2]>,
    at: usize,
}

impl Wait {
    fn new(frames: i64) -> Option<Wait> {
        (frames > 0).then(|| Wait {
            line: vec![[0.0; 2]; frames as usize],
            at: 0,
        })
    }

    fn run(&mut self, b: &Buf, n: usize) -> Buf {
        let mut o = Buf::ZERO;
        for i in 0..n {
            let x = std::mem::replace(&mut self.line[self.at], [b.l[i], b.r[i]]);
            (o.l[i], o.r[i]) = (x[0], x[1]);
            self.at = (self.at + 1) % self.line.len();
        }
        o
    }
}

struct NodeRun {
    module: Box<dyn Module>,
    params: Vec<Option<ParamRun>>,
    values: Vec<Track>,
    inputs: Vec<Vec<(Src, f64)>>,
    /// One for each of `inputs`.
    waits: Vec<Vec<Option<Wait>>>,
    /// Frames its input is late by.
    late: i64,
    in_channels: Vec<usize>,
    ports: Vec<Buf>,
    mono: bool,
}

struct Graph {
    nodes: Vec<NodeRun>,
    outs: Vec<Buf>,
}

impl Graph {
    fn align(&mut self, late: &[Late]) {
        for (n, l) in self.nodes.iter_mut().zip(late) {
            n.late = l.into;
            for (w, (s, _)) in n.waits.iter_mut().flatten().zip(n.inputs.iter().flatten()) {
                *w = Wait::new(l.into - late_by(*s, late));
            }
        }
    }

    /// One block. `scale` is engine frames a sample (a tick in the graph of
    /// the shared controls); `fresh` is true when a note starts or the graph
    /// does; `still` when the note is as it was all through the last
    /// block, but for its pitch, and when its pitch is too.
    #[allow(clippy::too_many_arguments)]
    fn run(
        &mut self,
        n: usize,
        frame: i64,
        age: u64,
        scale: i64,
        note: &NoteNow,
        random: f64,
        env: &Env,
        voices: &[(Buf, bool)],
        fresh: bool,
        still: [bool; 2],
    ) {
        for k in 0..self.nodes.len() {
            let (done, rest) = self.outs.split_at_mut(k);
            let node = &mut self.nodes[k];
            let frame = frame - node.late;
            let control = |s: Src, i: usize| -> f64 {
                match s {
                    Src::Node(j) => done[j].l[i],
                    Src::Global(j) => env.read(&env.globals[j], frame + i as i64 * scale),
                    Src::Note(0) => note.velocity,
                    Src::Note(1) => note.accent,
                    Src::Note(2) => (note.hz[i] / 261.625_565_300_598_6).log2(),
                    Src::Note(3) => random,
                    Src::Note(_) => f64::from(u8::from(note.gate)),
                    Src::Voices(_) => 0.0,
                }
            };
            for (p, t) in node.params.iter_mut().zip(&mut node.values) {
                let Some(p) = p else { continue };
                if p.plan.per_note && !fresh {
                    continue;
                }
                t.rests = p.follows_note && still[usize::from(p.reads_key)];
                if t.rests {
                    continue;
                }
                let value = |i: usize| -> f64 {
                    let at = if scale == TICK && env.live {
                        (frame + i as i64) * scale
                    } else {
                        frame + i as i64 * scale
                    };
                    p.plan.value(env, at, |s| control(s, i))
                };
                if p.plan.per_note {
                    t.v = [value(0); BLOCK];
                    continue;
                }
                if age == 0 {
                    p.last = value(0);
                }
                let mut i = 0;
                let hop = if t.audio { 1 } else { STEP };
                while i < n {
                    let end = (i + hop).min(n);
                    let v = value(end - 1);
                    let step = (v - p.last) / (end - i) as f64;
                    for (j, x) in t.v[i..end].iter_mut().enumerate() {
                        *x = p.last + step * (j + 1) as f64;
                    }
                    p.last = v;
                    i = end;
                }
            }
            for (((port, from), waits), ch) in node
                .ports
                .iter_mut()
                .zip(&node.inputs)
                .zip(&mut node.waits)
                .zip(&node.in_channels)
            {
                for (s, &(src, gain)) in from.iter().enumerate() {
                    let audio = match src {
                        Src::Node(j) => Some((&done[j], true)),
                        Src::Voices(k) => voices.get(k).map(|(b, stereo)| (b, *stereo)),
                        _ => None,
                    };
                    let held;
                    let audio = match (&mut waits[s], audio) {
                        (Some(w), Some((b, stereo))) => {
                            held = w.run(b, n);
                            Some((&held, stereo))
                        }
                        _ => audio,
                    };
                    match audio {
                        Some((b, stereo)) => {
                            for c in 0..*ch {
                                // A mono source feeds both sides.
                                let x = if stereo { b.ch(c) } else { &b.l };
                                let o = port.ch_mut(c);
                                if s == 0 {
                                    for i in 0..n {
                                        o[i] = x[i] * gain;
                                    }
                                } else {
                                    for i in 0..n {
                                        o[i] += x[i] * gain;
                                    }
                                }
                            }
                        }
                        None => {
                            for (i, o) in port.l.iter_mut().enumerate().take(n) {
                                let x = control(src, i) * gain;
                                *o = if s == 0 { x } else { *o + x };
                            }
                        }
                    }
                }
            }
            for (port, ch) in node.ports.iter_mut().zip(&node.in_channels) {
                if *ch == 1 {
                    port.r = port.l;
                }
            }
            let out = &mut rest[0];
            node.module.run(&mut Io {
                n,
                frame,
                age,
                ports: &node.ports,
                params: &node.values,
                note,
                out,
            });
            if node.mono {
                out.r = out.l;
            }
        }
    }
}
