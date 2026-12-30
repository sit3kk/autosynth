//! The patch as data: an [`Instrument`] (the timbre) and a [`Performance`]
//! (what it plays). Both are plain serde types; the meaning of a module's
//! parameters is in the [registry](crate::registry), not here.

use crate::issue::Rejected;
use serde::{de, Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

/// The version of the instrument format this crate writes and the newest it
/// reads.
pub const FORMAT: u32 = 1;

/// Hard limits on a patch, checked before anything is allocated for audio.
pub mod limits {
    /// Nodes of the voice graph.
    pub const VOICE_NODES: usize = 24;
    /// Nodes of the shared graph.
    pub const SHARED_NODES: usize = 16;
    /// Buses beside `voice_out`.
    pub const VOICE_BUSES: usize = 4;
    /// Sources summed into one input.
    pub const INPUTS_PER_PORT: usize = 8;
    /// Modulation routes.
    pub const MODULATIONS: usize = 64;
    /// Macros.
    pub const MACROS: usize = 16;
    /// Parameters one macro moves.
    pub const MACRO_MAPS: usize = 12;
    /// Automation lanes.
    pub const LANES: usize = 32;
    /// Points of one automation lane or envelope.
    pub const POINTS: usize = 512;
    /// Partials of one source.
    pub const PARTIALS: usize = 128;
    /// Lists of partials of one source.
    pub const TABLES: usize = 128;
    /// Frames of one wavetable.
    pub const FRAMES: usize = 32;
    /// Levels, or points, of one frame.
    pub const FRAME_LIST: usize = 256;
    /// Zones of one sampler.
    pub const ZONES: usize = 512;
    /// Notes.
    pub const NOTES: usize = 1024;
    /// The highest `string` of a note.
    pub const STRINGS: u32 = 32;
    /// How far a note bends, in semitones, up or down.
    pub const BEND: f64 = 24.0;
    /// Trigger times.
    pub const TRIGGERS: usize = 1024;
    /// Voices at once.
    pub const POLYPHONY: u32 = 32;
    /// Length in bars.
    pub const BARS: u32 = 64;
    /// Length in beats.
    pub const BEATS: u32 = 256;
    /// Length in seconds.
    pub const SECONDS: f64 = 120.0;
    /// Tempo.
    pub const BPM: (f64, f64) = (40.0, 300.0);
    /// Level of the performance in dB.
    pub const GAIN_DB: (f64, f64) = (-60.0, 0.0);
    /// Output rates.
    pub const RATES: (u32, u32) = (22_050, 192_000);
    /// Frames of one render at the engine's rate (length times rate times
    /// oversampling).
    pub const ENGINE_FRAMES: u64 = 12_000_000;
    /// Longest identifier or name.
    pub const NAME: usize = 64;
}

/// A timbre: a voice graph, an optional graph after the voices are summed,
/// modulation, and macros. It holds no notes, tempo or key.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Instrument {
    /// The format version, 1.
    #[serde(default = "one")]
    pub format: u32,
    /// A name for people.
    #[serde(default)]
    pub name: String,
    /// How notes become voices.
    #[serde(default)]
    pub voice: Voice,
    /// The graph of one voice.
    pub voice_nodes: Vec<Node>,
    /// The voice node whose audio is the voice.
    pub voice_out: String,
    /// More outputs of the voice, each a name and a voice node; the shared
    /// graph reads the sum over the voices as `voices.<name>`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub voice_buses: BTreeMap<String, String>,
    /// The graph after the sum of the voices, which it reads as `voices`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shared_nodes: Vec<Node>,
    /// The output: a shared node, or `voices` (the default).
    #[serde(default = "voices")]
    pub out: String,
    /// Modulation routes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub modulation: Vec<Route>,
    /// Named controls over several parameters.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub macros: Vec<Macro>,
    /// The factor the whole graph is oversampled by: 1, 2 or 4.
    #[serde(default = "two")]
    pub oversample: u32,
    /// What happens to sound past the end.
    #[serde(default)]
    pub tail: Tail,
    /// What happens to a level over -1 dBFS.
    #[serde(default)]
    pub guard: Guard,
}

fn one() -> u32 {
    1
}
fn two() -> u32 {
    2
}
fn voices() -> String {
    "voices".into()
}
fn yes() -> f64 {
    1.0
}

/// Sound past the end of the performance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tail {
    /// In a loop it rings over the seam into the start, as it does when the
    /// loop is played round; in a one-shot it fades out at the end.
    #[default]
    Ring,
    /// It is faded out in the last 5 ms, in a loop too.
    Cut,
}

/// The output guard.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Guard {
    /// Linear up to -3 dBFS, bent smoothly to stay under -1 dBFS above it.
    #[default]
    Soft,
    /// Nothing is changed; a peak over 0 dBFS is reported.
    Off,
}

/// How notes become voices.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Voice {
    /// One voice, or one a note.
    pub mode: VoiceMode,
    /// The most voices at once in `poly`; the one released longest ago, or
    /// else the oldest, gives way.
    pub polyphony: u32,
    /// In `mono`: a note that starts while the one before is held does not
    /// start the envelopes again.
    pub legato: bool,
    /// In `mono`: the time of a glide.
    pub glide_ms: f64,
    /// In `mono`: which notes glide.
    pub glide: Glide,
}

impl Default for Voice {
    fn default() -> Self {
        Voice {
            mode: VoiceMode::Poly,
            polyphony: 8,
            legato: false,
            glide_ms: 0.0,
            glide: Glide::Overlap,
        }
    }
}

/// One voice or many.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VoiceMode {
    /// A voice a note.
    Poly,
    /// One voice for all the notes.
    Mono,
}

/// Which notes of a mono voice glide from the one before.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Glide {
    /// Those that start while the one before is held, and those with `slide`.
    Overlap,
    /// Every note that finds the voice still sounding.
    Always,
    /// Only those with `slide`.
    Slide,
}

/// One module of a graph.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Node {
    /// Its name in this instrument.
    pub id: String,
    /// The module type, an id of the registry.
    #[serde(rename = "type")]
    pub kind: String,
    /// The module version it was made with; the registry's when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<u32>,
    /// What each input port reads.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub inputs: BTreeMap<String, Sources>,
    /// The parameters that are not at their defaults.
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    pub params: Map<String, Value>,
}

/// The sources of a port, summed. Read from a node id, an object, or a list
/// of either; written as a list of objects.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(transparent)]
pub struct Sources(pub Vec<Source>);

/// One source of a port.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Source {
    /// A node id, `voices` or `voices.<bus>` in the shared graph, or
    /// `note.<name>` for a control port of the voice graph.
    pub from: String,
    /// Its level.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub gain_db: f64,
}

fn is_zero(x: &f64) -> bool {
    *x == 0.0
}

impl<'de> Deserialize<'de> for Sources {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let item = |v: Value| -> Result<Source, D::Error> {
            match v {
                Value::String(from) => Ok(Source { from, gain_db: 0.0 }),
                Value::Object(_) => Source::deserialize(v).map_err(de::Error::custom),
                other => Err(de::Error::custom(format!(
                    "{other} is not a source; give a node id, {{\"from\": id, \"gain_db\": x}}, or a list of them"
                ))),
            }
        };
        Ok(Sources(match Value::deserialize(d)? {
            Value::Array(a) => a.into_iter().map(item).collect::<Result<_, _>>()?,
            v => vec![item(v)?],
        }))
    }
}

/// One modulation: a control signal added to a parameter.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Route {
    /// A control node, or `note.velocity`, `note.accent`, `note.key`,
    /// `note.random`, `note.gate`.
    pub from: String,
    /// `node.param`.
    pub to: String,
    /// How far a source at 1 moves the parameter: octaves when its scale is
    /// logarithmic, its own unit otherwise.
    pub amount: f64,
    /// A second control signal that scales this one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via: Option<String>,
}

/// A named control from 0 to 1 over several parameters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Macro {
    /// Its name, as `Brightness`.
    pub name: String,
    /// What it does, for the one who turns it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub help: String,
    /// Where it stands when the performance does not say.
    pub default: f64,
    /// The parameters it sets.
    pub maps: Vec<MacroMap>,
}

/// One parameter a macro sets.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MacroMap {
    /// `node.param`.
    pub to: String,
    /// The parameter's value with the macro at 0.
    pub min: f64,
    /// Its value with the macro at 1; below `min` to turn it the other way.
    pub max: f64,
    /// Bends the way between: the macro is raised to this power.
    #[serde(default = "yes")]
    pub curve: f64,
}

/// What the instrument plays: length, tempo, key, notes, and how controls
/// move in musical time.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Performance {
    /// The length in 4/4 bars; give this or `beats`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bars: Option<u32>,
    /// The length in beats.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub beats: Option<u32>,
    /// Whether it is played round; true with `bars` and false with `beats`
    /// when left out.
    #[serde(default, rename = "loop", skip_serializing_if = "Option::is_none")]
    pub looped: Option<bool>,
    /// Tempo.
    pub bpm: f64,
    /// The key that `degree` is read in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<Key>,
    /// The seed of everything random.
    #[serde(default)]
    pub seed: u32,
    /// The level, before the guard.
    #[serde(default)]
    pub gain_db: f64,
    /// The notes.
    #[serde(default)]
    pub notes: Vec<Note>,
    /// Where the macros stand.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub macros: BTreeMap<String, f64>,
    /// Movement in musical time.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub automation: Vec<Lane>,
    /// Times in beats that a module can take as events (`duck`), such as
    /// where another part's kick falls.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub triggers: Vec<f64>,
}

/// One automated target.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lane {
    /// `node.param`, or `macro.<name>`.
    pub target: String,
    /// The points, in order of `beat`.
    pub points: Vec<LanePoint>,
    /// How long a jump takes; 0 keeps it sharp.
    #[serde(default = "five")]
    pub smooth_ms: f64,
}

fn five() -> f64 {
    5.0
}

/// One point of a lane.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LanePoint {
    /// Where it is, from the start.
    pub beat: f64,
    /// The value there, in the target's own unit.
    pub value: f64,
    /// The way to the next point.
    #[serde(default, skip_serializing_if = "Curve::is_linear")]
    pub curve: Curve,
}

/// One point of an envelope held by a module's `points` parameter.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EnvPoint {
    /// When it is reached, in the module's unit, from its start.
    pub at: f64,
    /// The value there.
    pub value: f64,
    /// The way to the next point.
    #[serde(default, skip_serializing_if = "Curve::is_linear")]
    pub curve: Curve,
}

/// One partial of a module's `partials` parameter.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Partial {
    /// Its frequency, in times the pitch.
    pub ratio: f64,
    /// Its level; at 0 it is as loud as a sine `osc`.
    #[serde(default)]
    pub level_db: f64,
    /// How long it takes to its level, in a straight line; it falls from
    /// there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attack_ms: Option<f64>,
    /// How long it rings, to -60 dB, in place of what the module gives it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decay_s: Option<f64>,
    /// How long its slow part rings, to 60 dB under where that starts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slow_s: Option<f64>,
    /// Where the slow part starts, against `level_db`; the rest of the level
    /// rings for `decay_s`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slow_db: Option<f64>,
}

/// One list of a module's `tables` parameter: the partials of one key at one
/// velocity, a column for each field of [`Partial`]. A column that is empty
/// is left out.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PartialTable {
    /// The key it was taken at.
    pub key: NoteName,
    /// The velocity it was taken at.
    #[serde(default = "PartialTable::loudest")]
    pub velocity: f64,
    /// The levels: as many as there are partials.
    pub level_db: Vec<f64>,
    /// The ratios; 1, 2, 3 and on when left out.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ratio: Vec<f64>,
    /// How long they take to their levels; no time when left out.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attack_ms: Vec<f64>,
    /// How long they ring; as the module says when left out.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub decay_s: Vec<f64>,
    /// How long their slow parts ring.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub slow_s: Vec<f64>,
    /// Where the slow parts start, against `level_db`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub slow_db: Vec<f64>,
}

impl PartialTable {
    fn loudest() -> f64 {
        1.0
    }

    /// Its columns by name, each with its range.
    pub(crate) fn columns(&self) -> [(&'static str, &[f64], (f64, f64)); 6] {
        [
            ("level_db", &self.level_db, Partial::LEVEL_DB),
            ("ratio", &self.ratio, Partial::RATIO),
            ("attack_ms", &self.attack_ms, Partial::ATTACK_MS),
            ("decay_s", &self.decay_s, Partial::DECAY_S),
            ("slow_s", &self.slow_s, Partial::DECAY_S),
            ("slow_db", &self.slow_db, Partial::SLOW_DB),
        ]
    }

    /// One of its partials, from 0.
    pub(crate) fn partial(&self, k: usize) -> Option<Partial> {
        Some(Partial {
            level_db: *self.level_db.get(k)?,
            ratio: self.ratio.get(k).copied().unwrap_or(k as f64 + 1.0),
            attack_ms: self.attack_ms.get(k).copied(),
            decay_s: self.decay_s.get(k).copied(),
            slow_s: self.slow_s.get(k).copied(),
            slow_db: self.slow_db.get(k).copied(),
        })
    }

    /// Bytes it takes.
    pub(crate) fn bytes(&self) -> usize {
        let numbers: usize = self.columns().iter().map(|(_, x, _)| x.len()).sum();
        size_of::<Self>() + 8 * numbers
    }
}

/// One frame of a module's `frames` parameter: a single cycle, by the levels of
/// its partials, by points, or both. An empty list is left out.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Frame {
    /// Where it lies in the bank; equally far from its neighbours when left
    /// out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<f64>,
    /// The levels of its partials. With `tilt_db` or `points` they are added
    /// to the partials of those; else what is not listed is silent.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub level_db: Vec<f64>,
    /// Which partials the levels are of; 1, 2, 3 and on when left out.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub partial: Vec<u32>,
    /// All partials, falling by this an octave.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tilt_db: Option<f64>,
    /// The cycle in straight lines: place and value of each end.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub points: Vec<[f64; 2]>,
}

impl Frame {
    /// Range of `position`.
    pub const POSITION: (f64, f64) = (0.0, 1.0);
    /// Range of `level_db`; at the bottom it is silent.
    pub const LEVEL_DB: (f64, f64) = (-96.0, 48.0);
    /// Range of `partial`; no higher one is heard whole.
    pub const PARTIAL: (u32, u32) = (1, 512);
    /// Range of `tilt_db`.
    pub const TILT_DB: (f64, f64) = (-24.0, 0.0);
    /// Range of the value of a point.
    pub const VALUE: (f64, f64) = (-1.0, 1.0);
}

/// A key by its name: `C4`, `F#2`, `Bb3`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct NoteName(pub i32);

impl TryFrom<String> for NoteName {
    type Error = String;

    fn try_from(s: String) -> Result<Self, String> {
        let wrong = || format!("\"{s}\" is not a note name such as C4, F#2 or Bb3");
        named(&s).map(NoteName).ok_or_else(wrong)
    }
}

impl From<NoteName> for String {
    fn from(k: NoteName) -> String {
        const NAMES: [&str; 12] = [
            "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
        ];
        let name = NAMES[k.0.rem_euclid(12) as usize];
        format!("{name}{}", k.0.div_euclid(12) - 1)
    }
}

/// One zone of a sampler's `zones` parameter: a recording and the notes that
/// play it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Zone {
    /// The name of the recording.
    pub sample: String,
    /// The key that plays it as it was recorded.
    #[serde(default = "Zone::c4")]
    pub root: NoteName,
    /// Fine tuning.
    #[serde(default)]
    pub tune_cents: f64,
    /// The lowest and the highest key; every key when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keys: Option<[NoteName; 2]>,
    /// The velocities: above the first, up to the second. A first of 0 takes
    /// 0 in.
    #[serde(default = "Zone::any")]
    pub velocity: [f64; 2],
    /// Its level.
    #[serde(default)]
    pub level_db: f64,
    /// What is repeated while the voice sounds.
    #[serde(default, rename = "loop", skip_serializing_if = "Option::is_none")]
    pub looped: Option<ZoneLoop>,
}

/// The loop of a zone, in frames of the recording.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ZoneLoop {
    /// The first frame.
    pub start: u32,
    /// The frame after the last.
    pub end: u32,
    /// Frames before `end` that fade into those before `start`.
    #[serde(default)]
    pub crossfade: u32,
}

impl Zone {
    /// Range of `tune_cents`.
    pub const TUNE_CENTS: (f64, f64) = (-1200.0, 1200.0);
    /// Range of `level_db`.
    pub const LEVEL_DB: (f64, f64) = (-60.0, 24.0);

    fn c4() -> NoteName {
        NoteName(60)
    }

    fn any() -> [f64; 2] {
        [0.0, 1.0]
    }

    /// Whether a key plays it, at some velocity.
    pub(crate) fn on(&self, key: i32) -> bool {
        self.keys.is_none_or(|[a, b]| (a.0..=b.0).contains(&key))
    }

    /// Whether a note plays it.
    pub(crate) fn takes(&self, key: i32, velocity: f64) -> bool {
        let [a, b] = self.velocity;
        self.on(key) && velocity <= b && (velocity > a || a == 0.0)
    }

    /// Frames of the recording in a second of the note, for one of `rate`.
    pub(crate) fn speed(&self, rate: f64, hz: f64, tune_st: f64) -> f64 {
        let root = midi_hz(f64::from(self.root.0));
        rate * hz / root * ((tune_st + self.tune_cents * 0.01) / 12.0).exp2()
    }
}

impl Partial {
    /// Range of `ratio`.
    pub const RATIO: (f64, f64) = (0.01, 256.0);
    /// Range of `level_db`.
    pub const LEVEL_DB: (f64, f64) = (-96.0, 0.0);
    /// Range of `attack_ms`.
    pub const ATTACK_MS: (f64, f64) = (0.0, 10_000.0);
    /// Range of `decay_s`; at the top it holds.
    pub const DECAY_S: (f64, f64) = (0.01, 100.0);
    /// Range of `slow_db`; that of `slow_s` is the one of `decay_s`.
    pub const SLOW_DB: (f64, f64) = (-96.0, 0.0);

    /// One at a ratio, at full level and with the decay of the module.
    pub fn at(ratio: f64) -> Self {
        Partial {
            ratio,
            level_db: 0.0,
            attack_ms: None,
            decay_s: None,
            slow_s: None,
            slow_db: None,
        }
    }

    /// The seconds until it is at its level.
    pub(crate) fn attack_s(&self) -> f64 {
        self.attack_ms.unwrap_or(0.0) / 1000.0
    }

    /// The share of the slow part at the start, 0 without one.
    pub(crate) fn share(&self) -> f64 {
        match self.slow_s {
            Some(_) => crate::dsp::db(self.slow_db.unwrap_or(0.0)),
            None => 0.0,
        }
    }

    /// Whether a decay is at the top; a logarithm and back leaves it just
    /// under.
    pub(crate) fn holds(decay_s: f64) -> bool {
        decay_s > Self::DECAY_S.1 * 0.999
    }
}

/// The way from one point to the next.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Curve {
    /// A straight line (in octaves on a logarithmic parameter).
    #[default]
    Linear,
    /// Slow first, then fast.
    EaseIn,
    /// Fast first, then slow.
    EaseOut,
    /// Slow at both ends.
    Smooth,
    /// The value stays until the next point.
    Hold,
}

impl Curve {
    /// Every curve, by name.
    pub const NAMES: &'static [&'static str] = &["linear", "ease_in", "ease_out", "smooth", "hold"];

    fn is_linear(&self) -> bool {
        *self == Curve::Linear
    }

    /// The curve at `t` from 0 to 1.
    pub fn at(self, t: f64) -> f64 {
        match self {
            Curve::Linear => t,
            Curve::EaseIn => t * t * t,
            Curve::EaseOut => 1.0 - (1.0 - t).powi(3),
            Curve::Smooth => t * t * (3.0 - 2.0 * t),
            Curve::Hold => 0.0,
        }
    }
}

/// A key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Key {
    /// The root.
    pub root: Root,
    /// The mode.
    pub mode: Mode,
}

/// A root, spelled with a sharp or a flat.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[allow(missing_docs)]
pub enum Root {
    C,
    #[serde(rename = "C#")]
    Cs,
    Db,
    D,
    #[serde(rename = "D#")]
    Ds,
    Eb,
    E,
    F,
    #[serde(rename = "F#")]
    Fs,
    Gb,
    G,
    #[serde(rename = "G#")]
    Gs,
    Ab,
    A,
    #[serde(rename = "A#")]
    As,
    Bb,
    B,
}

impl Root {
    fn semitone(self) -> i32 {
        use Root::*;
        match self {
            C => 0,
            Cs | Db => 1,
            D => 2,
            Ds | Eb => 3,
            E => 4,
            F => 5,
            Fs | Gb => 6,
            G => 7,
            Gs | Ab => 8,
            A => 9,
            As | Bb => 10,
            B => 11,
        }
    }
}

/// A mode of seven degrees.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[allow(missing_docs)]
pub enum Mode {
    Major,
    Minor,
    Dorian,
    Phrygian,
    Lydian,
    Mixolydian,
    Locrian,
}

impl Mode {
    fn steps(self) -> [i32; 7] {
        match self {
            Mode::Major => [0, 2, 4, 5, 7, 9, 11],
            Mode::Minor => [0, 2, 3, 5, 7, 8, 10],
            Mode::Dorian => [0, 2, 3, 5, 7, 9, 10],
            Mode::Phrygian => [0, 1, 3, 5, 7, 8, 10],
            Mode::Lydian => [0, 2, 4, 6, 7, 9, 11],
            Mode::Mixolydian => [0, 2, 4, 5, 7, 9, 10],
            Mode::Locrian => [0, 1, 3, 5, 6, 8, 10],
        }
    }
}

/// One note.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Note {
    /// The bar it starts in, from 0.
    pub bar: u32,
    /// The beat in that bar, from 0 to below 4.
    pub beat: f64,
    /// How long it is held.
    pub length_beats: f64,
    /// The scale degree in the key, 1 to 21; this or `note`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub degree: Option<i32>,
    /// The octave of a degree, -1 to 8 (3 when left out; C4 is middle C).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub octave: Option<i32>,
    /// A note by name: `A1`, `C#2`, `Bb0`; A4 is 440 Hz.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// How hard it is hit, above 0 to 1.
    #[serde(default = "yes")]
    pub velocity: f64,
    /// How much it is accented, 0 to 1: a second control of its own, read by
    /// `note.accent`.
    #[serde(
        default,
        skip_serializing_if = "is_zero",
        deserialize_with = "number_or_switch"
    )]
    pub accent: f64,
    /// In a mono voice: slid into from the note before, which is held until
    /// this one starts; the envelopes do not start again. In `poly` the same
    /// on one `string`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub slide: bool,
    /// In `poly`: the string it is played on. A string sounds one note at a
    /// time, so a note stops the one before on it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub string: Option<u32>,
    /// How its pitch moves: `beat` from its start, `value` in semitones.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bend: Vec<LanePoint>,
}

/// `true` is a full accent.
fn number_or_switch<'de, D: de::Deserializer<'de>>(d: D) -> Result<f64, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged, expecting = "expected a number from 0 to 1")]
    enum Either {
        Number(f64),
        Switch(bool),
    }
    Ok(match Either::deserialize(d)? {
        Either::Number(x) => x,
        Either::Switch(on) => f64::from(u8::from(on)),
    })
}

/// The octave of a degree that names none.
pub const DEFAULT_OCTAVE: i32 = 3;

/// The pitch of a note as a MIDI number, or what is wrong, at a field.
pub fn pitch(n: &Note, key: Option<&Key>) -> Result<i32, (&'static str, String)> {
    let midi = match (&n.note, n.degree) {
        (Some(_), Some(_)) => return Err(("note", "give note or degree, not both".into())),
        (None, None) => return Err(("note", "give the pitch: note, or degree with key".into())),
        (Some(name), None) => {
            if n.octave.is_some() {
                return Err((
                    "octave",
                    "octave goes with degree; a note names its own".into(),
                ));
            }
            named(name).ok_or((
                "note",
                format!("\"{name}\" is not a note name such as A1, C#2 or Bb0"),
            ))?
        }
        (None, Some(d)) => {
            let key = key.ok_or(("degree", "a degree needs key".to_string()))?;
            if !(1..=21).contains(&d) {
                return Err(("degree", format!("{d} is out of range 1 to 21")));
            }
            let o = n.octave.unwrap_or(DEFAULT_OCTAVE);
            if !(-1..=8).contains(&o) {
                return Err(("octave", format!("{o} is out of range -1 to 8")));
            }
            let i = d - 1;
            12 * (o + 1 + i / 7) + key.root.semitone() + key.mode.steps()[(i % 7) as usize]
        }
    };
    let hz = midi_hz(f64::from(midi));
    if !(16.0..=8000.0).contains(&hz) {
        return Err(("note", format!("{hz:.1} Hz is out of range 16 to 8000 Hz")));
    }
    Ok(midi)
}

fn named(s: &str) -> Option<i32> {
    let mut c = s.chars();
    let base = match c.next()? {
        'C' => 0,
        'D' => 2,
        'E' => 4,
        'F' => 5,
        'G' => 7,
        'A' => 9,
        'B' => 11,
        _ => return None,
    };
    let rest = c.as_str();
    let (acc, oct) = match rest.chars().next()? {
        '#' => (1, &rest[1..]),
        'b' => (-1, &rest[1..]),
        _ => (0, rest),
    };
    let oct: i32 = oct.parse().ok()?;
    (-1..=9).contains(&oct).then(|| 12 * (oct + 1) + base + acc)
}

/// The frequency of a MIDI number, A4 (69) at 440 Hz.
pub fn midi_hz(midi: f64) -> f64 {
    440.0 * ((midi - 69.0) / 12.0).exp2()
}

impl Performance {
    /// The length in beats, whichever way it is given; 0 when it is not.
    pub fn total_beats(&self) -> u32 {
        self.beats
            .unwrap_or_else(|| self.bars.unwrap_or(0).saturating_mul(4))
    }

    /// Whether it is played round.
    pub fn is_loop(&self) -> bool {
        self.looped.unwrap_or(self.beats.is_none())
    }

    /// The length in seconds.
    pub fn seconds(&self) -> f64 {
        f64::from(self.total_beats()) * 60.0 / self.bpm
    }
}

/// Reads a value of this crate's types from JSON, the path of an error under
/// `root`.
pub fn from_value<T: de::DeserializeOwned>(root: &str, v: &Value) -> Result<T, Rejected> {
    serde_path_to_error::deserialize(v).map_err(|e| {
        let at = e.path().to_string();
        let inner = e.inner().to_string();
        let mut path = root.to_string();
        let mut add = |seg: &str| {
            if !seg.is_empty() && seg != "." {
                if !path.is_empty() && !seg.starts_with('[') {
                    path.push('.');
                }
                path.push_str(seg);
            }
        };
        add(&at);
        if let Some(f) = inner
            .split("missing field `")
            .nth(1)
            .and_then(|r| r.split('`').next())
        {
            add(f);
        }
        // Rust's names of types mean nothing to who wrote the JSON.
        let plain = [
            ("expected f64", "expected a number"),
            ("expected u32", "expected a whole number from 0"),
            ("expected i32", "expected a whole number"),
            ("expected a sequence", "expected a list"),
            ("expected a map", "expected an object"),
        ]
        .iter()
        .fold(inner, |s, (a, b)| s.replace(a, b));
        let plain = match plain.split_once("expected struct ") {
            Some((a, _)) => format!("{a}expected an object"),
            None => plain,
        };
        Rejected::one(path, plain)
    })
}
