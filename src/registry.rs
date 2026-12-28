//! The registry of module types: the one definition that validation, the
//! description an agent reads, the defaults and the DSP all come from.

use crate::bank::Bank;
use crate::compile::ParamPlan;
use crate::patch::{limits, Curve, EnvPoint, Frame, Partial, PartialTable, Zone};
use crate::sample::{Sample, Samples};
use serde::Serialize;
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

/// Samples of a block at the engine's rate.
pub const BLOCK: usize = 32;
/// Engine frames between two values of an automation lane or a shared
/// control; between them they are straight lines.
pub(crate) const TICK: i64 = 32;

/// One block of a signal; a mono signal fills `l` only.
#[derive(Clone, Copy)]
pub struct Buf {
    /// Left, or the only channel.
    pub l: [f64; BLOCK],
    /// Right; not read when the signal is mono.
    pub r: [f64; BLOCK],
}

impl Buf {
    /// Silence.
    pub const ZERO: Buf = Buf {
        l: [0.0; BLOCK],
        r: [0.0; BLOCK],
    };

    /// Channel 0 or 1.
    #[inline]
    pub fn ch(&self, c: usize) -> &[f64; BLOCK] {
        if c == 0 {
            &self.l
        } else {
            &self.r
        }
    }

    /// Channel 0 or 1, to write.
    #[inline]
    pub fn ch_mut(&mut self, c: usize) -> &mut [f64; BLOCK] {
        if c == 0 {
            &mut self.l
        } else {
            &mut self.r
        }
    }
}

/// The values of a parameter through one block.
#[derive(Clone)]
pub struct Track {
    pub(crate) v: [f64; BLOCK],
    pub(crate) moving: bool,
    /// Whether it is one value through this block, though it can move.
    pub(crate) rests: bool,
    pub(crate) audio: bool,
}

impl Track {
    /// The value at sample `i`.
    #[inline]
    pub fn at(&self, i: usize) -> f64 {
        self.v[i]
    }

    /// Whether it can change in this render; when it cannot, a coefficient
    /// computed once stays right.
    pub fn moving(&self) -> bool {
        self.moving
    }

    /// Whether it may differ from sample to sample in this block. One that
    /// only the note moves does so where a note starts, ends, bends or glides.
    pub fn varies(&self) -> bool {
        self.moving && !self.rests
    }

    /// Whether audio moves it, so that every sample has to be read. Only on a
    /// parameter made with [`ParamDef::audio_rate`].
    pub fn audio(&self) -> bool {
        self.audio
    }
}

/// What a voice knows of the note it plays, for one block.
pub struct NoteNow {
    /// The pitch in Hz, glides included.
    pub hz: [f64; BLOCK],
    /// Whether the note is held.
    pub gate: bool,
    /// Set on the first block of a note that starts the envelopes; true when
    /// the voice was already sounding.
    pub on: Option<bool>,
    /// Whether this is the first block of a note, a tied one too.
    pub starts: bool,
    /// Velocity.
    pub velocity: f64,
    /// Accent.
    pub accent: f64,
    /// Its key, a MIDI number, whatever bends or glides.
    pub midi: i32,
    /// Its random number, from 0 to below 1.
    pub random: f64,
    /// How many notes of the performance on this key came before it.
    pub nth: u32,
}

/// One block of work for a module.
pub struct Io<'a> {
    /// Samples to compute, at most [`BLOCK`].
    pub n: usize,
    /// The engine frame of the first sample, from the start of the
    /// performance; in a loop it is taken round.
    pub frame: i64,
    /// Samples since the voice started (the shared graph: since the render
    /// began).
    pub age: u64,
    /// The input ports, in the definition's order, each already summed.
    pub ports: &'a [Buf],
    /// The parameters.
    pub params: &'a [Track],
    /// The note; in the shared graph a held one that never starts.
    pub note: &'a NoteNow,
    /// Where the output goes; its right channel only when
    /// [`Setup::channels`] is 2.
    pub out: &'a mut Buf,
}

/// The cycles that a rate which moves has run since the start of the
/// performance, so that a module that starts late finds its place.
#[derive(Clone)]
pub struct Turns {
    /// Cycles at every tick.
    pub(crate) at: Arc<[f64]>,
    /// Frames of the loop.
    pub(crate) round: Option<i64>,
    /// Whether the voice moves the rate too: it then goes its own way.
    pub(crate) own: bool,
}

impl Turns {
    /// The phase at sample `i` of the block, for every sample. When the voice
    /// moves the rate too, only for its first: it adds up its own from there.
    #[inline]
    pub fn phase(&self, io: &Io, i: usize) -> Option<f64> {
        (!self.own || (io.age == 0 && i == 0)).then(|| self.at(io.frame + i as i64))
    }

    fn at(&self, frame: i64) -> f64 {
        let f = match self.round {
            Some(r) if !(0..r).contains(&frame) => frame.rem_euclid(r),
            _ => frame,
        };
        let i = (f / TICK).clamp(0, self.at.len() as i64 - 2);
        let (a, b) = (self.at[i as usize], self.at[i as usize + 1]);
        a + (b - a) * (f - i * TICK) as f64 / TICK as f64
    }
}

/// A running module. It keeps its own state and shares none.
pub trait Module: Send {
    /// Restore a prepared module for a new random stream and song phase.
    /// False if the module cannot be reused without allocating.
    fn restart(&mut self, _key: u64, _phase: f64) -> bool {
        false
    }

    /// Update live timing without allocating. Beat length and the new
    /// position of beat zero are both in this module's sample frames.
    fn tempo(&mut self, _beat: f64, _origin: f64) {}

    /// True if every output stays zero until the next note or restart.
    fn silent_until_note(&self) -> bool {
        false
    }

    /// Computes one block.
    fn run(&mut self, io: &mut Io);
}

/// A value of a parameter that has been checked.
#[derive(Debug, Clone, PartialEq)]
pub enum Setting {
    /// A number in the parameter's unit.
    Number(f64),
    /// The index of an option.
    Choice(usize),
    /// On or off.
    Switch(bool),
    /// Points of an envelope.
    Points(Vec<EnvPoint>),
    /// A list of partials.
    Partials(Vec<Partial>),
    /// Lists of partials, in the order of their keys, then of their
    /// velocities.
    Tables(Arc<[PartialTable]>),
    /// Frames of a wavetable; none leaves the module its own waves.
    Frames(Arc<Bank>),
    /// Zones with their recordings.
    Zones(Arc<[Placed]>),
}

/// A zone with its recording.
#[derive(Debug, Clone, PartialEq)]
pub struct Placed {
    /// The zone.
    pub zone: Zone,
    /// Its recording.
    pub sample: Arc<Sample>,
}

/// What a module is made from.
pub struct Setup<'a> {
    pub(crate) live: bool,
    /// The engine's rate (the output rate times the oversampling).
    pub rate: f64,
    /// Seconds of one beat.
    pub beat: f64,
    /// Frames of the loop at the engine's rate; `None` when it is not a loop.
    pub loop_frames: Option<f64>,
    /// Beats of the whole performance.
    pub beats: f64,
    /// The key of this node's random stream (of this note, in a voice).
    pub random: u64,
    /// The key of this node's stream that is the same for every note.
    pub song_random: u64,
    /// The oversampling factor.
    pub oversample: f64,
    /// Frames the output has to be late by: [`ModuleDef::latency`] rounded up
    /// to whole blocks.
    pub latency: usize,
    /// Whether it runs once for each voice.
    pub per_voice: bool,
    /// Channels of each input port, in the definition's order; 0 when nothing
    /// is connected.
    pub inputs: &'a [usize],
    /// Channels of the output.
    pub channels: usize,
    /// Event times in frames at the engine's rate, in order.
    pub triggers: &'a [f64],
    /// For the parameter that [`ModuleDef::turns`] names, when it moves.
    pub turns: Option<&'a Turns>,
    /// Whether a note of the performance has a `bend` or a `string`.
    pub bends: bool,
    pub(crate) def: &'a ModuleDef,
    pub(crate) settings: &'a [Setting],
    pub(crate) bounds: &'a [(f64, f64)],
    pub(crate) moving: &'a [bool],
}

impl Setup<'_> {
    /// Whether something moves a number during the render.
    pub fn moves(&self, id: &str) -> bool {
        self.moving[self.param(id)]
    }

    /// The index of a parameter in [`Io::params`]. It panics on a name the
    /// definition does not have, a mistake of the module and not of a patch.
    pub fn param(&self, id: &str) -> usize {
        self.def
            .params
            .iter()
            .position(|p| p.id == id)
            .unwrap_or_else(|| panic!("module {} has no parameter {id}", self.def.id))
    }

    /// The index of a port in [`Io::ports`].
    pub fn port(&self, id: &str) -> usize {
        self.def
            .inputs
            .iter()
            .position(|p| p.id == id)
            .unwrap_or_else(|| panic!("module {} has no input {id}", self.def.id))
    }

    /// The setting of a number (before anything that moves it).
    pub fn number(&self, id: &str) -> f64 {
        match self.settings[self.param(id)] {
            Setting::Number(x) => x,
            _ => panic!("{id} is not a number"),
        }
    }

    /// The lowest and the highest value a number can reach.
    pub fn bounds(&self, id: &str) -> (f64, f64) {
        self.bounds[self.param(id)]
    }

    /// The highest value a number can reach.
    pub fn highest(&self, id: &str) -> f64 {
        self.bounds[self.param(id)].1
    }

    /// The index of a choice's option.
    pub fn choice(&self, id: &str) -> usize {
        match self.settings[self.param(id)] {
            Setting::Choice(x) => x,
            _ => panic!("{id} is not a choice"),
        }
    }

    /// A switch.
    pub fn switch(&self, id: &str) -> bool {
        match self.settings[self.param(id)] {
            Setting::Switch(x) => x,
            _ => panic!("{id} is not a switch"),
        }
    }

    /// The points.
    pub fn points(&self, id: &str) -> &[EnvPoint] {
        match &self.settings[self.param(id)] {
            Setting::Points(x) => x,
            _ => panic!("{id} is not points"),
        }
    }

    /// The list of partials.
    pub fn partials(&self, id: &str) -> &[Partial] {
        match &self.settings[self.param(id)] {
            Setting::Partials(x) => x,
            _ => panic!("{id} is not partials"),
        }
    }

    /// The lists of partials.
    pub fn tables(&self, id: &str) -> Arc<[PartialTable]> {
        match &self.settings[self.param(id)] {
            Setting::Tables(x) => x.clone(),
            _ => panic!("{id} is not tables"),
        }
    }

    /// The frames of a wavetable.
    pub fn bank(&self, id: &str) -> Arc<Bank> {
        match &self.settings[self.param(id)] {
            Setting::Frames(x) => x.clone(),
            _ => panic!("{id} is not frames"),
        }
    }

    /// The zones.
    pub fn zones(&self, id: &str) -> Arc<[Placed]> {
        match &self.settings[self.param(id)] {
            Setting::Zones(x) => x.clone(),
            _ => panic!("{id} is not zones"),
        }
    }
}

/// The settings a definition's own rules read: how long a module sounds, how
/// many channels it has, what it costs.
pub struct Reach<'a> {
    pub(crate) def: &'a ModuleDef,
    pub(crate) settings: &'a [Setting],
    pub(crate) bounds: &'a [(f64, f64)],
    pub(crate) audio: &'a [bool],
    pub(crate) params: &'a [Option<ParamPlan>],
    /// Whether a note of the performance has a `bend` or a `string`.
    pub bends: bool,
    /// Seconds of one beat.
    pub beat: f64,
    /// Channels of each input port.
    pub inputs: &'a [usize],
    /// The pitch of the note, where the end of a voice is asked for; else C4.
    pub note_hz: f64,
    /// The lowest and the highest pitch it can have, bends and glides
    /// included: of the note where the end of a voice is asked for, else of
    /// every note of the performance.
    pub hz: (f64, f64),
    /// The lowest and the highest bend of the performance, as ratios.
    pub bent: (f64, f64),
    /// Whether a voice can go from one note to another without a new strike
    /// or by a glide.
    pub wanders: bool,
    /// The key that starts it, where the end of a voice is asked for and no
    /// other can.
    pub key: Option<i32>,
    /// The engine's rate, where the cost or the latency is asked for; else
    /// 48 kHz.
    pub rate: f64,
    /// What has been worked out for the tables of this node, as every note
    /// asks again.
    pub(crate) lives: &'a Lives,
    /// What a voice plays, where its cost is asked for.
    pub sung: Option<Sung>,
    /// Whether that is asked for the time between the start and the end of the
    /// note.
    pub(crate) settled: bool,
}

/// The longest a note is heard that lies among some tables, by the first of
/// them and the one after the last.
pub(crate) type Lives = Mutex<BTreeMap<(usize, usize), f64>>;

/// What a voice plays from one attack to the next or to its end.
#[derive(Debug, Clone, Copy)]
pub struct Sung {
    /// The key that is struck. When [`Reach::wanders`], the pitch may leave
    /// it.
    pub key: i32,
    /// Its velocity.
    pub velocity: f64,
    /// Whether it bends.
    pub bends: bool,
    /// For how long it is rendered.
    pub seconds: f64,
    /// The oversampling factor.
    pub oversample: f64,
}

impl Reach<'_> {
    pub(crate) fn at(&self, id: &str) -> usize {
        self.def
            .params
            .iter()
            .position(|p| p.id == id)
            .unwrap_or_else(|| panic!("module {} has no parameter {id}", self.def.id))
    }

    /// The lowest and the highest value a number can reach with everything
    /// that moves it.
    pub fn bounds(&self, id: &str) -> (f64, f64) {
        self.bounds[self.at(id)]
    }

    /// Whether a number moves, where the cost is asked for. That is asked
    /// twice for a voice: for the moments in which a note starts or ends, and
    /// for the rest, in which a route from the note alone stands still.
    pub fn moves(&self, id: &str) -> bool {
        let k = self.at(id);
        self.bounds[k].0 < self.bounds[k].1 && self.moves_at(k)
    }

    pub(crate) fn moves_at(&self, k: usize) -> bool {
        self.params[k].as_ref().is_some_and(|p| {
            let bends = self.sung.is_some_and(|s| s.bends) && p.reads_key();
            let stands = p.per_note || p.follows_note() && !bends;
            p.moves() && !(self.settled && stands)
        })
    }

    /// Whether audio moves a number.
    pub fn audio(&self, id: &str) -> bool {
        self.audio[self.at(id)]
    }

    /// The index of a choice's option.
    pub fn choice(&self, id: &str) -> usize {
        match self.settings[self.at(id)] {
            Setting::Choice(x) => x,
            _ => 0,
        }
    }

    /// A switch.
    pub fn switch(&self, id: &str) -> bool {
        matches!(self.settings[self.at(id)], Setting::Switch(true))
    }

    /// The points.
    pub fn points(&self, id: &str) -> &[EnvPoint] {
        match &self.settings[self.at(id)] {
            Setting::Points(x) => x,
            _ => &[],
        }
    }

    /// The list of partials.
    pub fn partials(&self, id: &str) -> &[Partial] {
        match &self.settings[self.at(id)] {
            Setting::Partials(x) => x,
            _ => &[],
        }
    }

    /// The lists of partials.
    pub fn tables(&self, id: &str) -> &[PartialTable] {
        match &self.settings[self.at(id)] {
            Setting::Tables(x) => x,
            _ => &[],
        }
    }

    /// How many frames of its own a wavetable has; 0 leaves it a bank.
    pub(crate) fn frames(&self, id: &str) -> usize {
        match &self.settings[self.at(id)] {
            Setting::Frames(x) => x.frames().len(),
            _ => 0,
        }
    }

    /// The zones.
    pub fn zones(&self, id: &str) -> &[Placed] {
        match &self.settings[self.at(id)] {
            Setting::Zones(x) => x,
            _ => &[],
        }
    }
}

/// What a signal is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Signal {
    /// Sound, mono or stereo.
    Audio,
    /// A mono control signal, usually 0 to 1 or -1 to 1.
    Control,
}

/// Where a module can stand.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    /// In the graph of a voice.
    Voice,
    /// After the sum of the voices.
    Shared,
    /// In either.
    Both,
}

/// An input port.
#[derive(Debug, Clone, Serialize)]
pub struct PortDef {
    /// Its name.
    pub id: &'static str,
    /// What it takes.
    pub signal: Signal,
    /// Whether it must be connected.
    pub required: bool,
    /// Whether it takes a mono signal only.
    pub mono: bool,
    /// What it is for.
    pub help: &'static str,
}

impl PortDef {
    /// The audio input every processor has.
    pub const fn audio(id: &'static str, help: &'static str) -> Self {
        PortDef {
            id,
            signal: Signal::Audio,
            required: true,
            mono: false,
            help,
        }
    }

    /// A control input.
    pub const fn control(id: &'static str, help: &'static str) -> Self {
        PortDef {
            id,
            signal: Signal::Control,
            required: false,
            mono: true,
            help,
        }
    }

    /// The same port, left open when nothing is connected.
    pub const fn optional(mut self) -> Self {
        self.required = false;
        self
    }

    /// The same port for a mono signal only.
    pub const fn one_channel(mut self) -> Self {
        self.mono = true;
        self
    }
}

/// How a number's range is divided.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Scale {
    /// Modulation adds in the parameter's own unit.
    Linear,
    /// Modulation adds octaves.
    Log,
}

/// How a parameter can move.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Moves {
    /// It holds one value for the whole render; a macro can still set it.
    Fixed,
    /// Automation and modulation are read when a voice starts.
    PerNote,
    /// Automation and modulation move it all the time.
    Always,
}

/// What a parameter holds.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum Holds {
    /// A number.
    Number {
        /// Lowest.
        min: f64,
        /// Highest.
        max: f64,
        /// Default.
        default: f64,
        /// Unit.
        unit: &'static str,
        /// Scale.
        scale: Scale,
        /// Whether it must be a whole number.
        whole: bool,
    },
    /// One of a list.
    Choice {
        /// The options.
        options: &'static [&'static str],
        /// Default.
        default: &'static str,
    },
    /// On or off.
    Switch {
        /// Default.
        default: bool,
    },
    /// Points of an envelope: `at`, `value` and `curve`.
    Points {
        /// Lowest value of a point.
        min: f64,
        /// Highest.
        max: f64,
        /// The `at` and `value` of the default points.
        default: &'static [(f64, f64)],
    },
    /// A list of partials, empty by default: `ratio`, `level_db`, `decay_s`,
    /// `slow_s`, `slow_db`.
    Partials,
    /// Lists of partials at some keys and velocities, empty by default: see
    /// [`PartialTable`].
    Tables,
    /// Frames of a wavetable, empty by default: see [`Frame`].
    Frames,
    /// A list of zones, each a recording and the notes that play it; at least
    /// one.
    Zones,
}

/// One parameter of a module type.
#[derive(Debug, Clone, Serialize)]
pub struct ParamDef {
    /// Its name.
    pub id: &'static str,
    /// What it holds.
    pub holds: Holds,
    /// How it can move.
    pub moves: Moves,
    /// Whether audio of the voice can move it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub audio_rate: bool,
    /// What it does.
    pub help: &'static str,
}

const fn number(
    id: &'static str,
    (min, max): (f64, f64),
    default: f64,
    unit: &'static str,
    scale: Scale,
    help: &'static str,
) -> ParamDef {
    ParamDef {
        id,
        holds: Holds::Number {
            min,
            max,
            default,
            unit,
            scale,
            whole: false,
        },
        moves: Moves::Always,
        audio_rate: false,
        help,
    }
}

impl ParamDef {
    /// A number on a linear scale that can always move.
    pub const fn linear(
        id: &'static str,
        range: (f64, f64),
        default: f64,
        unit: &'static str,
        help: &'static str,
    ) -> Self {
        number(id, range, default, unit, Scale::Linear, help)
    }

    /// A number on a logarithmic scale that can always move.
    pub const fn log(
        id: &'static str,
        range: (f64, f64),
        default: f64,
        unit: &'static str,
        help: &'static str,
    ) -> Self {
        number(id, range, default, unit, Scale::Log, help)
    }

    /// A fixed whole number.
    pub const fn count(
        id: &'static str,
        (min, max): (f64, f64),
        default: f64,
        help: &'static str,
    ) -> Self {
        ParamDef {
            id,
            holds: Holds::Number {
                min,
                max,
                default,
                unit: "",
                scale: Scale::Linear,
                whole: true,
            },
            moves: Moves::Fixed,
            audio_rate: false,
            help,
        }
    }

    /// One of a list; fixed.
    pub const fn choice(
        id: &'static str,
        options: &'static [&'static str],
        default: &'static str,
        help: &'static str,
    ) -> Self {
        ParamDef {
            id,
            holds: Holds::Choice { options, default },
            moves: Moves::Fixed,
            audio_rate: false,
            help,
        }
    }

    /// On or off; fixed.
    pub const fn switch(id: &'static str, default: bool, help: &'static str) -> Self {
        ParamDef {
            id,
            holds: Holds::Switch { default },
            moves: Moves::Fixed,
            audio_rate: false,
            help,
        }
    }

    /// Frames of a wavetable; fixed.
    pub const fn frames(id: &'static str, help: &'static str) -> Self {
        ParamDef {
            id,
            holds: Holds::Frames,
            moves: Moves::Fixed,
            audio_rate: false,
            help,
        }
    }

    /// A list of zones; fixed.
    pub const fn zones(id: &'static str, help: &'static str) -> Self {
        ParamDef {
            id,
            holds: Holds::Zones,
            moves: Moves::Fixed,
            audio_rate: false,
            help,
        }
    }

    /// The same parameter, read when a voice starts.
    pub const fn per_note(mut self) -> Self {
        self.moves = Moves::PerNote;
        self
    }

    /// The same parameter, open to audio of the voice as a source; not for a
    /// module that is [`Scope::Shared`]. The module then reads every sample of
    /// it when [`Track::audio`] says so.
    pub const fn audio_rate(mut self) -> Self {
        self.audio_rate = true;
        self
    }

    /// The same parameter, held for the whole render.
    pub const fn fixed(mut self) -> Self {
        self.moves = Moves::Fixed;
        self
    }
}

/// When a module in a voice has gone silent, as a function of the settings.
#[derive(Clone, Copy)]
pub enum Ends {
    /// Never by itself (an oscillator).
    Never,
    /// So many seconds after the voice starts, given how long the note is
    /// held (an envelope, a struck string).
    At(fn(&Reach, f64) -> f64),
    /// So many seconds after its inputs (a filter: its ring). Infinite is a
    /// module that sounds by itself: only an amplifier ends it, or else the
    /// end of the note and of what feeds it.
    After(fn(&Reach) -> f64),
    /// When its input or the control port of this name does, whichever is
    /// first (an amplifier).
    With(&'static str),
}

/// One module type.
pub struct ModuleDef {
    /// Its id in patches; it never changes.
    pub id: &'static str,
    /// Raised when the same settings begin to sound different.
    pub version: u32,
    /// The group it is listed under.
    pub group: &'static str,
    /// Where it can stand.
    pub scope: Scope,
    /// What it gives.
    pub output: Signal,
    /// What it is, in a sentence.
    pub summary: &'static str,
    /// The inputs.
    pub inputs: Vec<PortDef>,
    /// The parameters.
    pub params: Vec<ParamDef>,
    /// Channels of the output; control modules are always 1.
    pub channels: fn(&Reach) -> usize,
    /// When it goes silent.
    pub ends: Ends,
    /// Whether a note that is tied to the one before excites it anew, so that
    /// its end counts from there.
    pub tied_strikes: fn(&Reach) -> bool,
    /// For the shared graph: how many seconds it takes to forget its past.
    pub settles: fn(&Reach) -> f64,
    /// For the shared graph: how many seconds its output is late. The
    /// module delays by [`Setup::latency`], which is this rounded up. What runs
    /// beside it waits, what follows it is moved with its input, and the file
    /// starts on time. The graph of a voice does not make up for it.
    pub latency: fn(&Reach) -> f64,
    /// A rate in Hz whose cycles are counted from the start of the
    /// performance when it moves; they come in [`Setup::turns`]. In the graph
    /// of a voice, or for an audio module of the shared graph.
    pub turns: fn(&Reach) -> Option<&'static str>,
    /// Its cost in nanoseconds a sample at the engine's rate, measured on one
    /// machine; used for limits, not promises.
    pub cost: fn(&Reach) -> f64,
    /// Nanoseconds it takes to make one, when that is worth counting.
    pub once: fn(&Reach) -> f64,
    /// Bytes one holds, when that is worth counting; a render is refused when
    /// they add up to more than [`crate::MOST_HELD`].
    pub memory: fn(&Reach) -> f64,
    /// Something worth telling about its settings in a performance of so many
    /// beats that is played round.
    pub notice: fn(&Reach, f64) -> Option<String>,
    /// Makes one.
    pub make: fn(&Setup) -> Box<dyn Module>,
}

struct Silent;
impl Module for Silent {
    fn run(&mut self, io: &mut Io) {
        *io.out = Buf::ZERO;
    }
}

impl ModuleDef {
    /// What a definition starts from: `ModuleDef { id: "x", ..,
    /// ..ModuleDef::blank() }`. A mono audio module of a voice with no
    /// inputs that never ends and gives silence.
    pub fn blank() -> Self {
        ModuleDef {
            id: "blank",
            version: 1,
            group: "other",
            scope: Scope::Voice,
            output: Signal::Audio,
            summary: "",
            inputs: Vec::new(),
            params: Vec::new(),
            channels: |_| 1,
            ends: Ends::Never,
            tied_strikes: |_| false,
            settles: |_| 0.0,
            latency: |_| 0.0,
            turns: |_| None,
            cost: |_| 10.0,
            once: |_| 0.0,
            memory: |_| 0.0,
            notice: |_, _| None,
            make: |_| Box::new(Silent),
        }
    }

    /// Everything about it, as an agent reads it.
    pub fn describe(&self) -> Value {
        let params: Vec<Value> = self
            .params
            .iter()
            .map(|p| {
                let mut o = Map::new();
                o.insert("id".into(), json!(p.id));
                match &p.holds {
                    Holds::Number {
                        min,
                        max,
                        default,
                        unit,
                        scale,
                        whole,
                    } => {
                        o.insert("min".into(), json!(min));
                        o.insert("max".into(), json!(max));
                        o.insert("default".into(), json!(default));
                        if !unit.is_empty() {
                            o.insert("unit".into(), json!(unit));
                        }
                        if *whole {
                            o.insert("whole".into(), json!(true));
                        }
                        if *scale == Scale::Log {
                            o.insert("modulate_in".into(), json!("octaves"));
                        }
                    }
                    Holds::Choice { options, default } => {
                        o.insert("options".into(), json!(options));
                        o.insert("default".into(), json!(default));
                    }
                    Holds::Switch { default } => {
                        o.insert("default".into(), json!(default));
                    }
                    Holds::Points { min, max, default } => {
                        o.insert(
                            "points".into(),
                            json!({"at": "0 or more", "value": [min, max], "curve": Curve::NAMES}),
                        );
                        let d: Vec<Value> = default
                            .iter()
                            .map(|(a, v)| json!({"at": a, "value": v}))
                            .collect();
                        o.insert("default".into(), json!(d));
                    }
                    Holds::Partials => {
                        o.insert(
                            "partials".into(),
                            json!({"ratio": Partial::RATIO, "level_db": Partial::LEVEL_DB, "decay_s": Partial::DECAY_S, "slow_s": Partial::DECAY_S, "slow_db": Partial::SLOW_DB, "most": limits::PARTIALS}),
                        );
                        o.insert("default".into(), json!([]));
                    }
                    Holds::Tables => {
                        let list = |(a, b): (f64, f64)| json!({"list_of": [a, b]});
                        o.insert("tables".into(), json!({
                            "key": "required: a note name",
                            "velocity": "0 to 1; 1",
                            "level_db": list(Partial::LEVEL_DB),
                            "ratio": list(Partial::RATIO),
                            "decay_s": list(Partial::DECAY_S),
                            "slow_s": list(Partial::DECAY_S),
                            "slow_db": list(Partial::SLOW_DB),
                            "columns": "`level_db` is required; the others are as long as it, in every table or in none",
                            "most": limits::TABLES,
                            "most_partials": limits::PARTIALS,
                        }));
                        o.insert("default".into(), json!([]));
                    }
                    Holds::Frames => {
                        o.insert("frames".into(), json!({
                            "level_db": {"list_of": Frame::LEVEL_DB, "is": "the levels of partials 1, 2, 3 and on; -96 is silent"},
                            "partial": {"list_of": Frame::PARTIAL, "is": "the partials that `level_db` is of, when not 1, 2, 3 and on"},
                            "tilt_db": {"range": Frame::TILT_DB, "is": "every partial, falling so many dB an octave, -6 a saw; `level_db` is then added to it"},
                            "points": {"list_of": ["place in the cycle, 0 to 1, rising", "value, -1 to 1"], "is": "one cycle drawn in straight lines; two points at one place are a jump; `level_db` and `tilt_db` are added to its partials"},
                            "position": {"range": Frame::POSITION, "is": "where the frame lies, rising, in every frame or in none; equally far apart when left out"},
                            "needs": "`level_db`, `tilt_db` or `points`",
                            "most": limits::FRAMES,
                            "most_partials": limits::FRAME_LIST,
                            "most_points": limits::FRAME_LIST,
                        }));
                        o.insert("default".into(), json!([]));
                    }
                    Holds::Zones => {
                        o.insert("zones".into(), json!({
                            "sample": format!("required: {}", crate::sample::NAME),
                            "root": "the key that plays it as recorded, a note name; C4",
                            "tune_cents": Zone::TUNE_CENTS,
                            "keys": "[lowest, highest] as note names; every key",
                            "velocity": "[above, up to], 0 to 1; [0, 1]",
                            "level_db": Zone::LEVEL_DB,
                            "loop": {"start": "frame of the file", "end": "the frame after the last", "crossfade": "frames, up to start and end - start; 0"},
                            "most": limits::ZONES,
                        }));
                    }
                }
                o.insert("moves".into(), json!(p.moves));
                if p.audio_rate {
                    o.insert("audio_rate".into(), json!(true));
                }
                o.insert("help".into(), json!(p.help));
                Value::Object(o)
            })
            .collect();
        json!({
            "type": self.id,
            "version": self.version,
            "group": self.group,
            "scope": self.scope,
            "output": self.output,
            "summary": self.summary,
            "inputs": self.inputs,
            "params": params,
        })
    }
}

/// A set of module types, and the recordings a `sampler` can play.
pub struct Registry {
    defs: Vec<ModuleDef>,
    pub(crate) samples: Samples,
}

impl Registry {
    /// An empty set.
    pub fn empty() -> Self {
        Registry {
            defs: Vec::new(),
            samples: Samples::default(),
        }
    }

    /// The modules of this crate.
    pub fn standard() -> Self {
        let mut r = Self::empty();
        for d in crate::modules::all() {
            r.register(d).expect("the standard modules are well formed");
        }
        r
    }

    /// Adds a module type. Nothing else has to know: validation, the
    /// catalogue and rendering read it from here. An error says what is wrong
    /// with the definition.
    pub fn register(&mut self, d: ModuleDef) -> Result<(), String> {
        let fail = |m: String| Err(format!("module {}: {m}", d.id));
        if !valid_id(d.id) {
            return fail("the id must be lower-case letters, digits and _".into());
        }
        if self.get(d.id).is_some() {
            return fail("the id is taken".into());
        }
        for (i, p) in d.params.iter().enumerate() {
            if !valid_id(p.id) || d.params[..i].iter().any(|q| q.id == p.id) {
                return fail(format!("parameter {} is misnamed or given twice", p.id));
            }
            let good = match &p.holds {
                Holds::Number {
                    min,
                    max,
                    default,
                    scale,
                    ..
                } => {
                    min < max
                        && (min..=max).contains(&default)
                        && (*scale == Scale::Linear || *min > 0.0)
                }
                Holds::Choice { options, default } => options.contains(default),
                Holds::Switch { .. }
                | Holds::Partials
                | Holds::Tables
                | Holds::Frames
                | Holds::Zones => true,
                Holds::Points { min, max, default } => {
                    !default.is_empty() && default.iter().all(|(_, v)| (min..=max).contains(&v))
                }
            };
            if !good {
                return fail(format!("the range or default of {} is wrong", p.id));
            }
            if p.audio_rate
                && !(p.moves == Moves::Always && matches!(p.holds, Holds::Number { .. }))
            {
                return fail(format!(
                    "audio cannot move {}, which does not always move",
                    p.id
                ));
            }
            if p.audio_rate && d.scope == Scope::Shared {
                return fail(format!(
                    "audio cannot move {}, as the module stands after the voices",
                    p.id
                ));
            }
        }
        for (i, p) in d.inputs.iter().enumerate() {
            if !valid_id(p.id) || d.inputs[..i].iter().any(|q| q.id == p.id) {
                return fail(format!("input {} is misnamed or given twice", p.id));
            }
        }
        if d.output == Signal::Control && d.inputs.iter().any(|p| p.signal == Signal::Audio) {
            return fail(
                "a control module cannot read audio: controls run before the sound".into(),
            );
        }
        if let Ends::With(port) = d.ends {
            if !d.inputs.iter().any(|p| p.id == port) {
                return fail(format!("it ends with {port}, which is no input"));
            }
        }
        self.defs.push(d);
        Ok(())
    }

    /// A module type by id.
    pub fn get(&self, id: &str) -> Option<&ModuleDef> {
        self.defs.iter().find(|d| d.id == id)
    }

    /// All of them, in the order they were added.
    pub fn all(&self) -> &[ModuleDef] {
        &self.defs
    }

    /// The short catalogue: a line a module, by group.
    pub fn catalog(&self) -> Value {
        let mut groups = Map::new();
        for d in &self.defs {
            let line = json!({
                "type": d.id,
                "scope": d.scope,
                "summary": d.summary,
            });
            groups
                .entry(d.group)
                .or_insert_with(|| json!([]))
                .as_array_mut()
                .expect("a list")
                .push(line);
        }
        Value::Object(groups)
    }
}

/// Lower-case letters, digits and `_`, starting with a letter.
pub(crate) fn valid_id(s: &str) -> bool {
    s.len() <= crate::patch::limits::NAME
        && s.starts_with(|c: char| c.is_ascii_lowercase())
        && s.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}
