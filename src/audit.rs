//! What is likely wrong with a sound: renders a patch in a fixed set of short
//! probes and lists what it finds, each with a figure and its limit.
//!
//! The limits and their reasons are in `docs/audit.md`.

use crate::dsp::{db, fft, prewarp, Svf};
use crate::issue::Rejected;
use crate::measure::{measure, Sound};
use crate::patch::{midi_hz, Curve, Guard, LanePoint, Note, VoiceMode};
use crate::registry::Registry;
use crate::render::{soften, Options, Rendered};
use crate::schedule::{self, LONGEST_RELEASE};
use crate::variant::Patch;
use crate::Plan;
use serde::Serialize;
use std::collections::BTreeSet;

/// How sure a finding is to be unwanted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    /// Can be meant.
    Warning,
    /// Hardly ever meant.
    Fault,
}

/// What a finding is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// A probe could not be rendered.
    Error,
    /// Nothing is heard.
    Silent,
    /// Far quieter than the rest, or than other instruments.
    Quiet,
    /// The guard bends the peaks, or without it they pass full scale.
    Guard,
    /// The pitch is not the note's.
    Pitch,
    /// A burst of highs at the start of a note.
    ClickStart,
    /// A burst of highs where a note is let go.
    ClickEnd,
    /// The sides cancel in mono.
    Mono,
    /// A constant part.
    Dc,
    /// A voice or a tail that does not end by itself.
    Endless,
    /// A macro that changes nothing.
    DeadMacro,
    /// Another level at another sample rate.
    Rate,
}

/// One thing found.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Finding {
    /// Fault or warning.
    pub level: Level,
    /// What it is about.
    pub kind: Kind,
    /// The setting to look at first: `macro.Name`, `node.param`, a node, or
    /// a field of the performance.
    pub path: String,
    /// The probes that show it, the worst first.
    pub at: Vec<String>,
    /// The figure at the worst.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<f64>,
    /// What the figure may be.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit: Option<f64>,
    /// The unit of both.
    #[serde(skip_serializing_if = "str::is_empty")]
    pub unit: &'static str,
    /// What to change.
    pub hint: String,
}

/// Whether the sound follows the notes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Tuning {
    /// Its partials are those of the notes.
    InTune,
    /// They are those of other pitches.
    OutOfTune,
    /// No pitch was found to judge: a drum, a bell, noise, or too short.
    NotTonal,
    /// Probes that would tell were left out.
    NotJudged,
}

/// What an audit found.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Audit {
    /// Whether there is no fault; warnings may be left. None when no fault was
    /// found but probes were left out, so that it is not known.
    pub pass: Option<bool>,
    /// Whether it plays the notes it is given.
    pub tuning: Tuning,
    /// How many probes were rendered.
    pub probes: usize,
    /// Probes left out, as the patch is too heavy to play them all.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub skipped: Vec<String>,
    /// Faults first.
    pub findings: Vec<Finding>,
}

/// Seconds before the first note of a probe, so that its start is seen whole.
const LEAD: f64 = 0.05;
/// Seconds after the last note.
const AFTER: f64 = 0.5;
/// The same where the tail is judged.
const TAIL: f64 = 6.0;
/// The most of the example that is rendered, in seconds.
const EXAMPLE: f64 = 20.0;
const RATE: u32 = 48_000;
const LOW_RATE: u32 = 22_050;
/// The most estimated seconds of work of all probes together.
pub(crate) const MOST_WORK: f64 = 15.0;
/// How long a note is held to see whether its pitch follows the key.
const LONG: f64 = 4.0;

/// A figure of every probe: what may be meant, what hardly is, and how much
/// worse than the sound at rest a macro must make it to be named.
struct Limit {
    kind: Kind,
    warning: f64,
    fault: f64,
    more: f64,
    unit: &'static str,
}

const LIMITS: [Limit; 5] = [
    Limit {
        kind: Kind::Guard,
        warning: 0.5,
        fault: 1.0,
        more: 0.5,
        unit: "dB bent",
    },
    Limit {
        kind: Kind::Mono,
        warning: 4.0,
        fault: 6.0,
        more: 1.0,
        unit: "dB lost in mono",
    },
    Limit {
        kind: Kind::Dc,
        warning: -30.0,
        fault: -30.0,
        more: 3.0,
        unit: "dBFS",
    },
    Limit {
        kind: Kind::ClickStart,
        warning: -30.0,
        fault: f64::INFINITY,
        more: 6.0,
        unit: "dB against the peak",
    },
    Limit {
        kind: Kind::ClickEnd,
        warning: -45.0,
        fault: -45.0,
        more: 6.0,
        unit: "dB against the peak",
    },
];
/// Without the guard any peak over full scale clips.
const CLIPS: Limit = Limit {
    kind: Kind::Guard,
    warning: 0.0,
    fault: 0.0,
    more: 0.5,
    unit: "dBFS",
};
/// How far a click stands out of the highs beside it, dB.
const START_STANDS_OUT: f64 = 12.0;
const END_STANDS_OUT: f64 = 6.0;
/// Loudness of the example, LUFS.
const QUIET: f64 = -32.0;
/// Loudness under the other notes, or the sound at rest, LU.
const QUIETER: f64 = 20.0;
/// Cents off the note.
const OFF: f64 = 15.0;
/// What a macro changes, dB under the sound.
const DEAD: f64 = -40.0;
/// Between the two rates, dB.
const RATES_APART: f64 = 4.5;
/// The least a tail falls in its last 2 s, dB, and the level under which it
/// does not matter, dBFS.
const FALLS: f64 = 3.0;
const TAIL_LEVEL: f64 = -60.0;
/// The longest a tail takes to get there, seconds.
const RINGS: f64 = 12.0;
/// The release that a source has by itself.
const RELEASE: &str = "release_s";
/// The bend that is a fault even where the example does not go, dB.
const FAR_OVER: f64 = 6.0;

#[derive(Clone)]
struct Struck {
    midi: i32,
    /// Seconds from the first note.
    at: f64,
    held: f64,
    velocity: f64,
    string: Option<u32>,
}

struct Heard {
    x: Rendered,
    /// Seconds to the last release.
    off: f64,
    /// What was played, but for the example.
    notes: Vec<Struck>,
    macros: Vec<(String, f64)>,
}

impl Heard {
    fn sound(&self) -> Sound<'_> {
        Sound {
            rate: self.x.rate,
            left: &self.x.left,
            right: &self.x.right,
        }
    }
}

/// The figures of a probe in the order of [`LIMITS`], and its loudness.
struct Figures {
    of: [f64; 5],
    lufs: Option<f64>,
}

struct Auditor<'a> {
    patch: &'a Patch,
    registry: &'a Registry,
    stop: &'a dyn Fn() -> bool,
    probes: usize,
    skipped: Vec<String>,
    /// How much of the example is heard, seconds.
    length: f64,
    /// Estimated seconds that are left.
    work: f64,
    fits: &'a dyn Fn(&Plan, &Options, crate::Cost) -> bool,
    /// The most that a probe can be charged with: a warning where the example
    /// does not say that the sound is meant for it.
    most: Level,
    /// Whether a peak far over the guard is a fault there all the same.
    far: bool,
    /// The source whose own release makes the click that is judged.
    stopped: Option<String>,
    findings: Vec<Finding>,
}

/// The client gave it up.
struct Stopped;

/// Audits a patch; an error when the patch itself is refused.
pub fn audit(patch: &Patch, registry: &Registry) -> Result<Audit, Rejected> {
    audit_until(patch, registry, &|| false).map(|a| a.expect("nothing stops it"))
}

/// The same, unless `stop` says so on the way; then `Ok(None)`.
pub fn audit_until(
    patch: &Patch,
    registry: &Registry,
    stop: &dyn Fn() -> bool,
) -> Result<Option<Audit>, Rejected> {
    audit_limited(patch, registry, stop, &|_, _, _| true)
}

pub(crate) fn audit_limited(
    patch: &Patch,
    registry: &Registry,
    stop: &dyn Fn() -> bool,
    fits: &dyn Fn(&Plan, &Options, crate::Cost) -> bool,
) -> Result<Option<Audit>, Rejected> {
    let plan = patch.plan(registry)?;
    // The example gets half of the work, and is shortened to that.
    let mut length = EXAMPLE;
    let work = |t: f64| plan.estimate(&example_options(patch, t));
    while work(length)?.estimated_seconds > MOST_WORK / 2.0 {
        length /= 2.0;
        if length < 1.0 {
            return Err(Rejected::one(
                "instrument",
                format!(
                    "too heavy to audit: {:.0} s of it are over {:.0} s of work; lower oversample, polyphony, unison or the releases",
                    2.0 * length,
                    MOST_WORK / 2.0
                ),
            ));
        }
    }
    let mut a = Auditor {
        patch,
        registry,
        stop,
        probes: 0,
        skipped: if length < EXAMPLE {
            vec![format!("the example after {length} s")]
        } else {
            Vec::new()
        },
        length,
        work: MOST_WORK,
        fits,
        most: Level::Fault,
        far: true,
        stopped: None,
        findings: Vec::new(),
    };
    let Ok(tuning) = a.run(&plan) else {
        return Ok(None);
    };
    let mut findings = a.findings;
    findings.sort_by_key(|f| (std::cmp::Reverse(f.level), f.kind));
    Ok(Some(Audit {
        pass: if findings.iter().any(|f| f.level == Level::Fault) {
            Some(false)
        } else {
            a.skipped.is_empty().then_some(true)
        },
        tuning,
        probes: a.probes,
        skipped: a.skipped,
        findings,
    }))
}

impl Auditor<'_> {
    fn run(&mut self, plan: &Plan) -> Result<Tuning, Stopped> {
        let level = self.level_path();
        let beat = 60.0 / self.patch.performance.bpm;
        let mut notes: Vec<Struck> = plan
            .notes
            .iter()
            .zip(schedule::held(plan))
            .map(|(n, held)| Struck {
                midi: n.midi,
                at: n.start * beat,
                held,
                velocity: n.velocity,
                string: n.string,
            })
            .collect();
        if notes.is_empty() {
            notes.push(Struck {
                midi: 60,
                at: 0.0,
                held: 1.0,
                velocity: 1.0,
                string: None,
            });
        }
        let most = |f: fn(&Struck) -> f64| notes.iter().map(f).fold(0.0, f64::max);
        let held = most(|n| n.held).clamp(0.4, 1.5);
        let velocity = most(|n| n.velocity);
        let one = |midi: i32, at: f64, held: f64| Struck {
            midi,
            at,
            held,
            velocity,
            string: None,
        };

        // The example.
        if let Some(h) = self.example(&level)? {
            let f = self.judge(&h, &level, "the example", None);
            match f.lufs {
                // What is left out may be the loud part.
                _ if self.length < EXAMPLE => {}
                None => self.silent(&level, "the example"),
                Some(l) if l < QUIET => self.quiet(&level, "the example", l, QUIET, "LUFS"),
                _ => {}
            }
        }

        // One note at a time.
        let mut keys: Vec<i32> = notes.iter().map(|n| n.midi).collect();
        keys.sort_unstable();
        let (lo, hi, mid) = (keys[0], keys[keys.len() - 1], keys[keys.len() / 2]);
        let mut probed = vec![
            lo - 12,
            lo,
            lo + (hi - lo) / 3,
            lo + (hi - lo) * 2 / 3,
            hi,
            hi + 12,
        ];
        probed.dedup();
        probed.retain(|k| (16.0..=8000.0).contains(&midi_hz(f64::from(*k))));
        let mut heard = Vec::new();
        let left_out = self.skipped.len();
        for k in probed {
            let at = format!("note {}", name(k));
            self.most = within((lo..=hi).contains(&k));
            let Some(h) = self.play(&at, &[], &[one(k, 0.0, held)], AFTER, RATE)? else {
                continue;
            };
            let f = self.judge(&h, &level, &at, None);
            heard.push((k, at, f.lufs, partials(&h.sound(), k, heard_at(&h, held))));
        }
        self.most = Level::Fault;
        let mut in_range: Vec<f64> = heard
            .iter()
            .filter(|h| (lo..=hi).contains(&h.0))
            .filter_map(|h| h.2)
            .collect();
        in_range.sort_by(f64::total_cmp);
        let usual = in_range.get(in_range.len() / 2).copied();
        for (k, at, lufs, _) in &heard {
            self.most = within((lo..=hi).contains(k));
            match (lufs, usual) {
                (None, _) => self.silent(&level, at),
                (Some(l), Some(u)) if u - l > QUIETER => {
                    let hint = "this note is far quieter than the others: look at a filter, a resonance or a level that the pitch moves";
                    self.add(
                        Level::Fault,
                        Kind::Quiet,
                        &self.voice_out(),
                        at,
                        Some((l - u, -QUIETER)),
                        "LU against the other notes",
                        hint,
                    );
                }
                _ => {}
            }
        }
        self.most = Level::Fault;
        let long = |midi: i32| Struck {
            midi,
            at: 0.0,
            held: LONG,
            velocity,
            string: None,
        };
        let one_class = keys.iter().all(|k| (k - lo) % 12 == 0);
        let tuning = self.tuning(
            &heard
                .iter()
                .map(|h| (h.1.as_str(), &h.3))
                .collect::<Vec<_>>(),
            &[long(mid + 5), long(mid - 4)],
            one_class,
        )?;
        let tuning = if self.skipped.len() > left_out && tuning != Tuning::OutOfTune {
            Tuning::NotJudged
        } else {
            tuning
        };

        // As many at once as the example holds, and a loud chord.
        let voices = &self.patch.instrument.voice;
        let polyphony = match voices.mode {
            VoiceMode::Mono => 1,
            VoiceMode::Poly => voices.polyphony as usize,
        };
        // A string sounds one note at a time.
        let strings: BTreeSet<Option<u32>> = notes.iter().map(|n| n.string).collect();
        let polyphony = if strings.contains(&None) {
            polyphony
        } else {
            polyphony.min(strings.len())
        };
        let string = strings.first().copied().flatten();
        let phrase: Vec<Struck>;
        if polyphony > 1 {
            let mut chord: Vec<&Struck> = Vec::new();
            for n in &notes {
                let on = |m: &&Struck| m.at <= n.at + 1e-6 && m.at + m.held > n.at + 1e-6;
                let c: Vec<&Struck> = notes.iter().filter(on).collect();
                if c.len() > chord.len() {
                    chord = c;
                }
            }
            chord.truncate(polyphony);
            let first = chord.iter().map(|n| n.at).fold(f64::INFINITY, f64::min);
            phrase = chord
                .iter()
                .map(|n| Struck {
                    velocity: n.velocity,
                    ..one(n.midi, (n.at - first).min(0.5), held)
                })
                .collect();
            let mut keys: Vec<i32> = chord.iter().map(|n| n.midi).collect();
            if keys.len() < 4 {
                keys = [0, 3, 7, 10].map(|k| mid + k).to_vec();
                keys.truncate(polyphony);
            }
            let loud: Vec<Struck> = keys
                .iter()
                .map(|k| Struck {
                    velocity: 1.0,
                    ..one(*k, 0.0, held)
                })
                .collect();
            let at = format!("a chord of {} at full velocity", loud.len());
            self.most = Level::Warning;
            self.far = phrase.len() > 1;
            if let Some(h) = self.play(&at, &[], &loud, AFTER, RATE)? {
                self.judge(&h, &level, &at, None);
            }
            self.most = Level::Fault;
            self.far = true;
        } else {
            // The second overlaps the first, so that a glide is heard.
            phrase = [one(lo, 0.0, held * 0.6), one(hi, held * 0.55, held * 0.45)]
                .map(|n| Struck { string, ..n })
                .to_vec();
        }

        // One note again and again.
        let again: Vec<Struck> = (0..8)
            .map(|k| Struck {
                string,
                ..one(mid, 0.15 * f64::from(k), 0.12)
            })
            .collect();
        if let Some(h) = self.play("a repeated note", &[], &again, AFTER, RATE)? {
            self.judge(&h, &level, "a repeated note", None);
            let hits: Vec<f64> = (0..8)
                .map(|k| {
                    let from = LEAD + 0.15 * f64::from(k);
                    rms_db(&h.x, from, from + 0.15)
                })
                .collect();
            let least = hits.iter().copied().fold(f64::INFINITY, f64::min);
            if hits[0] > -90.0 && least < hits[0] - QUIETER {
                let hint = "a repeated note is lost: look at voice.legato and the envelopes";
                self.add(
                    Level::Fault,
                    Kind::Quiet,
                    &self.voice_out(),
                    "a repeated note",
                    Some((least - hits[0], -QUIETER)),
                    "dB against the first",
                    hint,
                );
            }
        }

        // The end of a note.
        if !plan.notes.is_empty() {
            for id in plan.endless() {
                let hint = "nothing ends the note, so it is cut 5 ms after it: put an amp with an adsr on its gain there";
                self.add(Level::Fault, Kind::Endless, id, "any note", None, "", hint);
            }
        }
        let rings = plan.voice_life(held, mid) - held;
        if plan.endless().is_empty() && rings > LONGEST_RELEASE {
            let hint = "the voice is cut after 30 s: shorten its release or ring";
            self.add(
                Level::Warning,
                Kind::Endless,
                &self.voice_out(),
                "any note",
                Some((rings, LONGEST_RELEASE)),
                "s after the note",
                hint,
            );
        }
        if let Some(h) = self.play("the tail", &[], &[one(mid, 0.0, held)], TAIL, RATE)? {
            let end = h.off + TAIL;
            let (a, b) = (
                rms_db(&h.x, end - 2.0, end - 1.0),
                rms_db(&h.x, end - 1.0, end - 0.01),
            );
            // Over 1 s between their middles; twice that in 2 s.
            let falls = 2.0 * (a - b);
            if b > TAIL_LEVEL && falls < FALLS {
                let hint = "it goes on without a note: look for a feedback near 1, a very long decay, or a source in shared_nodes";
                self.add(
                    Level::Fault,
                    Kind::Endless,
                    &self.out(),
                    "6 s after a note",
                    Some((falls, FALLS)),
                    "dB fallen in 2 s",
                    hint,
                );
            } else if b > TAIL_LEVEL {
                let whole = TAIL - 0.5 + (b - TAIL_LEVEL) / (a - b);
                if whole > RINGS {
                    let hint = "it rings on long after the note: a shorter release or decay, or less feedback; leave it when that is meant";
                    self.add(
                        Level::Warning,
                        Kind::Endless,
                        &self.out(),
                        "6 s after a note",
                        Some((whole, RINGS)),
                        "s until it is under -60 dBFS",
                        hint,
                    );
                }
            }
        }

        // The macros at their ends, and the rate.
        let at_rest = self.play("the macros where they stand", &[], &phrase, AFTER, RATE)?;
        let rest = at_rest
            .as_ref()
            .map(|h| self.judge(h, &level, "the notes of the example at once", None));
        if let (Some(a), Some(b)) = (
            &at_rest,
            self.play("22.05 kHz", &[], &phrase, AFTER, LOW_RATE)?,
        ) {
            if let (Some(x), Some(y)) = (under_8k(a), under_8k(&b)) {
                if (y - x).abs() > RATES_APART {
                    let hint = "the level under 8 kHz depends on the sample rate: look at what rings, feeds back or is noise, and render at the rate it is made for";
                    self.add(
                        Level::Warning,
                        Kind::Rate,
                        &self.voice_out(),
                        "22.05 kHz against 48",
                        Some((y - x, RATES_APART.copysign(y - x))),
                        "dB",
                        hint,
                    );
                }
            }
        }
        let names: Vec<String> = self
            .patch
            .instrument
            .macros
            .iter()
            .map(|m| m.name.clone())
            .collect();
        let mut worst: Option<Figures> = None;
        let mut keep = |f: &Figures| {
            let w = worst.get_or_insert(Figures { ..*f });
            (0..5).for_each(|k| w.of[k] = w.of[k].max(f.of[k]));
        };
        rest.iter().for_each(&mut keep);
        for n in &names {
            let path = format!("macro.{n}");
            let mut ends = Vec::new();
            for v in [0.0, 1.0] {
                let at = format!("{n} at {v}");
                let set = [(n.clone(), v)];
                let Some(h) = self.play(&at, &set, &phrase, AFTER, RATE)? else {
                    continue;
                };
                keep(&self.judge_end(&h, &path, &at, rest.as_ref()));
                ends.push(h);
            }
            if let [a, b] = &ends[..] {
                let mut d = apart(a, b);
                if d < DEAD {
                    // It may need more than the short notes.
                    let mut whole = Vec::new();
                    for v in [0.0, 1.0] {
                        whole.extend(self.example_with(n, v)?);
                    }
                    match &whole[..] {
                        [a, b] => d = d.max(apart(a, b)),
                        // Not known when they were left out.
                        _ => continue,
                    }
                }
                if d < DEAD {
                    let hint = "it changes nothing that is heard: widen the min and max of its maps, or look at the notices of check for what replaces them";
                    self.add(
                        Level::Fault,
                        Kind::DeadMacro,
                        &path,
                        &format!("{n} at 0 and 1"),
                        Some((d.max(-120.0), DEAD)),
                        "dB changed",
                        hint,
                    );
                }
            }
        }
        if names.len() > 1 {
            for v in [0.0, 1.0] {
                let at = format!("every macro at {v}");
                let set: Vec<(String, f64)> = names.iter().map(|n| (n.clone(), v)).collect();
                if let Some(h) = self.play(&at, &set, &phrase, AFTER, RATE)? {
                    self.judge_end(&h, "macro.*", &at, worst.as_ref());
                }
            }
        }
        Ok(tuning)
    }

    /// Renders one probe; none when it fails, which is a finding.
    fn play(
        &mut self,
        at: &str,
        macros: &[(String, f64)],
        notes: &[Struck],
        after: f64,
        rate: u32,
    ) -> Result<Option<Heard>, Stopped> {
        self.play_on(self.patch.clone(), at, macros, notes, after, rate)
    }

    fn play_on(
        &mut self,
        mut p: Patch,
        at: &str,
        macros: &[(String, f64)],
        notes: &[Struck],
        after: f64,
        rate: u32,
    ) -> Result<Option<Heard>, Stopped> {
        let f = &mut p.performance;
        let beat = 60.0 / f.bpm;
        let off = LEAD + notes.iter().map(|n| n.at + n.held).fold(0.0, f64::max);
        let beats = (off + after) / beat;
        f.bars = None;
        f.beats = Some(beats.ceil() as u32);
        f.looped = Some(false);
        // Macros stand still; what else is automated holds its middle value.
        f.automation.retain(|l| !l.target.starts_with("macro."));
        for l in &mut f.automation {
            l.points = vec![LanePoint {
                beat: 0.0,
                value: l.points[l.points.len() / 2].value,
                curve: Curve::Linear,
            }];
        }
        f.triggers.retain(|t| *t < beats.floor());
        for (n, v) in macros {
            f.macros.insert(n.clone(), *v);
        }
        f.notes = notes
            .iter()
            .map(|n| {
                let at = (LEAD + n.at) / beat;
                let bar = (at / 4.0).floor();
                Note {
                    bar: bar as u32,
                    beat: at - 4.0 * bar,
                    length_beats: n.held / beat,
                    degree: None,
                    octave: None,
                    note: Some(name(n.midi)),
                    velocity: n.velocity,
                    accent: 0.0,
                    slide: false,
                    string: n.string,
                    bend: Vec::new(),
                }
            })
            .collect();
        let o = Options {
            rate,
            window: Some((0.0, beats)),
            ..Options::default()
        };
        let path = match macros {
            [] => self.out(),
            [(n, _)] => format!("macro.{n}"),
            _ => "macro.*".into(),
        };
        Ok(self.render(&p, &o, &path, at)?.map(|x| Heard {
            x,
            off,
            notes: notes.to_vec(),
            macros: macros.to_vec(),
        }))
    }

    fn render(
        &mut self,
        p: &Patch,
        o: &Options,
        path: &str,
        at: &str,
    ) -> Result<Option<Rendered>, Stopped> {
        // The patch itself is not refused, so what is here is over a ceiling.
        let plan = p.plan(self.registry);
        let probe = plan.and_then(|p| Ok((p.estimate(o)?, p)));
        let Some((cost, plan)) = probe.ok().filter(|(cost, plan)| {
            cost.estimated_seconds <= self.work && (self.fits)(plan, o, *cost)
        }) else {
            self.skipped.push(at.into());
            return Ok(None);
        };
        self.work -= cost.estimated_seconds;
        self.probes += 1;
        match plan.render_until(o, self.stop) {
            Ok(Some(x)) => Ok(Some(x)),
            Ok(None) => Err(Stopped),
            Err(e) => {
                self.add(
                    Level::Fault,
                    Kind::Error,
                    path,
                    at,
                    None,
                    "",
                    &e.to_string(),
                );
                Ok(None)
            }
        }
    }

    fn example(&mut self, path: &str) -> Result<Option<Heard>, Stopped> {
        let p = self.patch.clone();
        self.example_of(&p, self.length, path, "the example")
    }

    fn example_with(&mut self, name: &str, value: f64) -> Result<Option<Heard>, Stopped> {
        let mut p = self.patch.clone();
        let lane = format!("macro.{name}");
        p.performance.automation.retain(|l| l.target != lane);
        p.performance.macros.insert(name.into(), value);
        let at = format!("the example with {name} at {value}");
        self.example_of(&p, self.length / 2.0, &lane, &at)
    }

    fn example_of(
        &mut self,
        p: &Patch,
        most: f64,
        path: &str,
        at: &str,
    ) -> Result<Option<Heard>, Stopped> {
        let x = self.render(p, &example_options(p, most), path, at)?;
        // No release of it is looked at.
        Ok(x.map(|x| Heard {
            x,
            off: f64::NAN,
            notes: Vec::new(),
            macros: Vec::new(),
        }))
    }

    /// Adds what is over a limit, and by enough more than `rest`.
    fn judge(&mut self, h: &Heard, path: &str, at: &str, rest: Option<&Figures>) -> Figures {
        let mut f = figures(h, self.patch.instrument.guard);
        self.clear_end(h, at, &mut f);
        let clips = self.patch.instrument.guard == Guard::Off;
        for (k, l) in LIMITS.iter().enumerate() {
            let l = if clips && l.kind == Kind::Guard {
                &CLIPS
            } else {
                l
            };
            let x = f.of[k];
            if x <= l.warning || rest.is_some_and(|r| x <= r.of[k] + l.more) {
                continue;
            }
            let far = l.kind == Kind::Guard && self.far && x > FAR_OVER;
            let (level, limit) = if x > l.fault && self.most == Level::Fault {
                (Level::Fault, l.fault)
            } else if far {
                (Level::Fault, FAR_OVER)
            } else {
                (Level::Warning, l.warning)
            };
            let turned = path.starts_with("macro.");
            let (own, hint) = self.advice(l.kind);
            let own = if turned { path } else { own.as_str() };
            let hint = if turned {
                format!("{hint}, or narrow the maps of the macro")
            } else {
                hint.to_string()
            };
            self.add(level, l.kind, own, at, Some((x, limit)), l.unit, &hint);
        }
        f
    }

    /// Drops a burst at the release that is there without a release too.
    fn clear_end(&mut self, h: &Heard, at: &str, f: &mut Figures) {
        let k = LIMITS.iter().position(|l| l.kind == Kind::ClickEnd);
        let k = k.expect("it has a limit");
        if f.of[k] <= LIMITS[k].warning {
            return;
        }
        let mut notes = h.notes.clone();
        for n in &mut notes {
            if LEAD + n.at + n.held > h.off - 1e-6 {
                n.held += 0.1;
            }
        }
        let on = format!("{at}, held on");
        // When it is stopped, the next probe is too.
        if let Ok(Some(on)) = self.play(&on, &h.macros, &notes, AFTER, h.x.rate) {
            if clicks(&on.sound(), h.off).1 > LIMITS[k].warning {
                f.of[k] = f64::NEG_INFINITY;
                return;
            }
        }
        self.stopped = self.stops(h, at, LIMITS[k].warning);
    }

    /// The source in the voice whose own release makes the click: it is gone
    /// when that is longer.
    fn stops(&mut self, h: &Heard, at: &str, most: f64) -> Option<String> {
        let mut p = self.patch.clone();
        for k in 0..p.instrument.voice_nodes.len() {
            let n = &mut p.instrument.voice_nodes[k];
            let def = self.registry.get(&n.kind);
            if !def.is_some_and(|d| d.params.iter().any(|p| p.id == RELEASE)) {
                continue;
            }
            n.params.insert(RELEASE.into(), 2.0.into());
            let id = n.id.clone();
            let at = format!("{at}, {id}.{RELEASE} at 2");
            let longer = self.play_on(p.clone(), &at, &h.macros, &h.notes, AFTER, h.x.rate);
            if let Ok(Some(x)) = longer {
                if clicks(&x.sound(), h.off).1 <= most {
                    return Some(id);
                }
            }
        }
        None
    }

    /// The same for a macro at an end, its loudness too.
    fn judge_end(&mut self, h: &Heard, path: &str, at: &str, rest: Option<&Figures>) -> Figures {
        let f = self.judge(h, path, at, rest);
        match (f.lufs, rest.and_then(|r| r.lufs)) {
            (None, Some(_)) => self.silent(path, at),
            (Some(l), Some(r)) if r - l > QUIETER => {
                self.quiet(path, at, l - r, -QUIETER, "LU against the sound at rest");
            }
            _ => {}
        }
        f
    }

    fn silent(&mut self, path: &str, at: &str) {
        let hint = "nothing is heard: look at the level, the envelope and the cutoff there";
        self.add(Level::Fault, Kind::Silent, path, at, None, "", hint);
    }

    fn quiet(&mut self, path: &str, at: &str, value: f64, limit: f64, unit: &'static str) {
        let hint = "raise the level, or open what holds it back there";
        self.add(
            Level::Warning,
            Kind::Quiet,
            path,
            at,
            Some((value, limit)),
            unit,
            hint,
        );
    }

    /// One finding for each kind and path: the worst, with every probe.
    #[allow(clippy::too_many_arguments)]
    fn add(
        &mut self,
        level: Level,
        kind: Kind,
        path: &str,
        at: &str,
        figure: Option<(f64, f64)>,
        unit: &'static str,
        hint: &str,
    ) {
        let round = |x: f64| (x * 10.0).round() / 10.0;
        let new = Finding {
            level: if kind == Kind::Guard {
                level
            } else {
                level.min(self.most)
            },
            kind,
            path: path.into(),
            at: vec![at.into()],
            value: figure.map(|f| round(f.0)),
            limit: figure.map(|f| f.1),
            unit,
            hint: hint.into(),
        };
        let same = |f: &&mut Finding| f.kind == kind && f.path == path && f.unit == unit;
        let Some(old) = self.findings.iter_mut().find(same) else {
            self.findings.push(new);
            return;
        };
        let over = |f: &Finding| f.value.zip(f.limit).map_or(0.0, |(v, l)| (v - l).abs());
        if (new.level, over(&new)) > (old.level, over(old)) {
            let before = std::mem::replace(old, new);
            old.at.extend(before.at);
        } else {
            old.at.extend(new.at);
        }
    }

    fn voice_out(&self) -> String {
        self.patch.instrument.voice_out.clone()
    }

    fn out(&self) -> String {
        match self.patch.instrument.out.as_str() {
            "voices" => self.voice_out(),
            o => o.into(),
        }
    }

    /// The level of the voice, or that of the performance.
    fn level_path(&self) -> String {
        let i = &self.patch.instrument;
        let path = format!("{}.level_db", i.voice_out);
        let mapped = i.macros.iter().flat_map(|m| &m.maps).any(|m| m.to == path);
        let amp = i
            .voice_nodes
            .iter()
            .any(|n| n.id == i.voice_out && n.kind == "amp");
        if amp && !mapped {
            path
        } else {
            "gain_db".into()
        }
    }

    /// A time of the envelope on the last amp of the voice, or that amp.
    fn envelope(&self, time: &str) -> String {
        let i = &self.patch.instrument;
        let node = |id: &str| i.voice_nodes.iter().find(|n| n.id == id);
        node(&i.voice_out)
            .and_then(|n| n.inputs.get("gain"))
            .into_iter()
            .flat_map(|s| &s.0)
            .find(|s| node(&s.from).is_some_and(|n| n.kind == "adsr"))
            .map_or(self.voice_out(), |s| format!("{}.{time}", s.from))
    }

    /// Where to look first, and what to do.
    fn advice(&self, kind: Kind) -> (String, &'static str) {
        match kind {
            Kind::Guard => (
                self.level_path(),
                "put a limiter last with guard off: it turns down only the peaks, so the sound stays loud; a lower gain_db turns down all of it and may leave it quiet",
            ),
            Kind::Mono => (
                self.out(),
                "the sides are opposite: less width, or no phase or polarity that differs between them",
            ),
            Kind::Dc => (
                self.out(),
                "take out what is not symmetrical, as bias, feedback or a narrow pulse, or put a highpass filter after it",
            ),
            Kind::ClickStart => (
                self.envelope("attack_ms"),
                "a longer attack, or a wave that starts at 0; leave it when the click is meant",
            ),
            _ => match &self.stopped {
                Some(id) => (
                    format!("{id}.{RELEASE}"),
                    "the source is damped too fast: a longer release_s",
                ),
                None => (
                    self.envelope("release_ms"),
                    "a longer release: 5 ms or more, 20 for a low note",
                ),
            },
        }
    }

    /// Adds what is off the notes. An error of tuning is the same on every
    /// note; a partial of a bell or a drum is not taken for one.
    fn tuning(
        &mut self,
        notes: &[(&str, &Option<Partials>)],
        long: &[Struck],
        one_class: bool,
    ) -> Result<Tuning, Stopped> {
        let known: Vec<(&str, &Partials)> = notes
            .iter()
            .filter_map(|(at, p)| Some((*at, p.as_ref()?)))
            .collect();
        let shared = |of: fn(&Partials) -> Option<f64>| {
            let mut c: Vec<f64> = known.iter().filter_map(|(_, p)| of(p)).collect();
            c.sort_by(f64::total_cmp);
            let mid = *c.get(c.len() / 2)?;
            let near = c.iter().filter(|x| (**x - mid).abs() < OFF).count();
            (near >= 2 && near * 3 >= notes.len() * 2).then_some(mid)
        };
        let whole = shared(|p| p.whole);
        if let Some(c) = whole.filter(|c| one_class || c.abs() > OFF) {
            // A fixed pitch is as far off on every octave of a key.
            if !self.follows(c, |p| p.whole, long)? {
                return Ok(Tuning::NotTonal);
            }
        }
        if let Some(c) = whole.filter(|c| c.abs() > OFF) {
            let semitones = (c / 100.0).round();
            let other = semitones != 0.0 && (c - 100.0 * semitones).abs() < OFF;
            let (level, hint) = if other {
                (
                    Level::Warning,
                    "it plays another note than it is given; leave it when that is meant",
                )
            } else {
                (Level::Fault, "the whole sound is off the note: look at tune_st, fine_cents, ratio and what modulates them")
            };
            let at = known[0].0;
            self.add(
                level,
                Kind::Pitch,
                &self.tuned(c),
                at,
                Some((c, OFF.copysign(c))),
                "cents",
                hint,
            );
            return Ok(Tuning::OutOfTune);
        }
        let layer = match shared(|p| p.layer) {
            Some(c) if self.follows(c, |p| p.layer, long)? => Some(c),
            _ => None,
        };
        if let Some(c) = layer {
            let hint = "a part of the sound is off the rest: look at tune_st, fine_cents and ratio of that source; leave it when it is meant";
            self.add(
                Level::Warning,
                Kind::Pitch,
                &self.tuned(c),
                known[0].0,
                Some((c, OFF.copysign(c))),
                "cents",
                hint,
            );
            return Ok(Tuning::OutOfTune);
        }
        if whole.is_none() {
            return Ok(Tuning::NotTonal);
        }
        for (at, p) in &known {
            if let Some(c) = p.whole.filter(|c| c.abs() > OFF) {
                let hint = "this note is off while others are not: look at what the pitch moves, and at resonances near it";
                self.add(
                    Level::Warning,
                    Kind::Pitch,
                    &self.voice_out(),
                    at,
                    Some((c, OFF.copysign(c))),
                    "cents",
                    hint,
                );
            }
        }
        Ok(Tuning::InTune)
    }

    /// Whether the shift stays with the key, and through a long note: a fixed
    /// pitch does not move along, and a vibrato comes back.
    fn follows(
        &mut self,
        c: f64,
        of: fn(&Partials) -> Option<f64>,
        long: &[Struck],
    ) -> Result<bool, Stopped> {
        for n in long {
            let at = format!("note {} for {LONG} s", name(n.midi));
            let Some(h) = self.play(&at, &[], std::slice::from_ref(n), AFTER, RATE)? else {
                return Ok(false);
            };
            let step = WINDOW as f64 / f64::from(RATE);
            let level = |t: f64| rms_db(&h.x, t, t + step);
            let first = LEAD + 0.1;
            let mut seen = Vec::new();
            let mut count = 0;
            let mut t = first;
            while t + step < LEAD + LONG && level(t) > level(first) - 20.0 {
                count += 1;
                seen.extend(partials(&h.sound(), n.midi, t).as_ref().and_then(of));
                t += step;
            }
            seen.sort_by(f64::total_cmp);
            let Some(mid) = seen.get(seen.len() / 2) else {
                return Ok(false);
            };
            let stays = c.abs() <= OFF || seen.iter().all(|x| x * c.signum() > OFF);
            if !stays || (mid - c).abs() > OFF || seen.len() * 2 < count {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// The source whose own tuning is that far off, up to octaves.
    fn tuned(&self, cents: f64) -> String {
        let get =
            |n: &crate::patch::Node, p: &str| n.params.get(p).and_then(serde_json::Value::as_f64);
        for n in &self.patch.instrument.voice_nodes {
            let ratio = get(n, "ratio").filter(|r| *r > 0.0).unwrap_or(1.0);
            let parts = [
                ("tune_st", 100.0 * get(n, "tune_st").unwrap_or(0.0)),
                ("fine_cents", get(n, "fine_cents").unwrap_or(0.0)),
                ("ratio", 1200.0 * ratio.log2()),
            ];
            let d = parts.iter().map(|p| p.1).sum::<f64>() - cents;
            if (d - 1200.0 * (d / 1200.0).round()).abs() < OFF {
                // The one furthest from whole semitones, else the largest.
                let off = |c: f64| 1e4 * odd(c) + c.abs();
                let p = parts.iter().max_by(|a, b| off(a.1).total_cmp(&off(b.1)));
                return format!("{}.{}", n.id, p.map_or("tune_st", |p| p.0));
            }
        }
        self.voice_out()
    }
}

fn example_options(p: &Patch, most: f64) -> Options {
    let beats = f64::from(p.performance.total_beats()).min(most * p.performance.bpm / 60.0);
    Options {
        window: Some((0.0, beats)),
        ..Options::default()
    }
}

fn within(meant: bool) -> Level {
    if meant {
        Level::Fault
    } else {
        Level::Warning
    }
}

fn name(midi: i32) -> String {
    const NAMES: [&str; 12] = [
        "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
    ];
    let at = midi.rem_euclid(12) as usize;
    format!("{}{}", NAMES[at], midi.div_euclid(12) - 1)
}

fn figures(h: &Heard, guard: Guard) -> Figures {
    let s = h.sound();
    let m = measure(&s);
    let peak = h.x.report.peak_before_guard_dbfs.unwrap_or(-200.0);
    let bent = match guard {
        Guard::Soft => peak - 20.0 * soften(db(peak)).log10(),
        Guard::Off => peak,
    };
    let sides = [s.left, s.right];
    let dc = sides.map(|x| x.iter().map(|x| f64::from(*x)).sum::<f64>() / x.len() as f64);
    let (start, end) = clicks(&s, h.off);
    Figures {
        of: [
            bent,
            m.stereo.mono_loss_db.unwrap_or(0.0),
            level(dc[0].abs().max(dc[1].abs())),
            start,
            end,
        ],
        lufs: m.loudness_lufs,
    }
}

fn level(x: f64) -> f64 {
    20.0 * x.max(1e-10).log10()
}

fn rms_db(x: &Rendered, from: f64, to: f64) -> f64 {
    let at = |t: f64| ((t * f64::from(x.rate)) as usize).min(x.left.len());
    let part = at(from)..at(to);
    let n = 2 * part.len().max(1);
    let sides = x.left[part.clone()].iter().chain(&x.right[part]);
    level((sides.map(|x| f64::from(*x).powi(2)).sum::<f64>() / n as f64).sqrt())
}

/// The energy from 20 Hz to 8 kHz, which both rates hold, dB.
fn under_8k(h: &Heard) -> Option<f64> {
    let (l, r) = (&h.x.left, &h.x.right);
    let z = l.len().next_power_of_two();
    let pad = |x: &[f32]| -> Vec<f64> {
        let rest = std::iter::repeat_n(0.0, z - x.len());
        x.iter().map(|x| f64::from(*x)).chain(rest).collect()
    };
    let (mut re, mut im) = (pad(l), pad(r));
    fft(&mut re, &mut im, false);
    let rate = f64::from(h.x.rate);
    let bin = |hz: f64| (hz * z as f64 / rate) as usize;
    let sides = (bin(20.0)..bin(8000.0)).flat_map(|k| [k, z - k]);
    let p: f64 = sides.map(|k| re[k].powi(2) + im[k].powi(2)).sum();
    (p > 0.0).then(|| 10.0 * (p / z as f64 / rate).log10())
}

/// How far two renders of the same notes are apart, dB under the louder.
fn apart(a: &Heard, b: &Heard) -> f64 {
    let all = |f: &dyn Fn(f32, f32) -> f64| -> f64 {
        let l = a.x.left.iter().zip(&b.x.left);
        let r = a.x.right.iter().zip(&b.x.right);
        l.chain(r).map(|(a, b)| f(*a, *b)).sum()
    };
    let d = all(&|a, b| f64::from(a - b).powi(2));
    let p = all(&|a, _| f64::from(a).powi(2)).max(all(&|_, b| f64::from(b).powi(2)));
    10.0 * (d.max(1e-30) / p.max(1e-30)).log10()
}

/// The burst of highs at the first note and at the last release, dB against
/// the peak of the sound; nothing much where it does not stand out.
fn clicks(s: &Sound, off: f64) -> (f64, f64) {
    const NONE: f64 = -200.0;
    if off.is_nan() {
        return (NONE, NONE);
    }
    // The peak of what lies over 2 kHz, a value a millisecond.
    let n = (s.rate / 1000) as usize;
    let g = prewarp(2000.0, f64::from(s.rate));
    let mut highs = vec![1e-9f64; s.left.len() / n + 1];
    let mut peak = 1e-9f64;
    for side in [s.left, s.right] {
        let mut f = [Svf::default(); 2];
        for (i, x) in side.iter().enumerate() {
            let x = f64::from(*x);
            peak = peak.max(x.abs());
            let y = f[0].tick(x, g, 1.848).2;
            let y = f[1].tick(y, g, 0.765).2;
            highs[i / n] = highs[i / n].max(y.abs());
        }
    }
    let ms = |t: f64| ((t * f64::from(s.rate)) as usize / n).min(highs.len() - 1);
    let most = |a: f64, b: f64| level(highs[ms(a)..=ms(b)].iter().copied().fold(0.0, f64::max));
    let click = |at: f64, beside: f64, out: f64| {
        if at - beside > out {
            at - level(peak)
        } else {
            NONE
        }
    };
    (
        click(
            most(LEAD - 0.001, LEAD + 0.003),
            most(LEAD + 0.005, LEAD + 0.04),
            START_STANDS_OUT,
        ),
        click(
            most(off - 0.001, off + 0.008),
            most(off - 0.04, off - 0.002),
            END_STANDS_OUT,
        ),
    )
}

/// How the partials of one note lie, in cents off it.
struct Partials {
    /// The one shift that puts nearly all on harmonics.
    whole: Option<f64>,
    /// The shift that does so for those that the note does not explain.
    layer: Option<f64>,
}

/// A partial, or a bundle of copies of one: frequency and weight.
type Peak = (f64, f64);

/// Samples in which partials are looked for, at 48 kHz.
const WINDOW: usize = 16384;

/// Where to look in a note held so long: at its end, past the attack, or
/// before it has died away.
fn heard_at(h: &Heard, held: f64) -> f64 {
    let step = WINDOW as f64 / f64::from(RATE);
    let first = LEAD + 0.03;
    let mut from = (LEAD + held - step - 0.01).max(first);
    let level = |t: f64| rms_db(&h.x, t, t + step);
    while from > first && level(from) < level(first) - 20.0 {
        from = (from - 0.05).max(first);
    }
    from
}

fn partials(s: &Sound, midi: i32, from: f64) -> Option<Partials> {
    let from = (from * f64::from(s.rate)) as usize;
    if from + WINDOW > s.left.len().min(s.right.len()) {
        return None;
    }
    let f0 = midi_hz(f64::from(midi));
    let peaks = bundles(s, from, WINDOW, f0);
    let sum = |p: &[Peak]| p.iter().map(|p| p.1).sum::<f64>();
    let all = sum(&peaks);
    let (mut on, mut off) = (Vec::new(), Vec::new());
    for p in &peaks {
        let half = (p.0 / f0 - 0.5).round() + 0.5;
        if near(p.0, f0) || (half < 3.0 && cents(p.0, half * f0).abs() < 25.0) {
            on.push(*p);
        } else if odd(cents(p.0, f0)) > 12.0 {
            // What is left out is a note of the scale: an interval.
            off.push(*p);
        }
    }
    let good = sum(&on) >= 0.8 * (sum(&on) + sum(&off)) && sum(&on) > 0.25 * all;
    if good {
        let c = shift(&on, f0, 0.0);
        return Some(Partials {
            whole: Some(c),
            layer: None,
        });
    }
    // As a note, or as one with an octave below it.
    let fits = |p: &[Peak], most: f64| {
        [f0, 0.5 * f0].into_iter().find_map(|f0| {
            let c = (0..=240)
                .map(|k| f64::from((k + 1) / 2 * if k % 2 == 0 { 5 } else { -5 }))
                .map(|c| {
                    let f = f0 * (c / 1200.0).exp2();
                    let on = p.iter().filter(|p| near(p.0, f));
                    (c, on.map(|p| p.1).sum::<f64>())
                })
                .fold((0.0, 0.0), |a, b| if b.1 > a.1 + 1e-9 { b } else { a });
            let near = c.1 >= most * sum(p) && c.1 > 0.0;
            Some(shift(p, f0, c.0)).filter(|c| near && tight(p, f0, *c))
        })
    };
    let layer = off.len() >= 3 && !on.is_empty();
    Some(Partials {
        whole: fits(&peaks, 0.85),
        layer: layer.then(|| fits(&off, 0.7)).flatten(),
    })
}

fn cents(a: f64, b: f64) -> f64 {
    1200.0 * (a / b).log2()
}

fn odd(c: f64) -> f64 {
    (c - 100.0 * (c / 100.0).round()).abs()
}

fn near(hz: f64, f: f64) -> bool {
    let k = (hz / f).round().max(1.0);
    (hz - k * f).abs() < (hz * 0.0145).min(0.2 * f).max(1.5)
}

/// Whether the shift is one of a harmonic sound: its harmonics lie together,
/// not just near by, its first among them, or there are many.
fn tight(p: &[Peak], f0: f64, c: f64) -> bool {
    let f = f0 * (c / 1200.0).exp2();
    let close = |p: &&Peak| {
        let h = (p.0 / f).round().max(1.0) * f;
        cents(p.0, h).abs() < 12.0 || (p.0 - h).abs() < 1.5
    };
    let near: Vec<&Peak> = p.iter().filter(|p| near(p.0, f)).collect();
    let sum = |p: &[&Peak]| p.iter().map(|p| p.1).sum::<f64>();
    let on: Vec<&Peak> = near.iter().copied().filter(close).collect();
    let first = near.iter().find(|p| p.0 < 1.5 * f);
    let rooted = first.map_or(on.len() >= 4, close);
    // A few partials far from the note are as likely those of a bell.
    let known = c.abs() < 100.0 || on.len() >= 4;
    rooted && known && sum(&on) >= 0.7 * sum(&near)
}

/// The mean distance from the harmonics of a note that is about `c` off.
fn shift(p: &[Peak], f0: f64, mut c: f64) -> f64 {
    for _ in 0..3 {
        let f = f0 * (c / 1200.0).exp2();
        let (mut sum, mut all) = (0.0, 1e-9);
        for p in p.iter().filter(|p| near(p.0, f)) {
            sum += p.1 * cents(p.0, (p.0 / f).round().max(1.0) * f);
            all += p.1;
        }
        c += sum / all;
    }
    c
}

/// The peaks of the spectrum within 30 dB of the highest, up to the tenth
/// harmonic. Those closer than 40 cents, the copies of a unison, count as
/// one at their middle.
fn bundles(s: &Sound, from: usize, n: usize, f0: f64) -> Vec<Peak> {
    let z = 2 * n;
    let (mut re, mut im) = (vec![0.0; z], vec![0.0; z]);
    for i in 0..n {
        let t = std::f64::consts::TAU * i as f64 / n as f64;
        let w = 0.35875 - 0.48829 * t.cos() + 0.14128 * (2.0 * t).cos() - 0.01168 * (3.0 * t).cos();
        re[i] = f64::from(s.left[from + i]) * w;
        im[i] = f64::from(s.right[from + i]) * w;
    }
    fft(&mut re, &mut im, false);
    let p: Vec<f64> = (0..z / 2)
        .map(|k| {
            let j = (z - k) % z;
            re[k].powi(2) + im[k].powi(2) + re[j].powi(2) + im[j].powi(2)
        })
        .collect();
    let bin = f64::from(s.rate) / z as f64;
    let (a, b) = ((0.4 * f0 / bin) as usize, (10.4 * f0 / bin) as usize);
    let (a, b) = (a.max(1), b.min((8000.0 / bin) as usize));
    let top = p[a..b].iter().copied().fold(0.0, f64::max);
    // Under -80 dBFS there is nothing to judge.
    if top.sqrt() < 1e-4 * n as f64 * 0.35875 {
        return Vec::new();
    }
    let mut out: Vec<Peak> = Vec::new();
    let mut last = 0.0;
    for k in a..b {
        if p[k] > p[k - 1] && p[k] >= p[k + 1] && p[k] > 1e-3 * top {
            let (x, y, w) = (p[k - 1].ln(), p[k].ln(), p[k + 1].ln());
            let hz = (k as f64 + 0.5 * (x - w) / (x - 2.0 * y + w)) * bin;
            match out.last_mut() {
                Some(o) if cents(hz, last) < 40.0 => {
                    o.0 = (o.0 * o.1 + hz * p[k]) / (o.1 + p[k]);
                    o.1 += p[k];
                }
                _ => out.push((hz, p[k])),
            }
            last = hz;
        }
    }
    for o in &mut out {
        o.1 = 30.0 + 10.0 * (o.1 / top).log10();
    }
    out
}
