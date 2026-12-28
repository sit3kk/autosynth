//! Live input to the same graphs as a render. A host hears the previous
//! block while this one fills. Note events and pitch bends can split voice work.

use super::*;
use crate::patch::{Glide, Voice, VoiceMode};
use crate::registry::Ends;
use crate::schedule::{GATE_FADE_SECONDS, LONGEST_RELEASE, STEAL_SECONDS};
use crate::variant::Patch;
use crate::Registry;

#[allow(unsafe_code)]
mod flush;

struct Knob {
    name: String,
    now: f64,
    target: f64,
    left: usize,
}

struct Clock {
    key: u64,
    speed: Option<ParamPlan>,
    phase: f64,
    step: f64,
}

struct Player {
    graph: Graph,
    envelope: Option<usize>,
    steady: u8,
    note: NoteNow,
    random: f64,
    age: i64,
    left: i64,
    fade: i64,
    from: f64,
    since: f64,
    glide: f64,
    bend: f64,
    recover: i64,
    weight: f64,
    last: Vec<[f64; 2]>,
}

impl Player {
    fn new(graph: Graph, taps: usize, envelope: Option<usize>) -> Self {
        Self {
            graph,
            envelope,
            steady: 0,
            note: held(),
            random: 0.0,
            age: 0,
            left: 0,
            fade: 1,
            from: 0.0,
            since: 1.0,
            glide: 1.0,
            bend: 0.0,
            recover: 0,
            weight: 1.0,
            last: vec![[0.0; 2]; taps],
        }
    }

    fn pitch(&self) -> f64 {
        self.from + (f64::from(self.note.midi) - self.from) * (self.since / self.glide).min(1.0)
    }

    fn run(
        &mut self,
        frame: i64,
        offset: usize,
        count: usize,
        env: &Env,
        taps: &[usize],
        bus: &mut [(Buf, bool)],
    ) {
        let n = (count as i64).min(self.left) as usize;
        if n == 0 {
            return;
        }
        // Keep counting down so stealing picks the same slot.
        if !self.note.gate
            && self
                .envelope
                .is_some_and(|j| self.graph.nodes[j].module.silent_until_note())
        {
            self.last.fill([0.0; 2]);
            self.age += n as i64;
            self.left -= n as i64;
            return;
        }
        let fixed = self.since >= self.glide;
        if fixed {
            self.note
                .hz
                .fill(midi_hz(f64::from(self.note.midi) + self.bend));
        } else {
            for i in 0..n {
                self.note.hz[i] = midi_hz(self.pitch() + self.bend);
                self.since += 1.0;
            }
        }
        self.graph.run(
            n,
            frame,
            self.age as u64,
            1,
            &self.note,
            self.random,
            env,
            &[],
            self.note.starts,
            // After a knob moves, allow its last ramp, the step from its
            // last sample and a whole block with the final value.
            [self.steady >= 3; 2],
        );
        self.steady = if fixed && n == BLOCK {
            self.steady.saturating_add(1)
        } else {
            0
        };
        self.note.starts = false;
        self.note.on = None;
        for ((&tap, (b, _)), last) in taps.iter().zip(bus).zip(&mut self.last) {
            let out = &self.graph.outs[tap];
            for i in 0..n {
                let remaining = self.left - i as i64;
                let up = self.fade - (self.recover - i as i64).max(0);
                let w = self.weight * remaining.min(up) as f64 / self.fade as f64;
                *last = [out.l[i] * w, out.r[i] * w];
                b.l[offset + i] = f64::from(b.l[offset + i] as f32 + last[0] as f32);
                b.r[offset + i] = f64::from(b.r[offset + i] as f32 + last[1] as f32);
            }
        }
        self.recover = (self.recover - n as i64).max(0);
        self.age += n as i64;
        self.left -= n as i64;
    }
}

fn final_envelope(node: &NodePlan) -> Option<usize> {
    let Ends::With(port) = node.def.ends else {
        return None;
    };
    let i = node.def.inputs.iter().position(|p| p.id == port)?;
    match node.inputs[i].as_slice() {
        &[(Src::Node(j), _)] => Some(j),
        _ => None,
    }
}

struct Release {
    length: i64,
    fade: i64,
    gate_only: bool,
}

struct Slot {
    voice: Player,
    tail: Player,
    // If even the fading voice is stolen, bring its last sample to zero.
    carry: Vec<[f64; 2]>,
    left: i64,
    released: i64,
    order: u64,
}

impl Slot {
    fn steal(&mut self, fade: i64) {
        if self.voice.age == 0 || self.voice.left == 0 {
            return;
        }
        if self.tail.left > 0 {
            for (carry, last) in self.carry.iter_mut().zip(&self.tail.last) {
                for c in 0..2 {
                    carry[c] = carry[c] * self.left as f64 / fade as f64 + last[c];
                }
            }
            self.left = fade;
        }
        std::mem::swap(&mut self.tail, &mut self.voice);
        if self.tail.left > fade {
            // Shortening an existing gate fade must not turn it back up.
            self.tail.weight = self.tail.left.min(self.tail.fade) as f64 / self.tail.fade as f64;
            self.tail.left = fade;
            self.tail.fade = fade;
        }
    }
}

/// A prepared instrument. This prototype API may change.
///
/// Prepare and drop it off the audio thread. Send events between calls
/// to [Self::process]. Custom modules must also be safe to run on the audio thread.
pub struct Live {
    rate: f64,
    over: usize,
    latency: usize,
    beat: f64,
    origin: f64,
    next_beat: f64,
    seed: u64,
    mode: Voice,
    started: bool,
    // Mono keys in press order, at most one entry per MIDI key.
    held: Vec<(u8, f64, f64)>,
    slots: Vec<Slot>,
    presses: u64,
    clocks: Vec<Clock>,
    release: [Release; 128],
    steal: i64,
    taps: Vec<usize>,
    bus: Vec<(Buf, bool)>,
    env: Env,
    knobs: Vec<Knob>,
    globals: Graph,
    shared: Graph,
    restart_keys: Vec<u64>,
    out: Src,
    filter: Vec<f64>,
    history: Vec<[f32; 2]>,
    gain: f64,
    guard: Guard,
    frame: i64,
    filled: usize,
    rendered: usize,
    output: [[f32; 2]; BLOCK],
    twins: [u32; 128],
    counts: [u32; 128],
}

impl Live {
    /// Play the instrument of a patch at its tempo, gain, seed and macro
    /// settings. Live events replace the score (notes, lanes and looping).
    /// The host may split buffers freely, even down to a single frame.
    pub fn prepare(registry: &Registry, patch: &Patch, rate: u32) -> Result<Self, Rejected> {
        if !(limits::RATES.0..=limits::RATES.1).contains(&rate) {
            return Err(Rejected::one(
                "rate",
                "live rate must be 22050 to 192000 Hz",
            ));
        }
        let mut perf = patch.performance.clone();
        perf.notes.clear();
        perf.automation.clear();
        perf.looped = Some(false);
        if !perf.triggers.is_empty() {
            return Err(Rejected::one(
                "performance.triggers",
                "a trigger list needs an offline performance",
            ));
        }
        let mut plan = Plan::compile(registry, &patch.instrument, &perf, true)?;
        let mode = plan.instrument.voice.clone();
        let count = if mode.mode == VoiceMode::Mono {
            1
        } else {
            mode.polyphony as usize
        };
        let over = plan.instrument.oversample as usize;
        let rate = f64::from(rate) * over as f64;
        let beat = plan.beat();
        let f = Frames {
            rate,
            over: over as i64,
            total: 0,
            from: 0,
            to: 0,
            round: false,
        };
        // A live delay reserves its longest read at the slowest tempo.
        let memory = |nodes: &[NodePlan]| {
            nodes
                .iter()
                .map(|n| {
                    let at = if n.def.id == "delay" {
                        60.0 / limits::BPM.0
                    } else {
                        beat
                    };
                    n.fixed(at, rate)[1]
                })
                .sum::<f64>()
        };
        let nodes = plan.voice.iter().chain(&plan.shared);
        let frames = crate::bank::weight(nodes.flat_map(|n| &n.settings))[1];
        if memory(&plan.voice) * (2 * count) as f64 + memory(&plan.shared) + frames > MOST_HELD {
            return Err(Rejected::one(
                "instrument",
                "live voices and effects need over 512 MB",
            ));
        }
        for n in &plan.shared {
            if n.def.id == "duck" && n.reach(beat).choice("on") == 1 {
                return Err(Rejected::one(
                    &n.id,
                    "live duck needs beats instead of triggers",
                ));
            }
        }
        let seed = mix64(u64::from(perf.seed));
        let key = |id: &str| mix64(seed ^ name_key(id));
        let late = plan.late(rate);
        let delay = late_by(plan.out, &late) as usize;
        let prepare_graph = |nodes: &[NodePlan], rate, voice| {
            let mut graph = plan.graph(nodes, &f, rate, key, voice, &[]);
            for (n, node) in nodes.iter().zip(&mut graph.nodes) {
                if voice {
                    // A knob also stands still between moves.
                    for p in node.params.iter_mut().flatten() {
                        if matches!(p.plan.base, Base::Macro(..)) {
                            p.follows_note = p.plan.note_sources_only();
                        }
                    }
                }
                if !node.module.restart(key(&n.id), 0.0) {
                    return Err(Rejected::one(
                        &n.id,
                        format!("{} cannot restart live without allocating", n.def.id),
                    ));
                }
            }
            Ok(graph)
        };
        let mut shared = prepare_graph(&plan.shared, rate, false)?;
        shared.align(&late);
        let globals = prepare_graph(&plan.globals, rate / TICK as f64, false)?;
        let restart_keys = plan
            .globals
            .iter()
            .chain(&plan.shared)
            .map(|n| key(&n.id))
            .collect();
        let clocks = plan
            .voice
            .iter()
            .map(|node| {
                let speed = node.turns(beat).cloned().map(|mut p| {
                    let song = |s| matches!(s, Src::Global(_));
                    p.mods.retain(|m| song(m.from) && m.via.is_none_or(song));
                    p
                });
                Clock {
                    key: seed ^ name_key(&node.id),
                    speed,
                    phase: 0.0,
                    step: 0.0,
                }
            })
            .collect();
        crate::dsp::classic();
        // A mono retrigger can still need the old oscillator and filter state.
        let envelope = match (mode.mode, plan.taps.as_slice()) {
            (VoiceMode::Poly, &[tap]) => final_envelope(&plan.voice[tap]),
            _ => None,
        };
        let player = || {
            prepare_graph(&plan.voice, rate, true)
                .map(|graph| Player::new(graph, plan.taps.len(), envelope))
        };
        let mut slots = Vec::with_capacity(count);
        for _ in 0..count {
            slots.push(Slot {
                voice: player()?,
                tail: player()?,
                carry: vec![[0.0; 2]; plan.taps.len()],
                left: 0,
                released: 0,
                order: 0,
            });
        }
        // Holding a note longer cannot lengthen the time after release.
        // Querying this here also keeps the table lookup locks off the host.
        // Beat-based points may still be releasing at the slowest tempo.
        plan.performance.bpm = limits::BPM.0;
        let release = std::array::from_fn(|midi| {
            let life = plan.voice_life(0.0, midi as i32);
            if life.is_finite() {
                let fade = (0.002 * rate) as i64;
                Release {
                    length: ((life.min(LONGEST_RELEASE) * rate).ceil() as i64).max(fade),
                    fade,
                    gate_only: false,
                }
            } else {
                let fade = (GATE_FADE_SECONDS * rate) as i64;
                Release {
                    length: fade,
                    fade,
                    gate_only: true,
                }
            }
        });
        plan.performance.bpm = perf.bpm;
        let knobs: Vec<_> = plan
            .instrument
            .macros
            .iter()
            .map(|m| {
                let now = perf.macros.get(&m.name).copied().unwrap_or(m.default);
                Knob {
                    name: m.name.clone(),
                    now,
                    target: now,
                    left: 0,
                }
            })
            .collect();
        // One tick ahead for interpolation, and back through all the limiters.
        let ticks = late
            .iter()
            .map(|l| l.into as usize / BLOCK)
            .max()
            .unwrap_or(0)
            + 3;
        let env = Env {
            lanes: knobs
                .iter()
                .map(|k| vec![k.now as f32; ticks + 1])
                .collect(),
            globals: vec![vec![0.0; ticks + 1]; plan.globals.len()],
            whole: ticks as i64 * TICK,
            round: true,
            live: true,
        };
        let filter = decimator(over);
        let history = vec![[0.0; 2]; filter.len() - 1 + BLOCK];
        let bus = (0..plan.taps.len())
            .map(|k| (Buf::ZERO, plan.stereo(k)))
            .collect();
        Ok(Self {
            rate,
            over,
            latency: (BLOCK + delay + filter.len() / 2) / over,
            beat,
            origin: 0.0,
            next_beat: beat,
            seed: mix64(u64::from(perf.seed) ^ 0xA570_551D),
            started: false,
            held: Vec::with_capacity(if mode.mode == VoiceMode::Mono { 128 } else { 0 }),
            mode,
            slots,
            presses: 0,
            clocks,
            release,
            steal: (STEAL_SECONDS * rate) as i64,
            taps: plan.taps,
            bus,
            env,
            knobs,
            globals,
            shared,
            restart_keys,
            out: plan.out,
            filter,
            history,
            gain: db(perf.gain_db),
            guard: plan.instrument.guard,
            frame: 0,
            filled: 0,
            rendered: 0,
            output: [[0.0; 2]; BLOCK],
            twins: [0; 128],
            counts: [0; 128],
        })
    }

    /// Clear notes, effects and buffered output, and rewind the clock.
    /// Knobs start at their last requested positions. Uses prepared storage.
    pub fn reset(&mut self) {
        let _flush = flush::enter();
        for slot in &mut self.slots {
            slot.voice.bend = 0.0;
            slot.tail.bend = 0.0;
        }
        if !self.started {
            return;
        }
        self.started = false;
        self.held.clear();
        self.frame = 0;
        self.apply_tempo();
        self.filled = 0;
        self.rendered = 0;
        self.presses = 0;
        self.twins.fill(0);
        self.counts.fill(0);
        self.output.fill([0.0; 2]);
        self.history.fill([0.0; 2]);
        for (b, _) in &mut self.bus {
            *b = Buf::ZERO;
        }
        for slot in &mut self.slots {
            // Voice modules restart on the next press.
            slot.voice.left = 0;
            slot.voice.age = 0;
            slot.tail.left = 0;
            slot.released = 0;
            slot.order = 0;
            slot.left = 0;
        }
        for c in &mut self.clocks {
            c.phase = 0.0;
            c.step = 0.0;
        }
        for (k, lane) in self.knobs.iter_mut().zip(&mut self.env.lanes) {
            k.now = k.target;
            k.left = 0;
            lane.fill(k.now as f32);
        }
        for lane in &mut self.env.globals {
            lane.fill(0.0);
        }
        let nodes = self.globals.nodes.iter_mut().chain(&mut self.shared.nodes);
        for (node, &key) in nodes.zip(&self.restart_keys) {
            let restarted = node.module.restart(key, 0.0);
            debug_assert!(restarted);
            for wait in node.waits.iter_mut().flatten().flatten() {
                wait.line.fill([0.0; 2]);
                wait.at = 0;
            }
        }
    }

    /// The delay of the output in host frames, including lookahead.
    pub fn latency(&self) -> usize {
        self.latency
    }

    /// Follow a tempo in the patch format's BPM range. Changes take
    /// effect at the next internal block boundary without restarting notes.
    pub fn set_tempo(&mut self, bpm: f64) -> bool {
        if !(limits::BPM.0..=limits::BPM.1).contains(&bpm) {
            return false;
        }
        let _flush = flush::enter();
        self.next_beat = 60.0 / bpm;
        if self.filled == 0 && self.next_beat != self.beat {
            self.apply_tempo();
        }
        true
    }

    fn apply_tempo(&mut self) {
        // Keep the beat at this boundary fixed as its duration changes.
        let frame = self.frame as f64;
        self.origin = if frame == 0.0 {
            0.0
        } else {
            frame - (frame - self.origin) * (self.next_beat / self.beat)
        };
        self.beat = self.next_beat;
        let period = self.beat * self.rate;
        let origin = self.origin;
        let update = |graph: &mut Graph, stride: f64| {
            for node in &mut graph.nodes {
                node.module.tempo(period / stride, origin / stride);
            }
        };
        update(&mut self.globals, TICK as f64);
        update(&mut self.shared, 1.0);
        for slot in &mut self.slots {
            update(&mut slot.voice.graph, 1.0);
            update(&mut slot.tail.graph, 1.0);
        }
    }

    /// Bend all voices by up to two semitones. The normalized wheel is
    /// bipolar, with zero at the centre. Does not change key identity.
    pub fn set_pitch_bend(&mut self, value: f64) -> bool {
        if !(-1.0..=1.0).contains(&value) {
            return false;
        }
        let _flush = flush::enter();
        let semitones = value * 2.0;
        if self
            .slots
            .first()
            .is_some_and(|s| s.voice.bend != semitones)
        {
            // Complete the prefix with the old pitch, including partial blocks.
            self.voices();
            for s in &mut self.slots {
                for player in [&mut s.voice, &mut s.tail] {
                    player.bend = semitones;
                    player.steady = 0;
                }
            }
        }
        true
    }

    /// Set a knob from 0 to 1. False for an unknown name or invalid value.
    /// Before the first note this sets the starting value. Later moves take
    /// 5 ms. Per-note settings latch at the next note.
    pub fn set_macro(&mut self, name: &str, value: f64) -> bool {
        let _flush = flush::enter();
        if !(0.0..=1.0).contains(&value) {
            return false;
        }
        let Some(i) = self.knobs.iter().position(|k| k.name == name) else {
            return false;
        };
        let k = &mut self.knobs[i];
        if !self.started {
            k.now = value;
            k.target = value;
            // Include the history read by shared nodes with lookahead.
            self.env.lanes[i].fill(value as f32);
        } else if value != k.target {
            k.target = value;
            k.left = (0.005 * self.rate / TICK as f64).round() as usize;
        }
        true
    }

    fn tick(&mut self, frame: i64) {
        let i = (frame.rem_euclid(self.env.whole) / TICK) as usize;
        let store = |t: &mut Vec<f32>, x: f32| {
            t[i] = x;
            if i == 0 {
                let end = t.len() - 1;
                t[end] = x;
            }
        };
        if self.knobs.iter().any(|k| k.left > 0) {
            for s in &mut self.slots {
                s.voice.steady = 0;
                s.tail.steady = 0;
            }
        }
        for (k, t) in self.knobs.iter_mut().zip(&mut self.env.lanes) {
            if k.left > 0 {
                k.now += (k.target - k.now) / k.left as f64;
                k.left -= 1;
            }
            store(t, k.now as f32);
        }
        let at = frame / TICK;
        self.globals.run(
            1,
            at,
            at as u64,
            TICK,
            &held(),
            0.0,
            &self.env,
            &[],
            frame == 0,
            [false; 2],
        );
        for (b, t) in self.globals.outs.iter().zip(&mut self.env.globals) {
            store(t, b.l[0] as f32);
        }
        if frame > 0 {
            for c in &mut self.clocks {
                if let Some(p) = &c.speed {
                    c.phase += c.step * TICK as f64;
                    let hz = |at| {
                        p.value(&self.env, at, |s| match s {
                            Src::Global(j) => self.env.read(&self.env.globals[j], at),
                            _ => 0.0,
                        })
                    };
                    c.step = (hz(frame - TICK) + 4.0 * hz(frame - TICK / 2) + hz(frame))
                        / (6.0 * self.rate);
                }
            }
        }
    }

    /// Start a key (MIDI 12 to 119, velocity above 0 to 1). False if invalid.
    pub fn note_on(&mut self, key: u8, velocity: f64) -> bool {
        self.note_on_accent(key, velocity, 0.0)
    }

    /// Like [Self::note_on], with a separate accent from 0 to 1.
    pub fn note_on_accent(&mut self, key: u8, velocity: f64, accent: f64) -> bool {
        let _flush = flush::enter();
        if !(12..=119).contains(&key)
            || !(velocity > 0.0 && velocity <= 1.0)
            || !(0.0..=1.0).contains(&accent)
        {
            return false;
        }
        if !self.started {
            // Prime interpolation and the free-running clocks only once the
            // starting knob positions are known.
            self.tick(0);
            self.tick(TICK);
            self.started = true;
        }
        if self.mode.mode == VoiceMode::Mono {
            self.held.retain(|&(k, _, _)| k != key);
            self.held.push((key, velocity, accent));
        }
        self.start(key, velocity, accent)
    }

    fn start(&mut self, key: u8, velocity: f64, accent: f64) -> bool {
        self.voices();
        let k = key as usize;
        let now = self.frame + self.filled as i64;
        let random = crate::schedule::note_random(
            self.seed,
            (now as f64 - self.origin) / (self.rate * self.beat),
            i32::from(key),
            u64::from(self.twins[k]),
        );
        self.twins[k] = self.twins[k].wrapping_add(1);
        let slot = self
            .slots
            .iter_mut()
            .min_by_key(|s| (s.voice.left > 0, s.released, s.order));
        let Some(slot) = slot else {
            return false;
        };
        self.presses = self.presses.wrapping_add(1);
        slot.order = self.presses;
        let mono = self.mode.mode == VoiceMode::Mono && slot.voice.left > 0 && slot.voice.age > 0;
        if !mono {
            slot.steal(self.steal);
        }
        let v = &mut slot.voice;
        let overlap = mono && v.note.gate;
        let glide = mono
            && self.mode.glide_ms > 0.0
            && match self.mode.glide {
                Glide::Overlap => overlap,
                Glide::Always => true,
                Glide::Slide => false,
            };
        if !mono {
            for (node, c) in v.graph.nodes.iter_mut().zip(&self.clocks) {
                node.module.restart(
                    mix64(c.key ^ random.rotate_left(17)),
                    c.phase + c.step * self.filled as f64,
                );
            }
            v.age = 0;
            v.weight = 1.0;
            v.recover = 0;
            v.fade = 1;
        } else if v.left < v.fade {
            // Reverse the gate fade at its current weight.
            v.recover = v.fade - v.left;
        }
        v.from = if glide { v.pitch() } else { f64::from(key) };
        v.glide = (self.mode.glide_ms * 0.001 * self.rate).max(1.0);
        v.since = if glide { 0.0 } else { v.glide };
        v.random = random_at(random, 7);
        v.note = NoteNow {
            midi: i32::from(key),
            velocity,
            accent,
            random: 0.5 + 0.5 * v.random,
            nth: self.counts[k],
            starts: true,
            on: if overlap && self.mode.legato {
                v.note.on
            } else {
                Some(mono)
            },
            ..held()
        };
        self.counts[k] = self.counts[k].wrapping_add(1);
        v.steady = 0;
        v.left = i64::MAX;
        slot.released = i64::MAX;
        true
    }

    /// Release every held instance of this key.
    pub fn note_off(&mut self, key: u8) {
        let _flush = flush::enter();
        if self.mode.mode == VoiceMode::Mono {
            if self.held.last().is_none_or(|&(k, _, _)| k != key) {
                self.held.retain(|&(k, _, _)| k != key);
                return;
            }
            self.held.pop();
            if let Some(&(k, velocity, accent)) = self.held.last() {
                // Keep the gate up so this follows the same glide and
                // envelope rules as any other overlap.
                self.start(k, velocity, accent);
                return;
            }
        }
        self.release(Some(key));
    }

    /// Release all keys. Envelopes and effects ring out.
    pub fn all_notes_off(&mut self) {
        let _flush = flush::enter();
        self.held.clear();
        self.release(None);
    }

    fn release(&mut self, key: Option<u8>) {
        self.voices();
        for s in &mut self.slots {
            let v = &mut s.voice;
            if v.left > 0 && v.note.gate && key.is_none_or(|k| i32::from(k) == v.note.midi) {
                s.released = self.frame + self.filled as i64;
                v.note.gate = false;
                v.steady = 0;
                let release = &self.release[v.note.midi as usize];
                if release.gate_only && v.recover > 0 {
                    v.left = v.fade - v.recover;
                    v.recover = 0;
                } else {
                    v.left = release.length + i64::from(v.note.starts);
                    // Keep the weight when the two keys fade at different speeds.
                    v.recover = v.recover * release.fade / v.fade.max(1);
                    v.fade = release.fade;
                }
            }
        }
    }

    fn voices(&mut self) {
        let start = self.rendered;
        let n = self.filled - start;
        if n == 0 {
            return;
        }
        for s in &mut self.slots {
            for v in [&mut s.tail, &mut s.voice] {
                // Like the score, hold even a same-frame note for one engine sample.
                let short = v.note.starts && !v.note.gate && v.left > 0;
                let mut at = start;
                if short {
                    v.note.gate = true;
                    v.run(
                        self.frame + at as i64,
                        at,
                        1,
                        &self.env,
                        &self.taps,
                        &mut self.bus,
                    );
                    v.note.gate = false;
                    at += 1;
                }
                v.run(
                    self.frame + at as i64,
                    at,
                    self.filled - at,
                    &self.env,
                    &self.taps,
                    &mut self.bus,
                );
            }
            if s.left > 0 {
                for ((b, _), x) in self.bus.iter_mut().zip(&s.carry) {
                    for i in 0..n.min(s.left as usize) {
                        let w = (s.left - i as i64) as f64 / self.steal as f64;
                        b.l[start + i] += x[0] * w;
                        b.r[start + i] += x[1] * w;
                    }
                }
                s.left = (s.left - n as i64).max(0);
            }
        }
        self.rendered = self.filled;
    }

    fn block(&mut self) {
        self.voices();
        self.shared.run(
            BLOCK,
            self.frame,
            self.frame as u64,
            1,
            &held(),
            0.0,
            &self.env,
            &self.bus,
            self.frame == 0,
            [false; 2],
        );
        let b = match self.out {
            Src::Node(j) => &self.shared.outs[j],
            Src::Voices(j) => &self.bus[j].0,
            _ => &Buf::ZERO,
        };
        let past = self.filter.len() - 1;
        self.history.copy_within(BLOCK.., 0);
        for (i, x) in self.history[past..].iter_mut().enumerate() {
            *x = [b.l[i] as f32, b.r[i] as f32];
        }
        for i in (0..BLOCK).step_by(self.over) {
            let sample = downsample(&self.filter, &self.history[i..]);
            self.output[i / self.over] = sample.map(|x| {
                let y = x * self.gain;
                let out = match self.guard {
                    Guard::Soft => soften(y),
                    Guard::Off => y,
                } as f32;
                if out.is_finite() {
                    out
                } else {
                    0.0
                }
            });
        }
        for (b, _) in &mut self.bus {
            *b = Buf::ZERO;
        }
        self.filled = 0;
        self.rendered = 0;
        self.frame += TICK;
        if self.next_beat != self.beat {
            self.apply_tempo();
        }
        self.tick(self.frame + TICK);
    }

    /// Fill stereo buffers. Unequal lengths are silenced without advancing
    /// time and return false. No allocations, locks or I/O.
    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) -> bool {
        let _flush = flush::enter();
        if left.len() != right.len() {
            left.fill(0.0);
            right.fill(0.0);
            return false;
        }
        if !self.started {
            left.fill(0.0);
            right.fill(0.0);
            return true;
        }
        if !left.is_empty() {
            self.twins.fill(0);
        }
        for (l, r) in left.iter_mut().zip(right) {
            [*l, *r] = self.output[self.filled / self.over];
            self.filled += self.over;
            if self.filled == BLOCK {
                self.block();
            }
        }
        true
    }
}

fn downsample(taps: &[f64], frames: &[[f32; 2]]) -> [f64; 2] {
    if taps.len() == 1 {
        return frames[0].map(f64::from);
    }
    let mut x = [0.0; 2];
    for (t, y) in taps.iter().zip(frames) {
        x[0] += t * f64::from(y[0]);
        x[1] += t * f64::from(y[1]);
    }
    x
}
