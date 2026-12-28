//! Turns a patch into a [`Plan`]: every name resolved, every value checked,
//! the graphs in a stable order. It allocates nothing that grows with the
//! length of the audio, so a wrong or an oversized patch costs nothing.
//!
//! The value of a parameter is made in this order:
//!
//! 1. the *base*: the node's `params`, or the default;
//! 2. a *macro* that maps to it replaces the base;
//! 3. an *automation* lane replaces both, and moves in musical time;
//! 4. every *modulation* is added: in octaves on a logarithmic parameter, in
//!    its own unit on a linear one, each scaled by its `via`;
//! 5. the sum is held inside the parameter's range.

use crate::bank::Bank;
use crate::issue::{closest, Issues, Rejected};
use crate::patch::{
    limits, midi_hz, pitch, EnvPoint, Frame, Instrument, Node, NoteName, Partial, PartialTable,
    Performance, Zone,
};
use crate::registry::{
    valid_id, Ends, Holds, Lives, ModuleDef, Moves, Placed, Reach, Registry, Scale, Scope, Setting,
    Signal, Sung, BLOCK,
};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet};

/// The control signals of the note itself.
pub(crate) const NOTE_SOURCES: &[&str] = &[
    "note.velocity",
    "note.accent",
    "note.key",
    "note.random",
    "note.gate",
];

/// Where a signal comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Src {
    /// The node at this place of the same graph.
    Node(usize),
    /// The sum over the voices of an output, by its place in `Plan::taps`.
    Voices(usize),
    /// A shared control node, read by any graph.
    Global(usize),
    /// `note.*`, by its place in [`NOTE_SOURCES`].
    Note(usize),
}

/// How a macro sets a parameter.
#[derive(Debug, Clone, Copy)]
pub(crate) struct MapPlan {
    pub min: f64,
    pub max: f64,
    pub curve: f64,
}

impl MapPlan {
    /// The parameter's value (its log2 on a logarithmic scale).
    pub fn at(&self, m: f64, log: bool) -> f64 {
        let t = m.clamp(0.0, 1.0).powf(self.curve);
        if log {
            let (a, b) = (self.min.log2(), self.max.log2());
            a + (b - a) * t
        } else {
            self.min + (self.max - self.min) * t
        }
    }
}

/// What a parameter stands at before modulation.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Base {
    Still(f64),
    Lane(usize),
    Macro(usize, MapPlan),
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct ModPlan {
    pub from: Src,
    pub via: Option<Src>,
    pub amount: f64,
}

/// A number of a node.
#[derive(Debug, Clone)]
pub(crate) struct ParamPlan {
    pub base: Base,
    pub mods: Vec<ModPlan>,
    pub log: bool,
    pub min: f64,
    pub max: f64,
    pub per_note: bool,
    /// Whether audio is among the sources of `mods`.
    pub audio: bool,
}

/// Blocks of a note in which what follows it moves: two where it starts and
/// two where it ends.
const STEPS: f64 = 4.0;

impl ParamPlan {
    pub fn moves(&self) -> bool {
        !self.mods.is_empty() || !matches!(self.base, Base::Still(_))
    }

    /// Whether nothing but the note moves it, so that it stands still while
    /// the note does.
    pub fn follows_note(&self) -> bool {
        matches!(self.base, Base::Still(_)) && self.note_sources_only()
    }

    pub fn note_sources_only(&self) -> bool {
        let note = |s: Src| matches!(s, Src::Note(_));
        self.mods
            .iter()
            .all(|m| note(m.from) && m.via.is_none_or(note))
    }

    /// Whether the pitch of the note is among its sources.
    pub fn reads_key(&self) -> bool {
        let key = Src::Note(2);
        let mut mods = self.mods.iter();
        mods.any(|m| m.from == key || m.via == Some(key))
    }
}

pub(crate) struct NodePlan<'r> {
    pub id: String,
    pub def: &'r ModuleDef,
    pub settings: Vec<Setting>,
    pub bounds: Vec<(f64, f64)>,
    pub params: Vec<Option<ParamPlan>>,
    pub inputs: Vec<Vec<(Src, f64)>>,
    pub in_channels: Vec<usize>,
    pub channels: usize,
    /// Which parameters move.
    pub moving: Vec<bool>,
    /// Which of them audio moves.
    pub audio: Vec<bool>,
    /// Whether a note of the performance has a `bend` or a `string`.
    pub bends: bool,
    /// The lowest and the highest pitch of the performance in Hz.
    pub hz: (f64, f64),
    /// The lowest and the highest bend, as ratios.
    pub bent: (f64, f64),
    /// Whether a voice can go from one note to another.
    pub wanders: bool,
    /// See [`Reach::lives`].
    pub lives: Lives,
}

impl NodePlan<'_> {
    pub fn reach(&self, beat: f64) -> Reach<'_> {
        Reach {
            def: self.def,
            settings: &self.settings,
            bounds: &self.bounds,
            audio: &self.audio,
            params: &self.params,
            bends: self.bends,
            beat,
            inputs: &self.in_channels,
            note_hz: midi_hz(60.0),
            hz: self.hz,
            bent: self.bent,
            wanders: self.wanders,
            lives: &self.lives,
            key: None,
            rate: 48_000.0,
            sung: None,
            settled: false,
        }
    }

    /// Frames its output is late by at an engine rate: whole blocks, so that
    /// what follows reads its parameters at the frames it would without.
    pub fn latency(&self, beat: f64, rate: f64) -> i64 {
        let mut reach = self.reach(beat);
        reach.rate = rate;
        let blocks = (self.def.latency)(&reach) * rate / BLOCK as f64;
        (blocks - 1e-6).ceil().max(0.0) as i64 * BLOCK as i64
    }

    /// The moving rate whose cycles are counted from the start.
    pub fn turns(&self, beat: f64) -> Option<&ParamPlan> {
        let reach = self.reach(beat);
        let p = self.params[reach.at((self.def.turns)(&reach)?)].as_ref();
        p.filter(|p| p.moves())
    }

    /// Nanoseconds a sample, moving parameters included.
    pub fn cost(&self, beat: f64, rate: f64, sung: Option<Sung>) -> f64 {
        let mut reach = self.reach(beat);
        reach.sung = sung;
        reach.rate = rate;
        let of = |reach: &Reach| {
            let moving = (0..self.params.len()).filter(|k| reach.moves_at(*k));
            (self.def.cost)(reach) + 4.0 * moving.count() as f64
        };
        let ports: usize = self.inputs.iter().map(Vec::len).sum();
        let mut ns = of(&reach);
        if let Some(sung) = sung.filter(|_| !self.wanders) {
            // What only follows the note moves for a moment in each.
            let short = (STEPS * BLOCK as f64 / (sung.seconds * rate)).min(1.0);
            reach.settled = true;
            ns = ns * short + of(&reach) * (1.0 - short);
        }
        ns + ports as f64
    }

    /// Nanoseconds to make one and the bytes it holds.
    pub fn fixed(&self, beat: f64, rate: f64) -> [f64; 2] {
        let mut reach = self.reach(beat);
        reach.rate = rate;
        [self.def.once, self.def.memory].map(|f| f(&reach))
    }
}

/// An automation lane with its values as they are added up: log2 on a
/// logarithmic parameter.
pub(crate) struct LanePlan {
    pub points: Vec<EnvPoint>,
    pub smooth_ms: f64,
}

/// A note with its pitch.
#[derive(Debug, Clone, Copy)]
pub(crate) struct NotePlan {
    pub start: f64,
    pub length: f64,
    pub midi: i32,
    pub velocity: f64,
    pub accent: f64,
    pub slide: bool,
    pub string: Option<u32>,
    /// Its place in [`Plan::bends`].
    pub bend: Option<usize>,
}

/// A patch that has been checked and is ready to render.
pub struct Plan<'r> {
    pub(crate) instrument: Instrument,
    pub(crate) performance: Performance,
    /// Voice nodes in the order they run.
    pub(crate) voice: Vec<NodePlan<'r>>,
    /// The voice nodes that are heard or read after the voices are summed.
    pub(crate) taps: Vec<usize>,
    /// Shared control nodes in the order they run.
    pub(crate) globals: Vec<NodePlan<'r>>,
    /// Shared audio nodes in the order they run.
    pub(crate) shared: Vec<NodePlan<'r>>,
    pub(crate) out: Src,
    pub(crate) lanes: Vec<LanePlan>,
    pub(crate) notes: Vec<NotePlan>,
    pub(crate) bends: Vec<Vec<EnvPoint>>,
    pub(crate) notices: Vec<String>,
}

struct Named<'a, 'r> {
    node: &'a Node,
    def: &'r ModuleDef,
    path: String,
    shared: bool,
    settings: Vec<Setting>,
    params: Vec<Option<ParamPlan>>,
    inputs: Vec<Vec<(usize, f64)>>,
}

/// Sources while names are being resolved: nodes by their place in one list
/// of both graphs, then the voices (`voice_out`, and after it the buses in
/// the order of their names), then the note's.
const VOICES: usize = 10_000;
const NOTE: usize = 20_000;

impl<'r> Plan<'r> {
    /// Checks a patch against a registry. Every problem found is listed,
    /// with paths under `instrument` and `performance`; with over twice the
    /// nodes, routes, buses or macros allowed, only what is seen before them.
    pub fn new(
        reg: &'r Registry,
        instrument: &Instrument,
        performance: &Performance,
    ) -> Result<Plan<'r>, Rejected> {
        Self::compile(reg, instrument, performance, false)
    }

    pub(crate) fn compile(
        reg: &'r Registry,
        instrument: &Instrument,
        performance: &Performance,
        live: bool,
    ) -> Result<Plan<'r>, Rejected> {
        let mut is = Issues::default();
        let (ins, perf) = (instrument, performance);
        check_head(&mut is, ins);
        let (notes, bends) = check_performance(&mut is, ins, perf, live);
        // Connecting far too many would take long, only to refuse them.
        if ins.lists().iter().any(|&(_, n, most)| n > 2 * most) {
            std::mem::take(&mut is).finish()?;
        }

        let mut nodes = Vec::new();
        for (list, name, shared) in [
            (&ins.voice_nodes, "voice_nodes", false),
            (&ins.shared_nodes, "shared_nodes", true),
        ] {
            for (i, n) in list.iter().enumerate() {
                let path = format!("instrument.{name}[{i}]");
                if let Some(x) = read_node(&mut is, reg, n, path, shared, &nodes) {
                    nodes.push(x);
                }
            }
        }
        // A node that could not be read would make every reference to it a
        // second, misleading error.
        if nodes.len() < ins.voice_nodes.len() + ins.shared_nodes.len() {
            is.finish()?;
            unreachable!("a node that could not be read has its issue");
        }

        connect(&mut is, &ins.voice_buses, &mut nodes);
        let lanes = targets(&mut is, reg, ins, perf, &mut nodes, live);
        std::mem::take(&mut is).finish()?;

        let order = order(&nodes).map_err(|at| {
            let ids: Vec<&str> = at.iter().map(|&i| nodes[i].node.id.as_str()).collect();
            Rejected::one(
                nodes[at[0]].path.clone(),
                format!(
                    "the nodes {} form a loop: a graph runs one way; feedback is a parameter of a module (delay, osc, ladder)",
                    ids.join(" -> ")
                ),
            )
        })?;

        let mut plan = Plan {
            instrument: ins.clone(),
            performance: perf.clone(),
            voice: Vec::new(),
            taps: Vec::new(),
            globals: Vec::new(),
            shared: Vec::new(),
            out: Src::Voices(0),
            lanes,
            notes,
            bends,
            notices: Vec::new(),
        };
        plan.place(&mut is, nodes, &order, live);
        std::mem::take(&mut is).finish()?;
        let overridden = plan.overridden();
        plan.notices.extend(overridden);
        let uncovered = plan.uncovered();
        plan.notices.extend(uncovered);
        Ok(plan)
    }

    /// Puts the nodes in their graphs in running order and works out the
    /// channels.
    fn place(&mut self, is: &mut Issues, nodes: Vec<Named<'_, 'r>>, order: &[usize], live: bool) {
        let beat = self.beat();
        let bends = live || !self.bends.is_empty() || self.notes.iter().any(|n| n.string.is_some());
        let keys = if self.notes.is_empty() {
            (12.0, 119.0)
        } else {
            span(self.notes.iter().map(|n| f64::from(n.midi)))
        };
        let bent = if live {
            (-2.0, 2.0)
        } else {
            span(self.bends.iter().flatten().map(|p| p.value).chain([0.0]))
        };
        let bent = ((bent.0 / 12.0).exp2(), (bent.1 / 12.0).exp2());
        let hz = (midi_hz(keys.0) * bent.0, midi_hz(keys.1) * bent.1);
        let wanders = self.instrument.voice.glide_ms > 0.0 || self.ties();
        let find = |id: &str| nodes.iter().position(|n| n.node.id == id);
        let buses = &self.instrument.voice_buses;
        let mut outputs = vec![("instrument.voice_out".into(), &self.instrument.voice_out)];
        outputs.extend(
            buses
                .iter()
                .map(|(name, id)| (format!("instrument.voice_buses.{name}"), id)),
        );
        // The node of each output of the voice.
        let mut ends = Vec::with_capacity(outputs.len());
        for (path, id) in outputs {
            match find(id) {
                Some(i) if !nodes[i].shared && nodes[i].def.output == Signal::Audio => ends.push(i),
                _ => {
                    let ids: Vec<&str> = nodes
                        .iter()
                        .filter(|n| !n.shared && n.def.output == Signal::Audio)
                        .map(|n| n.node.id.as_str())
                        .collect();
                    is.allowed(
                        path,
                        format!("\"{id}\" is not an audio node of voice_nodes"),
                        ids.join(", "),
                    );
                }
            }
        }
        let out = if self.instrument.out == "voices" {
            None
        } else {
            find(&self.instrument.out)
        };
        if self.instrument.out != "voices"
            && !out.is_some_and(|i| nodes[i].shared && nodes[i].def.output == Signal::Audio)
        {
            let mut ids = vec!["voices"];
            ids.extend(
                nodes
                    .iter()
                    .filter(|n| n.shared && n.def.output == Signal::Audio)
                    .map(|n| n.node.id.as_str()),
            );
            is.allowed(
                "instrument.out",
                if self.instrument.out.starts_with("voices.") {
                    format!(
                        "\"{}\" reaches the output through a shared node that reads it",
                        self.instrument.out
                    )
                } else {
                    format!(
                        "\"{}\" is not an audio node of shared_nodes",
                        self.instrument.out
                    )
                },
                ids.join(", "),
            );
        }
        if !is.0.is_empty() {
            return;
        }

        // What the outputs do not reach is a mistake worth a word.
        let mut used = vec![false; nodes.len()];
        let mut read = vec![false; ends.len()];
        // Without buses the voice has one output, heard or not.
        read[0] = out.is_none() || buses.is_empty();
        let mut todo: Vec<usize> = out.into_iter().collect();
        todo.extend(read[0].then_some(ends[0]));
        while let Some(i) = todo.pop() {
            if std::mem::replace(&mut used[i], true) {
                continue;
            }
            for s in sources(&nodes[i]).filter(|&s| s < NOTE) {
                if s < VOICES {
                    todo.push(s);
                } else {
                    read[s - VOICES] = true;
                    todo.push(ends[s - VOICES]);
                }
            }
        }
        for (name, _) in buses.keys().zip(&read[1..]).filter(|(_, read)| !**read) {
            self.notices.push(format!(
                "instrument.voice_buses.{name}: nothing on the way to the output reads voices.{name}, so it is left out"
            ));
        }
        for (n, used) in nodes.iter().zip(&used) {
            if !used {
                self.notices.push(format!(
                    "{}: \"{}\" is not heard: nothing on the way to the output reads it",
                    n.path, n.node.id
                ));
            }
        }

        // The place of each node in its graph.
        let mut at = vec![0; nodes.len()];
        let (mut nv, mut ng, mut ns) = (0, 0, 0);
        for &i in order {
            let n = &nodes[i];
            let c = if !n.shared {
                &mut nv
            } else if n.def.output == Signal::Control {
                &mut ng
            } else {
                &mut ns
            };
            at[i] = *c;
            *c += 1;
        }
        // An output that is not read holds up no voice; two of one node are one.
        let mut tap = vec![usize::MAX; ends.len()];
        for (k, &i) in ends.iter().enumerate().filter(|(k, _)| read[*k]) {
            let place = self.taps.iter().position(|&t| t == at[i]);
            tap[k] = place.unwrap_or(self.taps.len());
            if place.is_none() {
                self.taps.push(at[i]);
            }
        }
        let src = |s: usize, of: &Named| -> Src {
            if s >= NOTE {
                Src::Note(s - NOTE)
            } else if s >= VOICES {
                Src::Voices(tap[s - VOICES])
            } else if nodes[s].shared
                && nodes[s].def.output == Signal::Control
                && !(of.shared && of.def.output == Signal::Control)
            {
                Src::Global(at[s])
            } else {
                Src::Node(at[s])
            }
        };
        let mut channels = vec![1usize; nodes.len()];
        // The voices' channels are known once the voice graph has been laid.
        let mut in_order: Vec<usize> = order.to_vec();
        in_order.sort_by_key(|&i| nodes[i].shared);
        for &i in &in_order {
            let n = &nodes[i];
            let in_channels: Vec<usize> = n
                .inputs
                .iter()
                .map(|p| {
                    p.iter()
                        .map(|&(s, _)| match s {
                            s if s < VOICES => channels[s],
                            s if s < NOTE => channels[ends[s - VOICES]],
                            _ => 1,
                        })
                        .max()
                        .unwrap_or(0)
                })
                .collect();
            for ((p, c), def) in n.inputs.iter().zip(&in_channels).zip(&n.def.inputs) {
                if def.mono && *c > 1 && !p.is_empty() {
                    is.allowed(
                        format!("{}.inputs.{}", n.path, def.id),
                        "this input is mono and its source is stereo",
                        "a mono source, or a mono node in between",
                    );
                }
            }
            for (def, p) in n.def.params.iter().zip(&n.params) {
                for m in p.iter().flat_map(|p| &p.mods) {
                    let Src::Node(k) = m.from else { continue };
                    if channels[k] > 1 {
                        let (from, to) = (&nodes[k].node.id, format!("{}.{}", n.node.id, def.id));
                        let routes = &self.instrument.modulation;
                        let i = routes.iter().position(|r| r.from == *from && r.to == to);
                        is.allowed(
                            format!("instrument.modulation[{}].from", i.unwrap_or(0)),
                            format!("\"{from}\" is stereo, and a modulation is mono"),
                            "a mono source, or a to_mono in between",
                        );
                    }
                }
            }
            let bounds: Vec<(f64, f64)> = n
                .params
                .iter()
                .map(|p| p.as_ref().map_or((0.0, 0.0), |p| self.bounds(p)))
                .collect();
            let mut settings = n.settings.clone();
            for (s, p) in settings.iter_mut().zip(&n.params) {
                if let (Setting::Number(x), Some(p)) = (s, p) {
                    if let Base::Still(v) = p.base {
                        *x = if p.log { v.exp2() } else { v };
                    }
                }
            }
            let mut params = n.params.clone();
            for p in params.iter_mut().flatten() {
                let fix = |s: Src| match s {
                    Src::Node(k) => src(k, n),
                    other => other,
                };
                for m in &mut p.mods {
                    m.from = fix(m.from);
                    m.via = m.via.map(fix);
                }
            }
            let moving = params
                .iter()
                .map(|p| p.as_ref().is_some_and(ParamPlan::moves))
                .collect();
            let audio = params
                .iter()
                .map(|p| p.as_ref().is_some_and(|p| p.audio))
                .collect();
            let mut plan = NodePlan {
                id: n.node.id.clone(),
                def: n.def,
                settings,
                bounds,
                params,
                inputs: n
                    .inputs
                    .iter()
                    .map(|p| p.iter().map(|&(s, g)| (src(s, n), g)).collect())
                    .collect(),
                in_channels,
                channels: 1,
                moving,
                audio,
                bends,
                hz,
                bent,
                wanders,
                lives: Lives::default(),
            };
            if n.def.output == Signal::Audio {
                plan.channels = (n.def.channels)(&plan.reach(beat)).clamp(1, 2);
            }
            channels[i] = plan.channels;
            if !n.shared {
                self.voice.push(plan);
            } else if n.def.output == Signal::Control {
                self.globals.push(plan);
            } else {
                self.shared.push(plan);
            }
        }
        self.out = match out {
            Some(i) => Src::Node(at[i]),
            None => Src::Voices(tap[0]),
        };
    }

    /// The lowest and highest value a parameter can reach.
    fn bounds(&self, p: &ParamPlan) -> (f64, f64) {
        let (mut lo, mut hi) = match p.base {
            Base::Still(v) => (v, v),
            Base::Lane(l) => span(self.lanes[l].points.iter().map(|x| x.value)),
            Base::Macro(l, m) => {
                let (a, b) = span(self.lanes[l].points.iter().map(|x| x.value));
                span([m.at(a, p.log), m.at(b, p.log)].into_iter())
            }
        };
        for m in &p.mods {
            // Controls stay within -1 to 1, audio about so, the key within
            // five octaves.
            let reach = m.amount.abs() * if m.from == Src::Note(2) { 5.0 } else { 1.0 };
            lo -= reach;
            hi += reach;
        }
        let out = |x: f64| (if p.log { x.exp2() } else { x }).clamp(p.min, p.max);
        (out(lo), out(hi))
    }

    /// The notes that no zone of a sampler takes.
    fn uncovered(&self) -> Vec<String> {
        let mut out = Vec::new();
        for n in &self.voice {
            for s in &n.settings {
                let Setting::Zones(z) = s else { continue };
                let silent = |k: &&NotePlan| !z.iter().any(|z| z.zone.takes(k.midi, k.velocity));
                let lost: Vec<&NotePlan> = self.notes.iter().filter(silent).collect();
                if let Some(k) = lost.first() {
                    out.push(format!(
                        "{}: no zone takes {} of {} notes, the first {} at velocity {}: they are silent here",
                        n.id,
                        lost.len(),
                        self.notes.len(),
                        String::from(NoteName(k.midi)),
                        k.velocity
                    ));
                }
            }
        }
        out
    }

    /// Seconds of one beat.
    pub(crate) fn beat(&self) -> f64 {
        60.0 / self.performance.bpm
    }

    /// The patch with every default written out: what will be played. A
    /// default that something else replaces is left out.
    pub fn normalized(&self) -> (Value, Value) {
        let mut ins = self.instrument.clone();
        let filled: BTreeMap<&str, &NodePlan> = self
            .voice
            .iter()
            .chain(&self.globals)
            .chain(&self.shared)
            .map(|n| (n.id.as_str(), n))
            .collect();
        for n in ins.voice_nodes.iter_mut().chain(&mut ins.shared_nodes) {
            if let Some(p) = filled.get(n.id.as_str()) {
                n.version = Some(p.def.version);
                let mut all = Map::new();
                for d in &p.def.params {
                    if let Some(v) = n.params.get(d.id) {
                        all.insert(d.id.into(), v.clone());
                    } else if self.param_over(&n.id, d.id).is_none() {
                        all.insert(d.id.into(), default_of(&d.holds));
                    }
                }
                n.params = all;
            }
        }
        let mut perf = self.performance.clone();
        perf.looped = Some(perf.is_loop());
        for m in &ins.macros {
            if self.macro_over(&m.name).is_some() {
                continue;
            }
            perf.macros.entry(m.name.clone()).or_insert(m.default);
        }
        (json!(ins), json!(perf))
    }

    /// What is worth knowing though it is not wrong.
    pub fn notices(&self) -> &[String] {
        &self.notices
    }

    /// The instrument as it was given.
    pub fn instrument(&self) -> &Instrument {
        &self.instrument
    }

    /// The performance as it was given.
    pub fn performance(&self) -> &Performance {
        &self.performance
    }

    /// How long a voice sounds when its note is held for `held` seconds;
    /// infinite when nothing ends it.
    pub(crate) fn voice_life(&self, held: f64, midi: i32) -> f64 {
        let life = self.life(held, midi, true);
        if life.is_finite() {
            life
        } else {
            self.life(held, midi, false).max(held)
        }
    }

    /// Whether a tied note excites some node of the voice anew.
    pub(crate) fn tied_strikes(&self) -> bool {
        let beat = self.beat();
        self.voice
            .iter()
            .any(|n| (n.def.tied_strikes)(&n.reach(beat)))
    }

    /// Whether a note can be tied to the one before.
    pub(crate) fn ties(&self) -> bool {
        let voice = &self.instrument.voice;
        let mono = voice.mode == crate::patch::VoiceMode::Mono;
        let slides = |n: &NotePlan| n.slide && (mono || n.string.is_some());
        (mono && voice.legato) || self.notes.iter().any(slides)
    }

    /// The heard outputs that nothing ends.
    pub(crate) fn endless(&self) -> Vec<&str> {
        let keys: BTreeSet<i32> = self.notes.iter().map(|n| n.midi).collect();
        let ends: Vec<Vec<f64>> = keys.iter().map(|k| self.ends(1.0, *k, false)).collect();
        let endless = |k: &&usize| ends.iter().any(|e| e[**k].is_infinite());
        let endless = self.taps.iter().filter(endless);
        endless.map(|&k| self.voice[k].id.as_str()).collect()
    }

    /// The same as `voice_life`, with or without what goes on by itself after
    /// its input. The output that sounds longest counts.
    fn life(&self, held: f64, midi: i32, sings: bool) -> f64 {
        let ends = self.ends(held, midi, sings);
        self.taps.iter().map(|&k| ends[k]).fold(0.0, f64::max)
    }

    /// When each voice node has gone silent.
    fn ends(&self, held: f64, midi: i32, sings: bool) -> Vec<f64> {
        let beat = self.beat();
        let mut ends = Vec::with_capacity(self.voice.len());
        for n in &self.voice {
            let mut reach = n.reach(beat);
            reach.note_hz = midi_hz(f64::from(midi));
            // Else any key can have started the voice.
            if !n.wanders {
                reach.key = Some(midi);
                reach.hz = (reach.note_hz * n.bent.0, reach.note_hz * n.bent.1);
            }
            let of = |s: &Src| match *s {
                Src::Node(k) => ends[k],
                Src::Note(4) => held,
                _ => f64::INFINITY,
            };
            let inputs = |signal: Signal, port: Option<&str>| {
                n.inputs
                    .iter()
                    .zip(&n.def.inputs)
                    .filter(|(_, d)| d.signal == signal && port.is_none_or(|p| p == d.id))
                    .flat_map(|(p, _)| p)
                    .map(|(s, _)| of(s))
                    .reduce(f64::max)
            };
            let e = match n.def.ends {
                Ends::Never => f64::INFINITY,
                Ends::At(f) => f(&reach, held),
                Ends::After(f) => {
                    let ring = Some(f(&reach)).filter(|r| sings || r.is_finite());
                    inputs(Signal::Audio, None).unwrap_or(0.0) + ring.unwrap_or(0.0)
                }
                Ends::With(port) => inputs(Signal::Audio, None)
                    .unwrap_or(0.0)
                    .min(inputs(Signal::Control, Some(port)).unwrap_or(f64::INFINITY)),
            };
            ends.push(e);
        }
        ends
    }
}

pub(crate) fn span(x: impl Iterator<Item = f64>) -> (f64, f64) {
    x.fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), x| {
        (a.min(x), b.max(x))
    })
}

fn default_of(h: &Holds) -> Value {
    match h {
        Holds::Number { default, .. } => json!(default),
        Holds::Choice { default, .. } => json!(default),
        Holds::Switch { default } => json!(default),
        Holds::Points { default, .. } => default
            .iter()
            .map(|(a, v)| json!({"at": a, "value": v}))
            .collect(),
        Holds::Partials | Holds::Tables | Holds::Frames | Holds::Zones => json!([]),
    }
}

fn check_head(is: &mut Issues, ins: &Instrument) {
    if ins.format == 0 || ins.format > crate::patch::FORMAT {
        is.allowed(
            "instrument.format",
            format!("format {} is not known here", ins.format),
            "1",
        );
    }
    if ins.name.chars().count() > limits::NAME {
        is.allowed("instrument.name", "the name is too long", "64 characters");
    }
    if ins.voice.polyphony == 0 || ins.voice.polyphony > limits::POLYPHONY {
        is.allowed(
            "instrument.voice.polyphony",
            format!("{} is out of range", ins.voice.polyphony),
            format!("1 to {}", limits::POLYPHONY),
        );
    }
    is.range("instrument.voice.glide_ms", ins.voice.glide_ms, 0.0, 5000.0);
    if ![1, 2, 4].contains(&ins.oversample) {
        is.allowed(
            "instrument.oversample",
            format!("{} is not a factor", ins.oversample),
            "1, 2, 4",
        );
    }
    for (path, n, most) in ins.lists() {
        too_many(is, &format!("instrument.{path}"), n, most);
    }
    for name in ins.voice_buses.keys().filter(|n| !valid_id(n)) {
        is.allowed(
            format!("instrument.voice_buses.{name}"),
            format!("\"{name}\" cannot name a bus"),
            "lower-case letters, digits and _, starting with a letter",
        );
    }
    if ins.voice_nodes.is_empty() {
        is.add("instrument.voice_nodes", "a voice needs at least one node");
    }
}

impl Instrument {
    /// Its lists: the name, how many are in it and the most there may be.
    fn lists(&self) -> [(&'static str, usize, usize); 5] {
        [
            ("voice_nodes", self.voice_nodes.len(), limits::VOICE_NODES),
            (
                "shared_nodes",
                self.shared_nodes.len(),
                limits::SHARED_NODES,
            ),
            ("voice_buses", self.voice_buses.len(), limits::VOICE_BUSES),
            ("modulation", self.modulation.len(), limits::MODULATIONS),
            ("macros", self.macros.len(), limits::MACROS),
        ]
    }
}

fn too_many(is: &mut Issues, path: &str, n: usize, most: usize) {
    if n > most {
        is.allowed(path, format!("{n} is too many"), format!("at most {most}"));
    }
}

fn check_performance(
    is: &mut Issues,
    ins: &Instrument,
    p: &Performance,
    live: bool,
) -> (Vec<NotePlan>, Vec<Vec<EnvPoint>>) {
    let poly = ins.voice.mode == crate::patch::VoiceMode::Poly;
    match (p.bars, p.beats) {
        (Some(_), Some(_)) | (None, None) => {
            is.add("performance.bars", "give exactly one of bars and beats");
        }
        (Some(b), None) if b == 0 || b > limits::BARS => is.allowed(
            "performance.bars",
            format!("{b} is out of range"),
            format!("1 to {}", limits::BARS),
        ),
        (None, Some(b)) if b == 0 || b > limits::BEATS => is.allowed(
            "performance.beats",
            format!("{b} is out of range"),
            format!("1 to {}", limits::BEATS),
        ),
        _ => {}
    }
    let bpm_ok = is.range("performance.bpm", p.bpm, limits::BPM.0, limits::BPM.1);
    is.range(
        "performance.gain_db",
        p.gain_db,
        limits::GAIN_DB.0,
        limits::GAIN_DB.1,
    );
    if bpm_ok && p.seconds() > limits::SECONDS {
        is.allowed(
            if p.bars.is_some() {
                "performance.bars"
            } else {
                "performance.beats"
            },
            format!("{:.1} s is too long at {} BPM", p.seconds(), p.bpm),
            format!("at most {} s", limits::SECONDS),
        );
    }
    let total = f64::from(p.total_beats());
    too_many(is, "performance.notes", p.notes.len(), limits::NOTES);
    too_many(
        is,
        "performance.triggers",
        p.triggers.len(),
        limits::TRIGGERS,
    );
    too_many(
        is,
        "performance.automation",
        p.automation.len(),
        limits::LANES,
    );
    for (i, t) in p.triggers.iter().enumerate().take(limits::TRIGGERS) {
        if !(t.is_finite() && (0.0..total).contains(t)) {
            is.allowed(
                format!("performance.triggers[{i}]"),
                format!("{t} is outside the performance"),
                format!("0 to below {total}"),
            );
        }
    }
    let mut out: Vec<NotePlan> = Vec::new();
    let mut bends: Vec<Vec<EnvPoint>> = Vec::new();
    for (i, n) in p.notes.iter().enumerate().take(limits::NOTES) {
        let at = |f: &str| format!("performance.notes[{i}].{f}");
        let beat_ok = n.beat.is_finite()
            && n.beat >= 0.0
            && if p.bars.is_some() {
                n.beat < 4.0
            } else {
                n.beat < total
            };
        if !beat_ok {
            let most = if p.bars.is_some() { 4.0 } else { total };
            is.allowed(
                at("beat"),
                format!("{} is out of range", n.beat),
                format!("0 to below {most}"),
            );
            continue;
        }
        let start = f64::from(n.bar) * 4.0 + n.beat;
        if start >= total {
            is.allowed(
                at("bar"),
                "the note starts after the end",
                format!("a start below beat {total}"),
            );
            continue;
        }
        if !(n.length_beats.is_finite() && n.length_beats > 0.0) {
            is.allowed(
                at("length_beats"),
                format!("{} is not a length", n.length_beats),
                "above 0",
            );
            continue;
        }
        if start + n.length_beats > total + 1e-9 {
            is.allowed(
                at("length_beats"),
                "the note is held past the end",
                format!("at most {}", total - start),
            );
        }
        if !(n.velocity > 0.0 && n.velocity <= 1.0) {
            is.allowed(
                at("velocity"),
                format!("{} is out of range", n.velocity),
                "above 0 to 1",
            );
        }
        is.range(at("accent"), n.accent, 0.0, 1.0);
        if n.slide && poly && n.string.is_none() {
            is.allowed(
                at("slide"),
                "a poly voice cannot slide",
                "voice.mode \"mono\", or a string for this note and the one before",
            );
        }
        if let Some(s) = n.string {
            if !(1..=limits::STRINGS).contains(&s) {
                is.allowed(
                    at("string"),
                    format!("{s} is out of range"),
                    format!("1 to {}", limits::STRINGS),
                );
            }
            if !poly {
                is.allowed(
                    at("string"),
                    "a mono voice is one string",
                    "voice.mode \"poly\"",
                );
            }
            if out.iter().any(|o| o.string == Some(s) && o.start == start) {
                is.add(
                    at("string"),
                    format!("string {s} has another note at this time"),
                );
            }
        }
        let points: Vec<EnvPoint> = (n.bend.iter())
            .map(|p| EnvPoint {
                at: p.beat,
                value: p.value,
                curve: p.curve,
            })
            .collect();
        let mut bent = (0.0, 0.0);
        if !points.is_empty() {
            let before = is.0.len();
            let range = (-limits::BEND, limits::BEND);
            check_points(is, &at("bend"), &points, "beat", (0.0, total), range);
            if is.0.len() == before {
                bent = span(points.iter().map(|p| p.value));
            }
        }
        match pitch(n, p.key.as_ref()) {
            Ok(midi) => {
                let hz = |st: f64| midi_hz(f64::from(midi) + st);
                if hz(bent.0) < 16.0 || hz(bent.1) > 8000.0 {
                    is.add(
                        at("bend"),
                        format!(
                            "{:.1} to {:.1} Hz leaves the range 16 to 8000 Hz",
                            hz(bent.0),
                            hz(bent.1)
                        ),
                    );
                }
                let bend = (!points.is_empty()).then_some(bends.len());
                if bend.is_some() {
                    bends.push(points);
                }
                out.push(NotePlan {
                    start,
                    length: n.length_beats,
                    midi,
                    velocity: n.velocity,
                    accent: n.accent,
                    slide: n.slide,
                    string: n.string,
                    bend,
                })
            }
            Err((f, m)) => is.add(at(f), m),
        }
    }
    if p.notes.is_empty() && !live {
        is.add("performance.notes", "there is no note to play");
    }
    // The order of the list does not change the sound.
    out.sort_by(|a, b| {
        a.start
            .total_cmp(&b.start)
            .then(a.midi.cmp(&b.midi))
            .then(a.length.total_cmp(&b.length))
            .then(a.velocity.total_cmp(&b.velocity))
            .then(a.string.cmp(&b.string))
            .then_with(|| {
                let of = |n: &NotePlan| n.bend.map_or(&[][..], |k| &bends[k][..]);
                let line = |n| of(n).iter().map(|p| (p.at, p.value));
                (line(a).partial_cmp(line(b))).unwrap_or(std::cmp::Ordering::Equal)
            })
    });
    debug_assert!(out.iter().all(|n| midi_hz(f64::from(n.midi)) > 0.0));
    (out, bends)
}

fn read_node<'a, 'r>(
    is: &mut Issues,
    reg: &'r Registry,
    node: &'a Node,
    path: String,
    shared: bool,
    before: &[Named],
) -> Option<Named<'a, 'r>> {
    if !valid_id(&node.id) || ["voices", "note", "macro"].contains(&node.id.as_str()) {
        is.allowed(
            format!("{path}.id"),
            format!("\"{}\" cannot name a node", node.id),
            "lower-case letters, digits and _, starting with a letter; not voices, note or macro",
        );
        return None;
    }
    if before.iter().any(|b| b.node.id == node.id) {
        is.add(
            format!("{path}.id"),
            format!(
                "\"{}\" is taken: ids are unique across both graphs",
                node.id
            ),
        );
        return None;
    }
    let Some(def) = reg.get(&node.kind) else {
        let names = reg.all().iter().map(|d| d.id);
        let hint = closest(&node.kind, names.clone())
            .map_or(String::new(), |c| format!("; did you mean {c}?"));
        is.allowed(
            format!("{path}.type"),
            format!("there is no module \"{}\"{hint}", node.kind),
            names.collect::<Vec<_>>().join(", "),
        );
        return None;
    };
    if (shared && def.scope == Scope::Voice) || (!shared && def.scope == Scope::Shared) {
        is.allowed(
            format!("{path}.type"),
            format!("{} cannot stand here", def.id),
            if shared {
                "voice_nodes"
            } else {
                "shared_nodes"
            },
        );
    }
    if let Some(v) = node.version {
        if v != def.version {
            is.allowed(
                format!("{path}.version"),
                format!("{} version {v} is not here", def.id),
                def.version.to_string(),
            );
        }
    }
    for name in node.params.keys() {
        if !def.params.iter().any(|p| p.id == name) {
            let ids = def.params.iter().map(|p| p.id);
            let hint = closest(name, ids.clone())
                .map_or(String::new(), |c| format!("; did you mean {c}?"));
            is.allowed(
                format!("{path}.params.{name}"),
                format!("{} has no parameter \"{name}\"{hint}", def.id),
                ids.collect::<Vec<_>>().join(", "),
            );
        }
    }
    let mut settings = Vec::new();
    let mut params = Vec::new();
    for p in &def.params {
        let at = format!("{path}.params.{}", p.id);
        let (s, plan) = read_param(is, reg, at, node.params.get(p.id), &p.holds, p.moves);
        settings.push(s);
        params.push(plan);
    }
    Some(Named {
        node,
        def,
        path,
        shared,
        settings,
        params,
        inputs: vec![Vec::new(); def.inputs.len()],
    })
}

fn read_param(
    is: &mut Issues,
    reg: &Registry,
    at: String,
    given: Option<&Value>,
    holds: &Holds,
    moves: Moves,
) -> (Setting, Option<ParamPlan>) {
    match holds {
        Holds::Number {
            min,
            max,
            default,
            unit,
            scale,
            whole,
        } => {
            let mut x = *default;
            if let Some(v) = given {
                let range = format!("{min} to {max} {unit}").trim_end().to_string();
                match v.as_f64() {
                    Some(v) if (*min..=*max).contains(&v) && (!whole || v.fract() == 0.0) => x = v,
                    Some(v) if *whole && v.fract() != 0.0 => {
                        is.allowed(at, format!("{v} is not whole"), range);
                    }
                    Some(v) => is.allowed(at, format!("{v} is out of range"), range),
                    None => is.allowed(at, format!("{v} is not a number"), range),
                }
            }
            let log = *scale == Scale::Log;
            let plan = ParamPlan {
                base: Base::Still(if log { x.log2() } else { x }),
                mods: Vec::new(),
                log,
                min: *min,
                max: *max,
                per_note: moves == Moves::PerNote,
                audio: false,
            };
            (Setting::Number(x), Some(plan))
        }
        Holds::Choice { options, default } => {
            let find = |s: &str| options.iter().position(|o| *o == s);
            let mut x = find(default).unwrap_or(0);
            if let Some(v) = given {
                match v.as_str().and_then(find) {
                    Some(i) => x = i,
                    None => is.allowed(at, format!("{v} is not an option"), options.join(", ")),
                }
            }
            (Setting::Choice(x), None)
        }
        Holds::Switch { default } => {
            let x = given.map_or(Some(*default), Value::as_bool);
            if x.is_none() {
                is.allowed(at, "this is a switch", "true, false");
            }
            (Setting::Switch(x.unwrap_or(*default)), None)
        }
        Holds::Points { min, max, default } => {
            let mut x: Vec<EnvPoint> = default
                .iter()
                .map(|&(at, value)| EnvPoint {
                    at,
                    value,
                    curve: Default::default(),
                })
                .collect();
            if let Some(v) = given {
                match crate::patch::from_value::<Vec<EnvPoint>>(&at, v) {
                    Ok(p) => {
                        check_points(is, &at, &p, "at", (0.0, 1e6), (*min, *max));
                        if !p.is_empty() {
                            x = p;
                        }
                    }
                    Err(e) => is.0.extend(e.issues),
                }
            }
            (Setting::Points(x), None)
        }
        Holds::Partials => {
            let mut x = Vec::new();
            if let Some(v) = given {
                match crate::patch::from_value::<Vec<Partial>>(&at, v) {
                    Ok(p) => {
                        check_partials(is, &at, &p);
                        x = p;
                    }
                    Err(e) => is.0.extend(e.issues),
                }
            }
            (Setting::Partials(x), None)
        }
        Holds::Tables => {
            let mut x = Vec::new();
            if let Some(v) = given {
                match crate::patch::from_value::<Vec<PartialTable>>(&at, v) {
                    Ok(t) => {
                        check_tables(is, &at, &t);
                        x = t;
                    }
                    Err(e) => is.0.extend(e.issues),
                }
            }
            x.sort_by(|a, b| (a.key.cmp(&b.key)).then(a.velocity.total_cmp(&b.velocity)));
            (Setting::Tables(x.into()), None)
        }
        Holds::Frames => {
            let mut x = Vec::new();
            if let Some(v) = given {
                match crate::patch::from_value::<Vec<Frame>>(&at, v) {
                    Ok(f) => {
                        check_frames(is, &at, &f);
                        x = f;
                    }
                    Err(e) => is.0.extend(e.issues),
                }
            }
            (Setting::Frames(Bank::new(x).into()), None)
        }
        Holds::Zones => {
            let mut x = Vec::new();
            match crate::patch::from_value::<Vec<Zone>>(&at, given.unwrap_or(&json!([]))) {
                Ok(z) => x = place_zones(is, reg, &at, z),
                Err(e) => is.0.extend(e.issues),
            }
            (Setting::Zones(x.into()), None)
        }
    }
}

/// Checks zones and finds their recordings.
fn place_zones(is: &mut Issues, reg: &Registry, at: &str, zones: Vec<Zone>) -> Vec<Placed> {
    if zones.is_empty() || zones.len() > limits::ZONES {
        is.allowed(
            at,
            format!("{} zones", zones.len()),
            format!("1 to {}", limits::ZONES),
        );
        return Vec::new();
    }
    let mut out = Vec::new();
    // A recording that is missing is told once.
    let mut told = BTreeSet::new();
    for (i, zone) in zones.into_iter().enumerate() {
        let at = |field: &str| format!("{at}[{i}].{field}");
        is.range(
            at("tune_cents"),
            zone.tune_cents,
            Zone::TUNE_CENTS.0,
            Zone::TUNE_CENTS.1,
        );
        is.range(
            at("level_db"),
            zone.level_db,
            Zone::LEVEL_DB.0,
            Zone::LEVEL_DB.1,
        );
        if zone.keys.is_some_and(|[a, b]| a > b) {
            is.allowed(
                at("keys"),
                "the first key is above the second",
                "[lowest, highest]",
            );
        }
        let [a, b] = zone.velocity;
        if !(0.0 <= a && a < b && b <= 1.0) {
            is.allowed(
                at("velocity"),
                format!("{a} to {b} is no range"),
                "[above, up to], from 0 to 1, the first below the second",
            );
        }
        if let Some(why) = crate::sample::fault(&zone.sample) {
            is.allowed(
                at("sample"),
                format!(
                    "{:?} cannot name a sample: {why}",
                    zone.sample.chars().take(60).collect::<String>()
                ),
                crate::sample::NAME,
            );
            continue;
        }
        let sample = match reg.samples.find(&zone.sample) {
            Ok(s) => s,
            Err((problem, allowed)) => {
                if told.insert(zone.sample) {
                    is.allowed(at("sample"), problem, allowed);
                }
                continue;
            }
        };
        if let Some(l) = zone.looped {
            let frames = sample.frames();
            if l.start >= l.end || l.end as usize > frames {
                is.allowed(
                    at("loop"),
                    format!("{} to {} is no part of {frames} frames", l.start, l.end),
                    format!("0 <= start < end <= {frames}"),
                );
            } else if l.crossfade > l.start.min(l.end - l.start) {
                is.allowed(
                    at("loop.crossfade"),
                    format!("{} frames are not there to fade", l.crossfade),
                    format!("0 to {}", l.start.min(l.end - l.start)),
                );
            }
        }
        out.push(Placed { zone, sample });
    }
    out
}

fn check_partials(is: &mut Issues, at: &str, p: &[Partial]) {
    if p.len() > limits::PARTIALS {
        is.allowed(
            at,
            format!("{} partials", p.len()),
            format!("up to {}", limits::PARTIALS),
        );
        return;
    }
    for (i, x) in p.iter().enumerate() {
        let decays = [
            x.decay_s.map(|t| ("decay_s", t, Partial::DECAY_S)),
            x.slow_s.map(|t| ("slow_s", t, Partial::DECAY_S)),
            x.slow_db.map(|db| ("slow_db", db, Partial::SLOW_DB)),
        ];
        for (field, v, (min, max)) in [
            ("ratio", x.ratio, Partial::RATIO),
            ("level_db", x.level_db, Partial::LEVEL_DB),
        ]
        .into_iter()
        .chain(decays.into_iter().flatten())
        {
            is.range(format!("{at}[{i}].{field}"), v, min, max);
        }
        let (missing, given) = match (x.slow_s, x.slow_db) {
            (None, Some(_)) => ("slow_s", "slow_db"),
            (Some(_), None) => ("slow_db", "slow_s"),
            _ => continue,
        };
        is.allowed(
            format!("{at}[{i}].{missing}"),
            format!("`{given}` is given without it"),
            "both, or neither",
        );
    }
}

fn check_tables(is: &mut Issues, at: &str, tables: &[PartialTable]) {
    if tables.len() > limits::TABLES {
        is.allowed(
            at,
            format!("{} tables", tables.len()),
            format!("up to {}", limits::TABLES),
        );
        return;
    }
    let mut taken = BTreeMap::new();
    for (i, t) in tables.iter().enumerate() {
        let at = |field: &str| format!("{at}[{i}].{field}");
        is.range(at("velocity"), t.velocity, 0.0, 1.0);
        // -0 is 0.
        let place = (t.key, (t.velocity + 0.0).to_bits());
        if let Some(first) = taken.insert(place, i) {
            is.allowed(
                at("key"),
                format!("tables[{first}] has this key and velocity too"),
                "one table for each key and velocity",
            );
        }
        let n = t.level_db.len();
        if n == 0 || n > limits::PARTIALS {
            is.allowed(
                at("level_db"),
                format!("{n} partials"),
                format!("1 to {}", limits::PARTIALS),
            );
            continue;
        }
        for ((field, x, (min, max)), (_, first, _)) in
            t.columns().into_iter().zip(tables[0].columns())
        {
            if x.is_empty() != first.is_empty() {
                is.allowed(
                    at(field),
                    "some tables have it and some have not",
                    "in every table, or in none",
                );
            } else if !x.is_empty() && x.len() != n {
                is.allowed(
                    at(field),
                    format!("{} numbers for {n} partials", x.len()),
                    "as many as in `level_db`",
                );
            } else {
                for (k, v) in x.iter().enumerate() {
                    is.range(at(&format!("{field}[{k}]")), *v, min, max);
                }
            }
        }
        let (missing, given) = match (t.slow_s.is_empty(), t.slow_db.is_empty()) {
            (true, false) => ("slow_s", "slow_db"),
            (false, true) => ("slow_db", "slow_s"),
            _ => continue,
        };
        is.allowed(
            at(missing),
            format!("`{given}` is given without it"),
            "both, or neither",
        );
    }
}

fn check_frames(is: &mut Issues, at: &str, frames: &[Frame]) {
    if frames.len() > limits::FRAMES {
        is.allowed(
            at,
            format!("{} frames", frames.len()),
            format!("up to {}", limits::FRAMES),
        );
        return;
    }
    let mut last = None;
    for (i, f) in frames.iter().enumerate() {
        let at = |field: &str| format!("{at}[{i}].{field}");
        if f.position.is_some() != frames[0].position.is_some() {
            is.allowed(
                at("position"),
                "some frames have it and some have not",
                "in every frame, or in none",
            );
        } else if let Some(x) = f.position {
            let (min, max) = Frame::POSITION;
            if is.range(at("position"), x, min, max) && last.is_some_and(|last| x <= last) {
                is.allowed(
                    at("position"),
                    format!("{x} is not above that of the frame before"),
                    "frames in the order of their positions",
                );
            }
            last = Some(x);
        }
        let most = limits::FRAME_LIST;
        let (levels, points) = (f.level_db.len(), f.points.len());
        for (field, count) in [("level_db", levels), ("points", points)] {
            if count > most {
                is.allowed(
                    at(field),
                    format!("{count} of them"),
                    format!("up to {most}"),
                );
            }
        }
        if levels > most || points > most {
            continue;
        }
        let (min, max) = Frame::LEVEL_DB;
        for (k, x) in f.level_db.iter().enumerate() {
            is.range(at(&format!("level_db[{k}]")), *x, min, max);
        }
        if !f.partial.is_empty() && f.partial.len() != levels {
            is.allowed(
                at("partial"),
                format!("{} numbers for {levels} levels", f.partial.len()),
                "as many as in `level_db`",
            );
        }
        let mut taken = BTreeSet::new();
        for (k, n) in f.partial.iter().enumerate().take(most) {
            let at = at(&format!("partial[{k}]"));
            let (min, max) = Frame::PARTIAL;
            if is.range(&at, f64::from(*n), min.into(), max.into()) && !taken.insert(n) {
                is.allowed(at, format!("{n} is listed twice"), "each partial once");
            }
        }
        if let Some(x) = f.tilt_db {
            let (min, max) = Frame::TILT_DB;
            is.range(at("tilt_db"), x, min, max);
        }
        check_cycle(is, &at("points"), &f.points);
        let whole = f.tilt_db.is_some() || points > 0;
        if !whole && f.level_db.iter().all(|x| *x <= Frame::LEVEL_DB.0) {
            is.allowed(
                at("").trim_end_matches('.'),
                "the frame has no partial that sounds",
                "a level in `level_db` over -96, `tilt_db`, or `points`",
            );
        }
    }
}

/// Checks the points of one cycle.
fn check_cycle(is: &mut Issues, at: &str, points: &[[f64; 2]]) {
    let mut last = 0.0;
    for (k, [x, y]) in points.iter().enumerate() {
        let (min, max) = Frame::VALUE;
        if !is.range(format!("{at}[{k}][0]"), *x, 0.0, 1.0)
            || !is.range(format!("{at}[{k}][1]"), *y, min, max)
        {
            return;
        }
        if *x < last {
            is.allowed(
                format!("{at}[{k}][0]"),
                format!("{x} comes after {last}"),
                "points in the order of their places",
            );
            return;
        }
        last = *x;
    }
    if !points.is_empty() && crate::bank::flat(points) {
        is.allowed(at, "a flat line is silent", "a line that goes up and down");
    }
}

fn check_points(
    is: &mut Issues,
    at: &str,
    p: &[EnvPoint],
    when: &str,
    time: (f64, f64),
    value: (f64, f64),
) {
    if p.is_empty() || p.len() > limits::POINTS {
        is.allowed(
            at,
            format!("{} points", p.len()),
            format!("1 to {}", limits::POINTS),
        );
        return;
    }
    let mut last = 0.0;
    for (i, x) in p.iter().enumerate() {
        if !is.range(format!("{at}[{i}].{when}"), x.at, time.0, time.1)
            || !is.range(format!("{at}[{i}].value"), x.value, value.0, value.1)
        {
            return;
        }
        if x.at < last {
            is.allowed(
                format!("{at}[{i}].{when}"),
                "the points are not in order",
                format!("{last} or later"),
            );
            return;
        }
        last = x.at;
    }
}

/// A source by name, as seen from a node; the reason when it cannot be read.
fn resolve(
    name: &str,
    nodes: &[Named],
    buses: &BTreeMap<String, String>,
    shared: bool,
    want: Signal,
) -> Result<usize, (String, String)> {
    // The name of a bus that is refused is no advice.
    let offered = || buses.keys().map(String::as_str).filter(|b| valid_id(b));
    let usable = || {
        let mut ids: Vec<String> = nodes
            .iter()
            .filter(|n| {
                n.def.output == want && (n.shared == shared || (!shared && want == Signal::Control))
            })
            .map(|n| n.node.id.clone())
            .collect();
        if want == Signal::Audio && shared {
            ids.push("voices".into());
            ids.extend(offered().map(|b| format!("voices.{b}")));
        }
        if want == Signal::Control && !shared {
            ids.extend(NOTE_SOURCES.iter().map(|s| (*s).to_string()));
        }
        if ids.is_empty() {
            "none yet: add one".to_string()
        } else {
            ids.join(", ")
        }
    };
    if name == "voices" && shared && want == Signal::Audio {
        return Ok(VOICES);
    }
    if let Some(bus) = name.strip_prefix("voices.") {
        let problem = if !shared {
            format!("\"{name}\" is the sum over the voices; only the shared graph reads it")
        } else if want == Signal::Control {
            format!("\"{name}\" is audio, not a control signal")
        } else if let Some(k) = buses.keys().position(|b| b == bus) {
            return Ok(VOICES + 1 + k);
        } else {
            let hint = closest(bus, offered())
                .map_or(String::new(), |c| format!("; did you mean voices.{c}?"));
            format!("there is no bus \"{bus}\" in voice_buses{hint}")
        };
        return Err((problem, usable()));
    }
    if let Some(i) = NOTE_SOURCES.iter().position(|s| *s == name) {
        if shared {
            return Err((
                format!("\"{name}\" belongs to a voice; the shared graph has no note"),
                usable(),
            ));
        }
        if want == Signal::Audio {
            return Err((
                format!("\"{name}\" is a control signal, not audio"),
                usable(),
            ));
        }
        return Ok(NOTE + i);
    }
    let Some(i) = nodes.iter().position(|n| n.node.id == name) else {
        return Err((format!("there is no node \"{name}\""), usable()));
    };
    let n = &nodes[i];
    if n.def.output != want {
        let (is, not) = match want {
            Signal::Audio => ("a control signal", "audio"),
            Signal::Control => ("audio", "a control signal"),
        };
        return Err((format!("\"{name}\" is {is}, not {not}"), usable()));
    }
    if n.shared != shared && !(n.shared && want == Signal::Control) {
        return Err((
            if shared {
                format!("\"{name}\" is in the voice graph; the shared graph reads the sum of the voices as voices, and a node of voice_buses as voices.<bus>")
            } else {
                format!("\"{name}\" is in the shared graph, which runs after the voices")
            },
            usable(),
        ));
    }
    Ok(i)
}

fn connect(is: &mut Issues, buses: &BTreeMap<String, String>, nodes: &mut [Named]) {
    for i in 0..nodes.len() {
        let n = &nodes[i];
        let mut inputs = vec![Vec::new(); n.def.inputs.len()];
        for (port, sources) in &n.node.inputs {
            let at = format!("{}.inputs.{port}", n.path);
            let Some(p) = n.def.inputs.iter().position(|d| d.id == port) else {
                let ids: Vec<&str> = n.def.inputs.iter().map(|d| d.id).collect();
                is.allowed(
                    at,
                    format!("{} has no input \"{port}\"", n.def.id),
                    if ids.is_empty() {
                        "none".into()
                    } else {
                        ids.join(", ")
                    },
                );
                continue;
            };
            too_many(is, &at, sources.0.len(), limits::INPUTS_PER_PORT);
            for (k, s) in sources.0.iter().enumerate().take(limits::INPUTS_PER_PORT) {
                // One source is most often written without a list.
                let at = if sources.0.len() == 1 {
                    at.clone()
                } else {
                    format!("{at}[{k}]")
                };
                is.range(format!("{at}.gain_db"), s.gain_db, -96.0, 24.0);
                match resolve(&s.from, nodes, buses, n.shared, n.def.inputs[p].signal) {
                    Ok(x) => inputs[p].push((x, crate::dsp::db(s.gain_db))),
                    Err((m, a)) => is.allowed(at, m, a),
                }
            }
        }
        for (d, p) in n.def.inputs.iter().zip(&inputs) {
            if d.required && p.is_empty() && !n.node.inputs.contains_key(d.id) {
                is.add(
                    format!("{}.inputs.{}", n.path, d.id),
                    format!("{} needs a source here ({})", n.def.id, d.help),
                );
            }
        }
        nodes[i].inputs = inputs;
    }
}

/// A `node.param` that names a number, as places in the lists.
fn target(
    is: &mut Issues,
    at: &str,
    name: &str,
    nodes: &[Named],
    needs: Option<&str>,
) -> Option<(usize, usize)> {
    let Some((id, param)) = name.split_once('.') else {
        is.allowed(at, format!("\"{name}\" is not a target"), "node.param");
        return None;
    };
    let Some(i) = nodes.iter().position(|n| n.node.id == id) else {
        let ids: Vec<&str> = nodes.iter().map(|n| n.node.id.as_str()).collect();
        is.allowed(at, format!("there is no node \"{id}\""), ids.join(", "));
        return None;
    };
    let def = nodes[i].def;
    let movable = |fixed_too: bool| -> String {
        def.params
            .iter()
            .filter(|p| {
                matches!(p.holds, Holds::Number { .. }) && (fixed_too || p.moves != Moves::Fixed)
            })
            .map(|p| p.id)
            .collect::<Vec<_>>()
            .join(", ")
    };
    let Some(k) = def.params.iter().position(|p| p.id == param) else {
        is.allowed(
            at,
            format!("{} has no parameter \"{param}\"", def.id),
            movable(needs.is_none()),
        );
        return None;
    };
    if !matches!(def.params[k].holds, Holds::Number { .. }) {
        is.allowed(
            at,
            format!("{param} is not a number"),
            movable(needs.is_none()),
        );
        return None;
    }
    if let Some(what) = needs {
        if def.params[k].moves == Moves::Fixed {
            is.allowed(
                at,
                format!("{param} is fixed for the whole render and takes no {what}"),
                movable(false),
            );
            return None;
        }
    }
    Some((i, k))
}

/// Macros, automation and modulation, in that order.
fn targets(
    is: &mut Issues,
    reg: &Registry,
    ins: &Instrument,
    perf: &Performance,
    nodes: &mut [Named],
    live: bool,
) -> Vec<LanePlan> {
    let mut lanes: Vec<LanePlan> = Vec::new();
    let total = f64::from(perf.total_beats());

    for (name, x) in &perf.macros {
        let at = format!("performance.macros.{name}");
        if !ins.macros.iter().any(|m| m.name == *name) {
            let names: Vec<&str> = ins.macros.iter().map(|m| m.name.as_str()).collect();
            let hint = closest(name, names.iter().copied())
                .map_or(String::new(), |c| format!("; did you mean {c}?"));
            is.allowed(
                at,
                format!("the instrument has no macro \"{name}\"{hint}"),
                if names.is_empty() {
                    "none".into()
                } else {
                    names.join(", ")
                },
            );
        } else {
            is.range(at, *x, 0.0, 1.0);
        }
    }

    // Automation of the macros, then the macros.
    let mut seen: Vec<&str> = Vec::new();
    let mut macro_lane: BTreeMap<&str, usize> = BTreeMap::new();
    let lane = |is: &mut Issues, i: usize, log: bool, range: (f64, f64)| -> LanePlan {
        let l = &perf.automation[i];
        let at = format!("performance.automation[{i}]");
        is.range(format!("{at}.smooth_ms"), l.smooth_ms, 0.0, 2000.0);
        let points: Vec<EnvPoint> = l
            .points
            .iter()
            .map(|p| EnvPoint {
                at: p.beat,
                value: p.value,
                curve: p.curve,
            })
            .collect();
        let before = is.0.len();
        check_points(
            is,
            &format!("{at}.points"),
            &points,
            "beat",
            (0.0, total),
            range,
        );
        let points = if is.0.len() == before && log {
            points
                .into_iter()
                .map(|p| EnvPoint {
                    value: p.value.log2(),
                    ..p
                })
                .collect()
        } else {
            points
        };
        LanePlan {
            points,
            smooth_ms: l.smooth_ms,
        }
    };
    for (i, l) in perf.automation.iter().enumerate().take(limits::LANES) {
        let at = format!("performance.automation[{i}].target");
        if seen.contains(&l.target.as_str()) {
            is.add(at, format!("\"{}\" has a lane already", l.target));
            continue;
        }
        seen.push(&l.target);
        if let Some(name) = l.target.strip_prefix("macro.") {
            if !ins.macros.iter().any(|m| m.name == name) {
                let names: Vec<String> = ins
                    .macros
                    .iter()
                    .map(|m| format!("macro.{}", m.name))
                    .collect();
                is.allowed(
                    at,
                    format!("there is no macro \"{name}\""),
                    names.join(", "),
                );
                continue;
            }
            macro_lane.insert(name, lanes.len());
            let x = lane(is, i, false, (0.0, 1.0));
            lanes.push(x);
        }
    }
    let mut mapped: BTreeMap<(usize, usize), &str> = BTreeMap::new();
    for (i, m) in ins.macros.iter().enumerate().take(limits::MACROS) {
        let at = format!("instrument.macros[{i}]");
        if m.name.is_empty() || m.name.len() > limits::NAME || m.name.contains('.') {
            is.allowed(
                format!("{at}.name"),
                "this cannot name a macro",
                "1 to 64 characters, no point",
            );
        }
        if ins.macros[..i].iter().any(|o| o.name == m.name) {
            is.add(format!("{at}.name"), format!("\"{}\" is taken", m.name));
        }
        is.range(format!("{at}.default"), m.default, 0.0, 1.0);
        too_many(is, &format!("{at}.maps"), m.maps.len(), limits::MACRO_MAPS);
        if m.maps.is_empty() {
            is.add(format!("{at}.maps"), "a macro needs a parameter to set");
        }
        if live {
            macro_lane.insert(&m.name, lanes.len());
            lanes.push(LanePlan {
                points: [0.0, 1.0]
                    .map(|value| EnvPoint {
                        at: value,
                        value,
                        curve: Default::default(),
                    })
                    .to_vec(),
                smooth_ms: 5.0,
            });
        }
        let stands = perf.macros.get(&m.name).copied().unwrap_or(m.default);
        for (k, map) in m.maps.iter().enumerate().take(limits::MACRO_MAPS) {
            let at = format!("{at}.maps[{k}]");
            let auto = macro_lane.get(m.name.as_str()).copied();
            let needs = auto
                .filter(|_| !live)
                .map(|_| "automation, which this macro has");
            let Some((n, p)) = target(is, &format!("{at}.to"), &map.to, nodes, needs) else {
                continue;
            };
            if let Some(other) = mapped.insert((n, p), &m.name) {
                is.add(
                    format!("{at}.to"),
                    format!("{} is set by the macro \"{other}\" already", map.to),
                );
            }
            let def = nodes[n].def;
            let fixed = live && def.params[p].moves == Moves::Fixed;
            if fixed
                && (nodes[n].shared
                    || !matches!(
                        (def.id, def.params[p].id),
                        ("osc", "spread") | ("lfo", "fade_in_ms")
                    ))
            {
                is.add(
                    format!("{at}.to"),
                    format!("{} is fixed and cannot follow a live macro", map.to),
                );
                continue;
            }
            let Some(plan) = nodes[n].params[p].as_mut() else {
                continue;
            };
            plan.per_note |= fixed;
            let ok = is.range(format!("{at}.min"), map.min, plan.min, plan.max)
                & is.range(format!("{at}.max"), map.max, plan.min, plan.max)
                & is.range(format!("{at}.curve"), map.curve, 0.1, 10.0);
            if !ok {
                continue;
            }
            let map = MapPlan {
                min: map.min,
                max: map.max,
                curve: map.curve,
            };
            plan.base = match auto {
                Some(l) => Base::Macro(l, map),
                None => {
                    let v = map.at(stands, plan.log);
                    let whole = matches!(
                        nodes[n].def.params[p].holds,
                        Holds::Number { whole: true, .. }
                    );
                    Base::Still(if whole { v.round() } else { v })
                }
            };
        }
    }

    for (i, l) in perf.automation.iter().enumerate().take(limits::LANES) {
        if l.target.starts_with("macro.") {
            continue;
        }
        let at = format!("performance.automation[{i}].target");
        let Some((n, p)) = target(is, &at, &l.target, nodes, Some("automation")) else {
            continue;
        };
        let Some(plan) = nodes[n].params[p].as_mut() else {
            continue;
        };
        plan.base = Base::Lane(lanes.len());
        let (log, range) = (plan.log, (plan.min, plan.max));
        let x = lane(is, i, log, range);
        lanes.push(x);
    }

    for (i, r) in ins.modulation.iter().enumerate().take(limits::MODULATIONS) {
        let at = format!("instrument.modulation[{i}]");
        let Some((n, p)) = target(is, &format!("{at}.to"), &r.to, nodes, Some("modulation")) else {
            continue;
        };
        let place = |s: usize| match s.checked_sub(NOTE) {
            Some(k) => Src::Note(k),
            None => Src::Node(s),
        };
        let read = |is: &mut Issues, field: &str, name: &str| match resolve(
            name,
            nodes,
            &ins.voice_buses,
            nodes[n].shared,
            Signal::Control,
        ) {
            Ok(s) => Some(place(s)),
            Err((m, a)) => {
                is.allowed(format!("{at}.{field}"), m, a);
                None
            }
        };
        let from = match mod_source(reg, &r.from, nodes, &ins.voice_buses, (n, p)) {
            Ok(s) => Some(s),
            Err((m, a)) => {
                is.allowed(format!("{at}.from"), m, a);
                None
            }
        };
        let audio = from.is_some_and(|s| s < VOICES && nodes[s].def.output == Signal::Audio);
        let from = from.map(place);
        let via = match &r.via {
            Some(v) => match read(is, "via", v) {
                Some(v) => Some(Some(v)),
                None => continue,
            },
            None => Some(None),
        };
        let (Some(from), Some(via)) = (from, via) else {
            continue;
        };
        let Some(plan) = nodes[n].params[p].as_mut() else {
            continue;
        };
        let most = if plan.log { 12.0 } else { plan.max - plan.min };
        if is.range(format!("{at}.amount"), r.amount, -most, most) {
            plan.mods.push(ModPlan {
                from,
                via,
                amount: r.amount,
            });
            plan.audio |= audio;
        }
    }
    // The order of the routes does not change the sum.
    let key = |s: &Src| match *s {
        Src::Node(k) => nodes_key(k),
        Src::Note(k) => (1, k),
        Src::Global(k) => (2, k),
        Src::Voices(k) => (3, k),
    };
    let ids: Vec<String> = nodes.iter().map(|n| n.node.id.clone()).collect();
    for p in nodes.iter_mut().flat_map(|n| n.params.iter_mut()).flatten() {
        p.mods.sort_by(|a, b| {
            let name = |s: &Src| match s {
                Src::Node(k) => ids[*k].clone(),
                _ => String::new(),
            };
            name(&a.from)
                .cmp(&name(&b.from))
                .then(key(&a.from).cmp(&key(&b.from)))
                .then(a.amount.total_cmp(&b.amount))
        });
    }
    lanes
}

/// The source of a modulation: a control, or audio of the voice where the
/// parameter takes it.
fn mod_source(
    reg: &Registry,
    name: &str,
    nodes: &[Named],
    buses: &BTreeMap<String, String>,
    (n, p): (usize, usize),
) -> Result<usize, (String, String)> {
    let to = &nodes[n];
    let open = !to.shared && to.def.params[p].audio_rate;
    let (why, controls) = match resolve(name, nodes, buses, to.shared, Signal::Control) {
        Ok(s) => return Ok(s),
        Err(e) => e,
    };
    let audio = |n: &&Named| n.def.output == Signal::Audio;
    if nodes.iter().filter(audio).any(|n| n.node.id == name) {
        if open {
            return resolve(name, nodes, buses, false, Signal::Audio);
        }
        let all = reg.all().iter().filter(|d| d.scope != Scope::Shared);
        let open: Vec<String> = all
            .flat_map(|d| d.params.iter().map(move |p| (d.id, p)))
            .filter(|(_, p)| p.audio_rate)
            .map(|(d, p)| format!("{} of {d}", p.id))
            .collect();
        let why = format!("{why}; in a voice, audio can move {}", open.join(", "));
        return Err((why, controls));
    }
    let mut allowed = vec![controls];
    if open {
        let of_voice = nodes.iter().filter(audio).filter(|n| !n.shared);
        allowed.extend(
            of_voice
                .map(|n| n.node.id.clone())
                .filter(|id| *id != to.node.id),
        );
    }
    Err((why, allowed.join(", ")))
}

fn nodes_key(_: usize) -> (usize, usize) {
    (0, 0)
}

/// Every node a node reads, before the graphs are laid out.
fn sources<'a>(n: &'a Named<'_, '_>) -> impl Iterator<Item = usize> + 'a {
    let ports = n.inputs.iter().flatten().map(|&(s, _)| s);
    let mods = n
        .params
        .iter()
        .flatten()
        .flat_map(|p| &p.mods)
        .flat_map(|m| [Some(m.from), m.via])
        .filter_map(|s| match s {
            Some(Src::Node(k)) => Some(k),
            _ => None,
        });
    ports.chain(mods)
}

/// A running order: a node after all it reads, otherwise by id, so that the
/// order of the list does not matter. The nodes of a loop when there is one.
fn order(nodes: &[Named]) -> Result<Vec<usize>, Vec<usize>> {
    let deps: Vec<Vec<usize>> = nodes
        .iter()
        .map(|n| sources(n).filter(|&s| s < VOICES).collect())
        .collect();
    let mut left: Vec<usize> = (0..nodes.len()).collect();
    left.sort_by(|&a, &b| nodes[a].node.id.cmp(&nodes[b].node.id));
    let mut done = vec![false; nodes.len()];
    let mut out = Vec::new();
    while !left.is_empty() {
        match left.iter().position(|&i| deps[i].iter().all(|&d| done[d])) {
            Some(k) => {
                let i = left.remove(k);
                done[i] = true;
                out.push(i);
            }
            None => {
                // Follow unfinished sources until one comes round.
                let mut trail = vec![left[0]];
                loop {
                    let i = *trail.last().expect("a node");
                    let next = *deps[i]
                        .iter()
                        .find(|&&d| !done[d])
                        .expect("an unfinished source");
                    if let Some(k) = trail.iter().position(|&t| t == next) {
                        let mut ring = trail.split_off(k);
                        ring.reverse();
                        return Err(ring);
                    }
                    trail.push(next);
                }
            }
        }
    }
    Ok(out)
}

#[test]
fn live_pitch_bounds_allow_a_wheel_at_either_end() {
    let patch = crate::presets::get("acid").unwrap().patch().unwrap();
    let mut perf = patch.performance;
    perf.notes.clear();
    let registry = crate::Registry::standard();
    let plan = Plan::compile(&registry, &patch.instrument, &perf, true).unwrap();
    let reach = plan.voice[0].reach(plan.beat());
    assert!(reach.bends);
    assert!((reach.hz.0 - midi_hz(10.)).abs() < 1e-8);
    assert!((reach.hz.1 - midi_hz(121.)).abs() < 1e-8);
}
