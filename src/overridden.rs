//! Settings that are written in a patch and change nothing, because something
//! else takes their place or an input they need is not connected.

use crate::compile::{NodePlan, Plan};
use crate::patch::{Partial, Voice, VoiceMode};
use crate::registry::{Holds, ParamDef, Setting};
use serde_json::{json, Value};

/// What takes the place of a setting, and what to change instead.
pub(crate) struct Over {
    why: String,
    instead: String,
}

fn over(why: impl Into<String>, instead: impl Into<String>) -> Option<Over> {
    Some(Over {
        why: why.into(),
        instead: instead.into(),
    })
}

/// The parameter of the same module that is used in place of this one: when
/// it is above 0, on, or not at its first option.
pub(crate) fn replaced_by(kind: &str, param: &str) -> Option<&'static str> {
    match (kind, param) {
        ("lfo", "rate_hz") => Some("every"),
        ("delay", "time_ms") => Some("time_beats"),
        ("delay", "right_ms") => Some("right_beats"),
        ("delay", "cross") => Some("ping_pong"),
        ("osc" | "wavetable" | "grains" | "additive", "ratio") => Some("fixed_hz"),
        ("wavetable" | "grains", "bank") => Some("frames"),
        ("additive", "count") => Some("partials"),
        ("additive", "partials") => Some("tables"),
        ("duck", "every_beats" | "offset_beats") => Some("on"),
        _ => None,
    }
}

/// The input without which a parameter does nothing.
fn needs_input(kind: &str, param: &str) -> Option<&'static str> {
    match (kind, param) {
        ("osc", "pm_depth" | "clean") | ("wavetable", "pm_depth") => Some("pm"),
        ("osc" | "wavetable", "fm_depth") => Some("fm"),
        _ => None,
    }
}

/// Whether a value is the default of a parameter.
fn is_default(p: &ParamDef, v: &Value) -> bool {
    match &p.holds {
        Holds::Number { default, .. } => v.as_f64() == Some(*default),
        Holds::Choice { default, .. } => v.as_str() == Some(default),
        Holds::Switch { default } => v.as_bool() == Some(*default),
        _ => false,
    }
}

impl NodePlan<'_> {
    /// The input that a parameter needs, when nothing is connected to it.
    fn missing(&self, param: &str) -> Option<&'static str> {
        let port = needs_input(self.def.id, param)?;
        let k = self.def.inputs.iter().position(|p| p.id == port)?;
        self.inputs[k].is_empty().then_some(port)
    }

    fn lowest(&self, param: &str) -> f64 {
        let k = self.def.params.iter().position(|p| p.id == param);
        k.map_or(0.0, |k| match self.settings[k] {
            Setting::Number(_) => self.bounds[k].0,
            Setting::Choice(i) => i as f64,
            Setting::Switch(on) => f64::from(u8::from(on)),
            Setting::Partials(ref x) => x.len() as f64,
            Setting::Tables(ref x) => x.len() as f64,
            Setting::Frames(ref x) => x.frames().len() as f64,
            _ => 0.0,
        })
    }

    fn highest(&self, param: &str) -> f64 {
        let k = self.def.params.iter().position(|p| p.id == param);
        k.map_or(0.0, |k| self.bounds[k].1)
    }

    /// Why no partial of an `additive` follows this parameter.
    fn no_partial_reads(&self, param: &str) -> Option<Over> {
        let tables = self.lowest("tables") > 0.0;
        let own = self.settings.iter().any(|s| match s {
            Setting::Partials(x) => {
                !tables && !x.is_empty() && x.iter().all(|p| p.decay_s.is_some())
            }
            Setting::Tables(x) => x.iter().any(|t| !t.decay_s.is_empty()),
            _ => false,
        });
        let row = self.highest("count") > 1.0;
        let (mut lone, mut on_pitch) = (!row, !row);
        for s in &self.settings {
            if let Setting::Tables(x) = s {
                if tables {
                    let most = x.iter().map(|t| t.level_db.len()).max();
                    lone = most == Some(1);
                    let mut all = x.iter().flat_map(|t| (0..).map_while(|k| t.partial(k)));
                    on_pitch = all.all(|p| p.ratio == 1.0);
                    break;
                }
            }
            if let Setting::Partials(x) = s {
                if !x.is_empty() {
                    (lone, on_pitch) = (x.len() == 1, x.iter().all(|p| p.ratio == 1.0));
                }
            }
        }
        match param {
            "count" | "partials" if tables => over(
                "`tables` lists the partials",
                "change `tables`, or take it out",
            ),
            "tilt_db" | "stretch" | "inharmonicity" if on_pitch => over(
                "no partial is above or below the pitch",
                "raise `count`, or give the partials another `ratio`",
            ),
            "detune_cents" if lone => over(
                "there is one partial, and the first stays in its place",
                "raise `count`, or list more",
            ),
            "decay_s" | "damping" if own => over(
                "every partial has a `decay_s` of its own",
                "change those, or take one out",
            ),
            "damping" if Partial::holds(self.lowest("decay_s")) => over(
                "`decay_s` is at its top, where the partials hold",
                "lower `decay_s`",
            ),
            "motion_hz" if self.highest("motion_db") <= 0.0 => {
                over("`motion_db` is 0", "raise `motion_db`")
            }
            _ => None,
        }
    }

    /// Why the module does not read this parameter: an input that is not
    /// connected, or another parameter in its place.
    fn unread(&self, param: &str) -> Option<Over> {
        if let Some(port) = self.missing(param) {
            return over(
                format!("nothing is connected to `{port}`"),
                format!("connect an audio node to `{port}`"),
            );
        }
        if self.def.id == "additive" {
            if let Some(o) = self.no_partial_reads(param) {
                return Some(o);
            }
        }
        if self.def.id == "wavetable" {
            if param == "warp_amount" && self.lowest("warp") <= 0.0 {
                return over("`warp` is none", "set `warp`");
            }
            if param == "warp" && self.highest("warp_amount") <= 0.0 {
                return over("`warp_amount` is 0", "raise `warp_amount`");
            }
        }
        if self.def.id == "phaser" && matches!(param, "depth_oct" | "spread") {
            let still = self.highest("rate_hz") <= 0.0 && self.highest(param) > 0.0;
            return over("`rate_hz` is 0", "set `rate_hz`").filter(|_| still);
        }
        let by = replaced_by(self.def.id, param)?;
        if self.lowest(by) <= 0.0 {
            None
        } else if by == "partials" {
            over("`partials` lists them", "change `partials`, or take it out")
        } else if by == "frames" {
            over(
                "`frames` gives the waves",
                "change `frames`, or take it out",
            )
        } else if by == "ping_pong" {
            over(
                "`ping_pong` sends every echo across",
                "turn `ping_pong` off",
            )
        } else if by == "on" {
            over(
                "`on` is triggers, which replace it",
                "change performance.triggers, or set `on` to beats",
            )
        } else {
            over(
                format!("`{by}` is above 0 and replaces it"),
                format!("change `{by}`, or set it to 0"),
            )
        }
    }
}

impl Plan<'_> {
    fn lane_over(&self, target: &str) -> Option<Over> {
        let lanes = &self.performance.automation;
        let i = lanes.iter().position(|l| l.target == target)?;
        over(
            format!("the automation of {target} replaces it"),
            format!("change performance.automation[{i}], or take it out"),
        )
    }

    fn node(&self, id: &str) -> Option<&NodePlan<'_>> {
        self.voice
            .iter()
            .chain(&self.globals)
            .chain(&self.shared)
            .find(|n| n.id == id)
    }

    /// What replaces a macro's map to `node.param`.
    fn map_over(&self, to: &str) -> Option<Over> {
        let (id, param) = to.split_once('.')?;
        let unread = self.node(id).and_then(|n| n.unread(param));
        unread.or_else(|| self.lane_over(to))
    }

    /// Why the `fade_from` of an `lfo` in a voice makes no difference.
    fn fade_from_over(&self, id: &str) -> Option<Over> {
        let n = self.voice.iter().find(|n| n.id == id)?;
        if n.def.id != "lfo" {
            None
        } else if self.instrument.voice.mode == VoiceMode::Poly && !self.ties() {
            over(
                "voice.mode is poly, where every note has a voice of its own",
                "set voice.mode to mono",
            )
        } else if n.highest("fade_in_ms") <= 0.0 {
            over("`fade_in_ms` is 0", "set `fade_in_ms`")
        } else {
            None
        }
    }

    /// Why the `tuning` of a `body` makes no difference.
    fn tuning_over(&self, id: &str) -> Option<Over> {
        let n = self.node(id)?;
        if n.def.id == "body" && n.highest("strings") <= 0.0 {
            over("`strings` is 0", "set `strings`")
        } else {
            None
        }
    }

    /// What replaces a parameter's own value.
    pub(crate) fn param_over(&self, id: &str, param: &str) -> Option<Over> {
        if param == "fade_from" {
            if let Some(o) = self.fade_from_over(id) {
                return Some(o);
            }
        }
        if param == "tuning" {
            if let Some(o) = self.tuning_over(id) {
                return Some(o);
            }
        }
        if param == "hammer" && !self.ties() {
            return over(
                "no note is tied to the one before",
                "give a note `slide`, in `poly` with the `string` of the one before",
            );
        }
        let to = format!("{id}.{param}");
        self.map_over(&to).or_else(|| {
            let macros = &self.instrument.macros;
            let m = macros.iter().find(|m| m.maps.iter().any(|x| x.to == to))?;
            let name = format!("macro.{}", m.name);
            let lane = self.performance.automation.iter();
            let turn = match lane.into_iter().position(|l| l.target == name) {
                Some(i) => format!("change performance.automation[{i}]"),
                None => format!("set {name}"),
            };
            over(
                format!("the macro {} sets it", m.name),
                format!("{turn}, or change the min and max of its map"),
            )
        })
    }

    /// What replaces all that a macro sets.
    fn maps_over(&self, name: &str) -> Option<Over> {
        let m = self.instrument.macros.iter().find(|m| m.name == name)?;
        let all: Option<Vec<Over>> = m.maps.iter().map(|x| self.map_over(&x.to)).collect();
        let first = all?.into_iter().next()?;
        let to: Vec<&str> = m.maps.iter().map(|x| x.to.as_str()).collect();
        over(
            format!(
                "it sets {}, where something else is used ({})",
                to.join(", "),
                first.why
            ),
            first.instead,
        )
    }

    /// What replaces where a macro stands.
    pub(crate) fn macro_over(&self, name: &str) -> Option<Over> {
        self.lane_over(&format!("macro.{name}"))
            .or_else(|| self.maps_over(name))
    }

    /// A notice for every setting that was written and is not heard. A field
    /// that was left out was not asked for and gives none.
    pub(crate) fn overridden(&self) -> Vec<String> {
        let mut out = Vec::new();
        let mut say = |path: String, what: &str, o: Option<Over>| {
            if let Some(Over { why, instead }) = o {
                out.push(format!("{path}: {what} is not heard: {why}; {instead}"));
            }
        };
        let (ins, perf) = (&self.instrument, &self.performance);

        for (list, name) in [
            (&ins.voice_nodes, "voice_nodes"),
            (&ins.shared_nodes, "shared_nodes"),
        ] {
            for (i, n) in list.iter().enumerate() {
                let plan = self.node(&n.id);
                for (param, v) in &n.params {
                    // At its default it asks nothing of what it needs.
                    let rests = plan.is_some_and(|p| {
                        let mut all = p.def.params.iter();
                        (p.missing(param).is_some()
                            || matches!(
                                (p.def.id, param.as_str()),
                                ("lfo", "fade_from") | ("pluck", "hammer") | ("body", "tuning")
                            )
                            || matches!(
                                (p.def.id, param.as_str()),
                                (
                                    "additive",
                                    "tilt_db" | "stretch" | "inharmonicity" | "detune_cents"
                                ) | ("wavetable", "warp" | "warp_amount")
                            ) && p.unread(param).is_some())
                            && all.any(|d| d.id == param && is_default(d, v))
                    });
                    if rests {
                        continue;
                    }
                    let path = format!("instrument.{name}[{i}].params.{param}");
                    let o = self.param_over(&n.id, param);
                    say(path, &v.to_string(), o);
                }
            }
        }
        for n in &self.globals {
            self.without_notes(n, "lfo", &["start", "fade_in_ms", "fade_from"], &mut say);
        }
        for n in &self.shared {
            self.without_notes(n, "amp", &["velocity"], &mut say);
        }

        // These are always written out, so only what differs was asked for.
        let (v, d) = (&ins.voice, Voice::default());
        let mono = v.mode == VoiceMode::Mono;
        for (field, is, was, read) in [
            ("polyphony", json!(v.polyphony), json!(d.polyphony), !mono),
            ("legato", json!(v.legato), json!(d.legato), mono),
            (
                "glide_ms",
                json!(v.glide_ms),
                json!(d.glide_ms),
                mono || self.ties(),
            ),
            ("glide", json!(v.glide), json!(d.glide), mono),
        ] {
            if !read && is != was {
                let (now, other) = if mono {
                    ("mono", "poly")
                } else {
                    ("poly", "mono")
                };
                let o = over(
                    format!("voice.mode is {now}"),
                    format!("set voice.mode to {other}"),
                );
                say(format!("instrument.voice.{field}"), &is.to_string(), o);
            }
        }

        for (i, m) in ins.macros.iter().enumerate() {
            for (k, x) in m.maps.iter().enumerate() {
                let path = format!("instrument.macros[{i}].maps[{k}]");
                say(path, &format!("the map to {}", x.to), self.map_over(&x.to));
            }
        }
        for (i, r) in ins.modulation.iter().enumerate() {
            let o =
                r.to.split_once('.')
                    .and_then(|(id, param)| self.node(id)?.unread(param));
            say(
                format!("instrument.modulation[{i}]"),
                &format!("the route to {}", r.to),
                o,
            );
        }
        for (name, x) in &perf.macros {
            let path = format!("performance.macros.{name}");
            say(path, &x.to_string(), self.macro_over(name));
        }
        for (i, l) in perf.automation.iter().enumerate() {
            let o = match l.target.strip_prefix("macro.") {
                Some(name) => self.maps_over(name),
                None => {
                    (l.target.split_once('.')).and_then(|(id, param)| self.node(id)?.unread(param))
                }
            };
            say(
                format!("performance.automation[{i}]"),
                &format!("the lane of {}", l.target),
                o,
            );
        }
        out
    }

    /// Settings that only a voice reads, of a shared node of type `kind`.
    fn without_notes(
        &self,
        n: &NodePlan,
        kind: &str,
        params: &[&str],
        say: &mut impl FnMut(String, &str, Option<Over>),
    ) {
        if n.def.id != kind {
            return;
        }
        let list = &self.instrument.shared_nodes;
        let Some(i) = list.iter().position(|x| x.id == n.id) else {
            return;
        };
        for p in n.def.params.iter().filter(|p| params.contains(&p.id)) {
            if let Some(v) = list[i].params.get(p.id).filter(|v| !is_default(p, v)) {
                say(
                    format!("instrument.shared_nodes[{i}].params.{}", p.id),
                    &v.to_string(),
                    over(
                        "the shared graph has no note to read it with",
                        "put the node in voice_nodes",
                    ),
                );
            }
        }
    }
}
