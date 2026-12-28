//! Variants of a patch: named changes, locks on what must stay, and a search
//! that proposes settings far apart from each other.
//!
//! A setting is named by a path: `filt.cutoff_hz` (a parameter of a node),
//! `macro.Brightness`, `voice.glide_ms`, or a field of the performance:
//! `notes`, `notes[2].velocity`, `bpm`, `key`, `automation`, `seed`.

use crate::compile::Plan;
use crate::dsp::{mix64, name_key, random_at};
use crate::issue::{Issue, Issues, Rejected};
use crate::overridden::replaced_by;
use crate::patch::{from_value, pitch, Instrument, Performance};
use crate::registry::{Holds, ModuleDef, Registry, Scale};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet};

/// The most variants of one search.
pub const MOST: usize = 8;

/// A patch: what plays and what it plays.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Patch {
    /// The timbre.
    pub instrument: Instrument,
    /// The phrase.
    pub performance: Performance,
}

/// One change against the base.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Change {
    /// The path of the setting.
    pub path: String,
    /// What it was; null when the base left it out.
    pub from: Value,
    /// What it is.
    pub to: Value,
}

/// A search for settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Explore {
    /// How many, 1 to 8.
    pub count: usize,
    /// What may move: paths, `node.*`, or `macro.*`; every macro when left
    /// out. A `*` leaves out what is locked or moves what is locked; naming
    /// it is an error.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub vary: Vec<String>,
    /// How far from the base, above 0 to 1 (the whole range).
    #[serde(default = "half")]
    pub amount: f64,
    /// The search's own seed; the sound's seed stays.
    #[serde(default)]
    pub seed: u32,
}

fn half() -> f64 {
    0.5
}

/// What a lock keeps besides a path: whole sides of the music.
const GROUPS: &[&str] = &["notes", "rhythm", "envelopes", "macros", "automation"];

/// Whether `lock` covers `path` in this patch.
fn covers(lock: &str, path: &str, base: &Patch) -> bool {
    let head = path.split(['[', '.']).next().unwrap_or(path);
    match lock {
        "notes" => matches!(head, "notes" | "key" | "bars" | "beats" | "loop"),
        // The notes may change their pitch and level, not their places.
        "rhythm" => {
            matches!(head, "bars" | "beats" | "loop" | "bpm")
                || (head == "notes"
                    && !path.contains(".bend")
                    && !["note", "degree", "octave", "velocity", "accent"]
                        .iter()
                        .any(|f| path.ends_with(&format!(".{f}")))
                    && path != "notes")
        }
        "macros" => head == "macro",
        "envelopes" => base
            .instrument
            .voice_nodes
            .iter()
            .any(|n| n.id == head && matches!(n.kind.as_str(), "adsr" | "points")),
        _ => {
            lock == path
                || path
                    .strip_prefix(lock)
                    .is_some_and(|r| r.starts_with(['.', '[']))
        }
    }
}

/// `x.*` is all of `x`, as `x` is.
fn whole(lock: &str) -> &str {
    match lock {
        "macro.*" => "macros",
        _ => lock.strip_suffix(".*").unwrap_or(lock),
    }
}

/// Whether a path leads to a field of the performance: to one that may be
/// left out as well, but not past the end of a list.
fn has_field(p: &Performance, path: &str) -> bool {
    let all = json!({
        "bars": 1, "beats": 4, "loop": true, "bpm": 120, "seed": 0, "gain_db": 0,
        "key": {"root": "C", "mode": "major"},
        "notes": [{"bar": 0, "beat": 0, "length_beats": 1, "degree": 1, "octave": 1, "note": "C4",
            "velocity": 1, "accent": 0, "slide": false, "string": 1,
            "bend": [{"beat": 0, "value": 0, "curve": ""}]}],
        "automation": [{"target": "", "smooth_ms": 5, "points": [{"beat": 0, "value": 0, "curve": ""}]}],
        "triggers": [0],
    });
    let is = json!(p);
    let (mut all, mut is) = (&all, Some(&is));
    for s in steps(path).unwrap_or_else(|| vec![String::new()]) {
        is = is.and_then(|v| walk(v, std::slice::from_ref(&s)));
        let next = match all {
            Value::Array(a) => is.and(a.first()),
            _ => all.get(&s),
        };
        match next {
            Some(v) => all = v,
            None => return false,
        }
    }
    true
}

fn places(p: &Performance) -> Value {
    p.notes
        .iter()
        .map(|n| json!([n.bar, n.beat, n.length_beats, n.slide, n.string]))
        .collect()
}

impl Patch {
    /// Read either the patch JSON or a downloaded web preset with an
    /// example phrase. This only decodes data. Compile before using it.
    pub fn from_document(bytes: &[u8]) -> Result<Patch, Rejected> {
        let mut v: Value =
            serde_json::from_slice(bytes).map_err(|e| Rejected::one("JSON", e.to_string()))?;
        if let Some(file) = v.as_object_mut() {
            if !file.contains_key("performance") {
                if let Some(example) = file.remove("example") {
                    if file.remove("about").is_some_and(|s| !s.is_string()) {
                        return Err(Rejected::one("about", "expected text"));
                    }
                    file.insert("performance".into(), example);
                }
            }
        }
        Self::from_json(&v)
    }

    /// Reads `{instrument, performance}`.
    pub fn from_json(v: &Value) -> Result<Patch, Rejected> {
        if v.get("performance").is_none() && v.get("example").is_some() {
            return Err(Rejected {
                issues: vec![Issue {
                    path: "performance".into(),
                    problem: "this is the file of a preset, which has an `example` instead".into(),
                    allowed: Some(
                        "the name of the preset, or `performance` in place of `example`".into(),
                    ),
                }],
            });
        }
        const FIELDS: [&str; 2] = ["instrument", "performance"];
        let unknown = v.as_object().into_iter().flatten();
        let unknown: Vec<_> = unknown
            .filter(|(k, _)| !FIELDS.contains(&k.as_str()))
            .take(Rejected::MOST)
            .map(|(k, _)| Issue {
                path: k.chars().take(64).collect(),
                problem: "unknown field".into(),
                allowed: Some(FIELDS.join(", ")),
            })
            .collect();
        if !unknown.is_empty() {
            return Err(Rejected { issues: unknown });
        }
        let get = |k: &str| {
            v.get(k)
                .ok_or_else(|| Rejected::one(k, format!("missing field `{k}`")))
        };
        Ok(Patch {
            instrument: from_value("instrument", get("instrument")?)?,
            performance: from_value("performance", get("performance")?)?,
        })
    }

    /// Compiles it.
    pub fn plan<'r>(&self, registry: &'r Registry) -> Result<Plan<'r>, Rejected> {
        Plan::new(registry, &self.instrument, &self.performance)
    }

    fn has_node(&self, id: &str) -> bool {
        let i = &self.instrument;
        i.voice_nodes
            .iter()
            .chain(&i.shared_nodes)
            .any(|n| n.id == id)
    }

    /// The macro that sets a parameter.
    fn macro_over(&self, path: &str) -> Option<&str> {
        self.instrument
            .macros
            .iter()
            .find(|m| m.maps.iter().any(|t| t.to == path))
            .map(|m| m.name.as_str())
    }

    /// The setting at a path: null when it is left to its default.
    pub fn get(&self, path: &str) -> Value {
        if let Some(name) = path.strip_prefix("macro.") {
            let set = self.performance.macros.get(name).copied();
            let own = || {
                self.instrument
                    .macros
                    .iter()
                    .find(|m| m.name == name)
                    .map(|m| m.default)
            };
            return json!(set.or_else(own));
        }
        if let Some((node, param)) = path.split_once('.') {
            let i = &self.instrument;
            if let Some(n) = i
                .voice_nodes
                .iter()
                .chain(&i.shared_nodes)
                .find(|n| n.id == node)
            {
                return n.params.get(param).cloned().unwrap_or(Value::Null);
            }
        }
        let side = if path == "voice" || path.starts_with("voice.") {
            json!(self.instrument)
        } else {
            json!(self.performance)
        };
        steps(path)
            .and_then(|s| walk(&side, &s).cloned())
            .unwrap_or(Value::Null)
    }

    fn lane(&self, target: &str) -> Option<Value> {
        let lanes = &self.performance.automation;
        lanes.iter().find(|l| l.target == target).map(|l| json!(l))
    }

    /// What sets a macro: its automation, or where it stands.
    fn macro_state(&self, name: &str) -> Value {
        let path = format!("macro.{name}");
        self.lane(&path).unwrap_or_else(|| self.get(&path))
    }

    /// What sets a parameter: its automation, its macro, or its own value.
    fn param_state(&self, kind: &str, id: &str, param: &str) -> Value {
        let path = format!("{id}.{param}");
        let set = self.lane(&path).unwrap_or_else(|| {
            self.macro_over(&path)
                .map_or_else(|| self.get(&path), |m| self.macro_state(m))
        });
        match replaced_by(kind, param) {
            Some(by) => json!([set, self.param_state(kind, id, by)]),
            None => set,
        }
    }

    /// The state of everything a lock keeps, by name.
    fn held(&self, lock: &str) -> BTreeMap<String, Value> {
        let lock = whole(lock);
        let (i, p) = (&self.instrument, &self.performance);
        let mut out = BTreeMap::new();
        for n in i.voice_nodes.iter().chain(&i.shared_nodes) {
            // Whatever can be set, by any of the ways.
            let prefix = format!("{}.", n.id);
            let maps = i.macros.iter().flat_map(|m| &m.maps).map(|m| &m.to);
            let lanes = p.automation.iter().map(|l| &l.target);
            let named = lock.strip_prefix(&prefix);
            let params: BTreeSet<&str> = maps
                .chain(lanes)
                .filter_map(|to| to.strip_prefix(&prefix))
                .chain(n.params.keys().map(String::as_str))
                .chain(named)
                .collect();
            for param in params {
                let path = format!("{prefix}{param}");
                if covers(lock, &path, self) {
                    out.insert(path, self.param_state(&n.kind, &n.id, param));
                }
            }
            let on = format!("{prefix}on");
            if n.kind == "duck" && covers(lock, &on, self) && self.get(&on) == "triggers" {
                out.insert("triggers".into(), self.get("triggers"));
            }
        }
        for m in &i.macros {
            let path = format!("macro.{}", m.name);
            if covers(lock, &path, self) {
                out.insert(path, self.macro_state(&m.name));
            }
        }
        let fields: &[&str] = match lock {
            "notes" => &["notes", "key", "bars", "beats", "loop"],
            "rhythm" => &["bars", "beats", "loop", "bpm"],
            "envelopes" | "macros" => &[],
            _ if !out.is_empty() => &[],
            _ => &[lock],
        };
        for f in fields {
            out.insert((*f).to_string(), self.get(f));
        }
        // In the other mode a glide or a polyphony is not heard.
        if lock.starts_with("voice.") {
            out.insert("voice.mode".into(), self.get("voice.mode"));
        }
        if lock == "rhythm" {
            out.insert("the places of the notes".into(), places(p));
        }
        // The key moves a note that is written as a degree.
        if let Some([head, k, field @ ..]) = steps(lock).as_deref() {
            let pitched = field.is_empty() || field[0] == "degree" || field[0] == "octave";
            let note = k.parse::<usize>().ok().and_then(|k| p.notes.get(k));
            if let (true, true, Some(n)) = (head == "notes", pitched, note) {
                let at = format!("the pitch of notes[{k}]");
                out.insert(at, json!(pitch(n, p.key.as_ref()).ok()));
            }
        }
        out
    }

    /// Why a change of `path` that leads to `after` touches a lock.
    fn touches(&self, path: &str, after: &Patch, locks: &[String]) -> Option<String> {
        if let Some(l) = locks.iter().find(|l| covers(whole(l), path, self)) {
            return Some(format!("it is locked by `{l}`"));
        }
        locks.iter().find_map(|l| {
            let (was, is) = (self.held(l), after.held(l));
            let names: BTreeSet<&String> = was.keys().chain(is.keys()).collect();
            let moved: Vec<&str> = names
                .into_iter()
                .filter(|n| was.get(*n) != is.get(*n))
                .map(String::as_str)
                .collect();
            let who = path
                .strip_prefix("macro.")
                .map_or("it".into(), |m| format!("the macro {m}"));
            (!moved.is_empty())
                .then(|| format!("{who} moves {}, locked by `{l}`", moved.join(", ")))
        })
    }

    /// Why a search must leave a macro or a parameter alone.
    fn kept(&self, path: &str, locks: &[String]) -> Option<String> {
        let mut after = self.clone();
        if let Some(name) = path.strip_prefix("macro.") {
            let to = if self.get(path) == json!(1.0) {
                0.0
            } else {
                1.0
            };
            after.performance.macros.insert(name.into(), to);
        } else if let Some((id, param)) = path.split_once('.') {
            let i = &mut after.instrument;
            for n in i.voice_nodes.iter_mut().chain(&mut i.shared_nodes) {
                if n.id == id {
                    n.params.insert(param.into(), json!("another"));
                }
            }
        }
        self.touches(path, &after, locks)
    }

    /// The patch with settings changed, and the list of what differs. A lock
    /// is a path, `node.*`, or `notes`, `rhythm`, `envelopes`, `macros`,
    /// `automation`; a change that moves what is locked, by its own path or
    /// through a macro, automation or the key, is refused.
    pub fn with(
        &self,
        set: &Map<String, Value>,
        locks: &[String],
    ) -> Result<(Patch, Vec<Change>), Rejected> {
        let mut is = Issues::default();
        if !locks.is_empty() {
            self.check_locks(&Registry::standard(), locks, &mut is);
        }
        let mut out = self.clone();
        let mut perf = json!(self.performance);
        let mut inst = json!(self.instrument);
        // One after the other, so that each lock is charged to what moves it.
        let mut before = self.clone();
        for (path, value) in set {
            if let Some(l) = locks.iter().find(|l| covers(whole(l), path, self)) {
                is.add(path.clone(), format!("it is locked by `{l}`"));
                continue;
            }
            if let Some(m) = self.macro_over(path) {
                is.allowed(
                    path.clone(),
                    format!("the macro {m} sets it, so its own value is not heard"),
                    format!("`macro.{m}`, or an instrument without that map"),
                );
                continue;
            }
            let node = path.split_once('.').filter(|(n, _)| self.has_node(n));
            let found = if let Some(name) = path.strip_prefix("macro.") {
                put(&mut perf, &format!("macros.{name}"), value.clone())
            } else if let Some((node, param)) = node {
                for side in ["voice_nodes", "shared_nodes"] {
                    let list = inst.get_mut(side).and_then(Value::as_array_mut);
                    let list = list.into_iter().flatten();
                    for n in list.filter(|n| n["id"] == node) {
                        n["params"][param] = value.clone();
                    }
                }
                true
            } else if path.starts_with("voice.") {
                put(&mut inst, path, value.clone())
            } else {
                put(&mut perf, path, value.clone())
            };
            if !found {
                is.allowed(
                    path.clone(),
                    "there is no such setting",
                    "node.param, macro.Name, voice.field, or a field of the performance",
                );
            } else if !locks.is_empty() {
                // What cannot be read is refused below.
                let (Ok(performance), Ok(instrument)) =
                    (from_value("", &perf), from_value("", &inst))
                else {
                    break;
                };
                let after = Patch {
                    instrument,
                    performance,
                };
                if let Some(why) = before.touches(path, &after, locks) {
                    is.add(path.clone(), why);
                }
                before = after;
            }
        }
        is.finish()?;
        out.performance = from_value("", &perf)?;
        out.instrument = from_value("", &inst)?;
        let changes = set
            .iter()
            .map(|(p, v)| Change {
                path: p.clone(),
                from: self.get(p),
                to: v.clone(),
            })
            .filter(|c| c.from != c.to)
            .collect();
        Ok((out, changes))
    }

    fn check_locks(&self, registry: &Registry, locks: &[String], is: &mut Issues) {
        let i = &self.instrument;
        let known = |l: &str| {
            if GROUPS.contains(&l) || l == "macro.*" {
                return true;
            }
            if let Some(name) = l.strip_prefix("macro.") {
                return i.macros.iter().any(|m| m.name == name);
            }
            let path = whole(l);
            let (head, param) = path.split_once('.').unwrap_or((path, ""));
            let mut nodes = i.voice_nodes.iter().chain(&i.shared_nodes);
            if let Some(n) = nodes.find(|n| n.id == head) {
                // A module that is not in the registry is refused by the plan.
                let has = |d: &ModuleDef| d.params.iter().any(|p| p.id == param);
                return path == head || (path == l && registry.get(&n.kind).is_none_or(has));
            }
            if head == "voice" {
                let fields = json!(i.voice);
                return path == head || (path == l && fields.get(param).is_some());
            }
            // One value has nothing below it.
            has_field(&self.performance, path)
                && (path == l || !self.get(path).is_number() && !self.get(path).is_string())
        };
        for l in locks {
            if !known(l) {
                is.allowed(
                    "locks",
                    format!("`{l}` names nothing in this patch"),
                    format!("{}, a path, or node.*", GROUPS.join(", ")),
                );
            }
        }
    }

    /// Settings far from each other and from the base within what may vary:
    /// of many seeded draws, those kept lie furthest apart. The same request
    /// gives the same list.
    pub fn explore(
        &self,
        registry: &Registry,
        e: &Explore,
        locks: &[String],
    ) -> Result<Vec<Map<String, Value>>, Rejected> {
        let mut is = Issues::default();
        if !(1..=MOST).contains(&e.count) {
            is.allowed(
                "explore.count",
                format!("{} is out of range", e.count),
                format!("1 to {MOST}"),
            );
        }
        if !(e.amount > 0.0 && e.amount <= 1.0) {
            is.allowed(
                "explore.amount",
                format!("{} is out of range", e.amount),
                "above 0 to 1",
            );
        }
        self.check_locks(registry, locks, &mut is);
        is.finish()?;
        let axes = self.axes(registry, &e.vary, locks)?;
        let key = mix64(u64::from(e.seed) ^ name_key("explore"));
        let origin: Vec<f64> = axes.iter().map(|a| a.at).collect();
        let draws: Vec<Vec<f64>> = (0..e.count * 48)
            .map(|k| {
                axes.iter()
                    .enumerate()
                    .map(|(j, a)| {
                        let r = random_at(key.wrapping_add(mix64(j as u64)), k as i64);
                        let x = (a.at + r * e.amount).clamp(0.0, 1.0);
                        if a.steps > 0 {
                            // A choice takes any of its options.
                            let n = a.steps as f64;
                            let r = r * 0.5 + 0.5;
                            if r < e.amount {
                                ((r / e.amount * (n + 1.0)).floor()).min(n) / n
                            } else {
                                a.at
                            }
                        } else {
                            x
                        }
                    })
                    .collect()
            })
            .collect();
        let far = |a: &[f64], b: &[f64]| a.iter().zip(b).map(|(a, b)| (a - b).powi(2)).sum::<f64>();
        let mut kept: Vec<Vec<f64>> = vec![origin];
        while kept.len() <= e.count {
            let best = draws
                .iter()
                .map(|d| (kept.iter().map(|k| far(k, d)).fold(f64::MAX, f64::min), d))
                .fold((-1.0, &draws[0]), |a, b| if b.0 > a.0 { b } else { a });
            if best.0 <= 1e-9 {
                break;
            }
            kept.push(best.1.clone());
        }
        Ok(kept[1..]
            .iter()
            .map(|k| {
                axes.iter()
                    .zip(k)
                    .filter(|(a, x)| (a.at - *x).abs() > 1e-9)
                    .map(|(a, x)| (a.path.clone(), a.value(*x)))
                    .collect()
            })
            .collect())
    }

    fn axes(
        &self,
        registry: &Registry,
        vary: &[String],
        locks: &[String],
    ) -> Result<Vec<Axis>, Rejected> {
        let mut is = Issues::default();
        let mut paths: BTreeMap<String, Axis> = BTreeMap::new();
        let all = vec!["macro.*".to_string()];
        let vary = if vary.is_empty() { &all } else { vary };
        for v in vary {
            let mut found = false;
            let one = !v.ends_with(".*");
            let mut kept = None;
            if let Some(m) = v.strip_prefix("macro.") {
                for x in self
                    .instrument
                    .macros
                    .iter()
                    .filter(|x| m == "*" || x.name == m)
                {
                    let path = format!("macro.{}", x.name);
                    let at = self
                        .performance
                        .macros
                        .get(&x.name)
                        .copied()
                        .unwrap_or(x.default);
                    match self.kept(&path, locks) {
                        Some(why) => kept = Some(why),
                        None => {
                            paths.insert(path.clone(), Axis::macro_(path, at));
                            found = true;
                        }
                    }
                }
            } else if let Some((node, param)) = v.split_once('.') {
                let i = &self.instrument;
                let nodes = i.voice_nodes.iter().chain(&i.shared_nodes);
                for n in nodes.filter(|n| n.id == node) {
                    let Some(def) = registry.get(&n.kind) else {
                        continue;
                    };
                    for p in def.params.iter().filter(|p| param == "*" || p.id == param) {
                        let path = format!("{node}.{}", p.id);
                        if self.macro_over(&path).is_some() {
                            continue;
                        }
                        if let Some(why) = self.kept(&path, locks) {
                            kept = Some(why);
                            continue;
                        }
                        if let Some(a) = Axis::param(path.clone(), &p.holds, n.params.get(p.id)) {
                            paths.insert(path, a);
                            found = true;
                        }
                    }
                }
            }
            if !found && (one || vary.len() == 1) {
                let why = self
                    .macro_over(v)
                    .map(|m| format!("the macro {m} sets it"))
                    .or(kept.filter(|_| one));
                is.0.push(Issue {
                    path: "explore.vary".into(),
                    problem: format!(
                        "`{v}` leaves nothing to vary: {}",
                        why.unwrap_or_else(|| {
                            "it is locked, moves what is locked, or names no number or choice of this patch".into()
                        })
                    ),
                    allowed: Some("node.param, node.*, macro.Name, macro.*".into()),
                });
            }
        }
        if paths.is_empty() && is.0.is_empty() {
            is.add("explore.vary", "all of it is locked, or names nothing");
        }
        is.finish()?;
        Ok(paths.into_values().collect())
    }
}

/// One setting of a search, from 0 to 1 over its range.
struct Axis {
    path: String,
    at: f64,
    min: f64,
    max: f64,
    log: bool,
    whole: bool,
    options: Vec<Value>,
    /// Steps between options; 0 for a number.
    steps: usize,
}

impl Axis {
    fn macro_(path: String, at: f64) -> Self {
        Axis {
            path,
            at,
            min: 0.0,
            max: 1.0,
            log: false,
            whole: false,
            options: Vec::new(),
            steps: 0,
        }
    }

    fn param(path: String, holds: &Holds, now: Option<&Value>) -> Option<Self> {
        let choice = |options: Vec<Value>, at: usize, path| Axis {
            at: at as f64 / (options.len() - 1) as f64,
            steps: options.len() - 1,
            options,
            ..Axis::macro_(path, 0.0)
        };
        Some(match holds {
            Holds::Number {
                min,
                max,
                default,
                scale,
                whole,
                ..
            } => {
                let log = *scale == Scale::Log;
                let x = now.and_then(Value::as_f64).unwrap_or(*default);
                let at = if log {
                    (x / min).ln() / (max / min).ln()
                } else {
                    (x - min) / (max - min)
                };
                Axis {
                    at: at.clamp(0.0, 1.0),
                    min: *min,
                    max: *max,
                    log,
                    whole: *whole,
                    ..Axis::macro_(path, 0.0)
                }
            }
            Holds::Choice { options, default } => {
                let now = now.and_then(Value::as_str).unwrap_or(default);
                let at = options.iter().position(|o| *o == now).unwrap_or(0);
                choice(options.iter().map(|o| json!(o)).collect(), at, path)
            }
            Holds::Switch { default } => {
                let on = now.and_then(Value::as_bool).unwrap_or(*default);
                choice(vec![json!(false), json!(true)], usize::from(on), path)
            }
            Holds::Points { .. }
            | Holds::Partials
            | Holds::Tables
            | Holds::Frames
            | Holds::Zones => return None,
        })
    }

    fn value(&self, t: f64) -> Value {
        if self.steps > 0 {
            return self.options[(t * self.steps as f64).round() as usize].clone();
        }
        let x = if self.log {
            self.min * (self.max / self.min).powf(t)
        } else {
            self.min + (self.max - self.min) * t
        };
        if self.whole {
            return json!(x.round());
        }
        // Three figures are plenty, and read well.
        let k = 10f64.powi(2 - x.abs().max(1e-6).log10().floor() as i32);
        json!(((x * k).round() / k).clamp(self.min, self.max))
    }
}

/// `a.b[2].c` as steps.
fn steps(path: &str) -> Option<Vec<String>> {
    let mut out = Vec::new();
    for part in path.split('.') {
        let mut bits = part.split('[');
        let name = bits.next()?;
        if name.is_empty() {
            return None;
        }
        out.push(name.to_string());
        for b in bits {
            let i = b.strip_suffix(']')?;
            i.parse::<usize>().ok()?;
            out.push(i.to_string());
        }
    }
    Some(out)
}

fn walk<'a>(v: &'a Value, steps: &[String]) -> Option<&'a Value> {
    steps.iter().try_fold(v, |v, s| match v {
        Value::Array(a) => a.get(s.parse::<usize>().ok()?),
        Value::Object(o) => o.get(s),
        _ => None,
    })
}

/// Sets a value; false when the way to it does not exist. A new field of an
/// object is let through: the reader refuses one it does not know.
fn put(v: &mut Value, path: &str, value: Value) -> bool {
    // A macro's name may hold a dot or a space: it is one step.
    let steps = match path.strip_prefix("macros.") {
        Some(name) => vec!["macros".to_string(), name.to_string()],
        None => match steps(path) {
            Some(s) => s,
            None => return false,
        },
    };
    let mut at = v;
    for (i, s) in steps.iter().enumerate() {
        let last = i + 1 == steps.len();
        at = match at {
            Value::Array(a) => match s.parse::<usize>().ok().and_then(|i| a.get_mut(i)) {
                Some(x) => x,
                None => return false,
            },
            Value::Object(o) => {
                if last || s == "macros" {
                    o.entry(s.clone()).or_insert_with(|| json!({}))
                } else {
                    match o.get_mut(s) {
                        Some(x) => x,
                        None => return false,
                    }
                }
            }
            _ => return false,
        };
    }
    *at = value;
    true
}
