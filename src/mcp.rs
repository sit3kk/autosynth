//! The Model Context Protocol, whatever carries it: the tools, and an answer
//! to each JSON-RPC message, in revision 2026-07-28, where each request names
//! its version, and the two before it, which open with `initialize`.
//! <https://modelcontextprotocol.io/specification/2026-07-28>
//!
//! Nothing here reads a clock, starts a thread or makes a file. A [`Host`]
//! says how a server differs, an [`Output`] takes what is rendered.

use crate::audit::{audit_limited, MOST_WORK as AUDIT_WORK};
use crate::measure::{measure, Sound};
use crate::patch::from_value;
use crate::sample::names_in;
use crate::variant::Patch;
use crate::{presets, Issue, Options, Plan, Registry, Rejected, Rendered, FORMAT, MOST_WORK};
use serde::Deserialize;
use serde_json::{json, Map, Value};
use std::path::PathBuf;

/// The revision without a handshake.
pub const VERSION: &str = "2026-07-28";
/// Revisions with a handshake, the latest first.
pub const HANDSHAKE: [&str; 2] = ["2025-11-25", "2025-06-18"];
/// The longest message a server should read.
pub const MOST_BYTES: usize = 512 << 10;

const PARSE: i64 = -32700;
/// No request, or one too long.
pub const REQUEST: i64 = -32600;
const METHOD: i64 = -32601;
const PARAMS: i64 = -32602;
/// A tool broke down.
pub const INTERNAL: i64 = -32603;
/// No such revision.
pub const UNSUPPORTED: i64 = -32022;

const INSTRUCTIONS: &str = "A synthesizer controlled by JSON patches. \
Call describe with `format` for how a patch is written, list_modules for the modules and presets, \
describe for the parameters of a module or the patch of a preset. \
A preset is often the quickest start: name it as `preset` instead of a `patch`, \
and change settings of either by path with `set`, such as {\"macro.Brightness\": 0.8}. \
Then call check_patch until there are no issues, \
audit_patch for what is likely wrong with the sound, \
render_patch for a WAV file and its measurements.";

/// How a server differs from another.
pub struct Host {
    /// What `file` of render_patch is.
    pub file: &'static str,
    /// What render_patch gives.
    pub render: &'static str,
    /// The sample rates it renders at; empty for any the engine takes.
    pub rates: &'static [u32],
    /// The most a call may take.
    pub limits: Limits,
    /// The page that shows a render, in a client that can show one.
    pub view: Option<View>,
}

/// The most a call may take, beside the limits of the engine.
pub struct Limits {
    /// Estimated seconds of work of a render.
    pub work: f64,
    /// Estimated bytes of working buffers.
    pub memory_bytes: u64,
    /// Secondary ceiling for effects made of many smaller buffers.
    pub effect_bytes: u64,
    /// Seconds of sound of a render.
    pub seconds: f64,
}

impl Limits {
    /// Those of the engine.
    pub const ENGINE: Limits = Limits {
        work: MOST_WORK,
        memory_bytes: u64::MAX,
        effect_bytes: u64::MAX,
        seconds: f64::INFINITY,
    };

    /// An error when a render is over them.
    pub fn allow(&self, plan: &Plan, o: &Options) -> Result<crate::Cost, Rejected> {
        let cost = plan.cost(&Options {
            most_work: self.work,
            ..*o
        })?;
        let cost = self.buffers(plan, o, cost)?;
        let seconds = cost.frames as f64 / f64::from(o.rate);
        if seconds > self.seconds {
            return Err(issue(
                "performance",
                format!("{seconds:.1} s of sound are too long for this server"),
                format!("at most {} s; render a `part` of it", self.seconds),
            ));
        }
        Ok(cost)
    }

    fn buffers(
        &self,
        plan: &Plan,
        o: &Options,
        mut cost: crate::Cost,
    ) -> Result<crate::Cost, Rejected> {
        if self.memory_bytes == u64::MAX && self.effect_bytes == u64::MAX {
            return Ok(cost);
        }
        let effects = plan.extra_buffers(o);
        cost.memory_bytes += effects;
        let bytes = cost.memory_bytes;
        if bytes <= self.memory_bytes {
            if effects > self.effect_bytes {
                return Err(Rejected::one(
                    "instrument",
                    "the effect buffers exceed this server's smaller allocation area; lower oversample or use fewer effects",
                ));
            }
            return Ok(cost);
        }
        Err(Rejected::one(
            "instrument",
            format!(
                "the render would hold about {:.0} MB, over the {:.0} MB of this server; lower oversample or the length, or take out buses or rooms",
                bytes as f64 * 1e-6,
                self.memory_bytes as f64 * 1e-6
            ),
        ))
    }
}

/// An MCP App: <https://modelcontextprotocol.io/extensions/apps>.
pub struct View {
    /// Starts with `ui://`.
    pub uri: &'static str,
    /// The page.
    pub html: &'static str,
    /// The origins it loads from.
    pub origins: Vec<String>,
}

const VIEW_TYPE: &str = "text/html;profile=mcp-app";

/// Where a server puts what it renders.
pub trait Output {
    /// Before a render: whether `name` can be taken.
    fn begin(&mut self, name: &str) -> Result<(), Rejected>;
    /// Keeps the sound. Gives an object that says where it is; the report and
    /// the measures are added to it.
    fn end(&mut self, sound: &Rendered) -> Result<Value, Rejected>;
}

fn reply(id: &Value, modern: bool, mut result: Value) -> Value {
    if modern {
        result["resultType"] = json!("complete");
        result["_meta"] = json!({"io.modelcontextprotocol/serverInfo": me()});
    }
    json!({"jsonrpc": "2.0", "id": id, "result": result})
}

/// An error that answers `id`, or a message without a usable one.
pub fn error(id: Option<&Value>, code: i64, message: &str) -> Value {
    let mut e = json!({"jsonrpc": "2.0", "error": {"code": code, "message": message}});
    if let Some(id) = id {
        e["id"] = id.clone();
    }
    e
}

fn me() -> Value {
    json!({"name": "autosynth", "title": "autosynth", "version": env!("CARGO_PKG_VERSION")})
}

/// What to do about a message.
pub enum Asked {
    /// Send this.
    Answer(Value),
    /// Run this, then send what it gives.
    Call(Call),
    /// Stop the call with this id.
    Cancel(Value),
    /// Nothing: a notification.
    Nothing,
}

/// Reads one message. `shaken` says whether `initialize` came: then requests
/// need not name their version.
pub fn ask(line: &[u8], shaken: &mut bool, host: &Host) -> Asked {
    let m: Value = match serde_json::from_slice(line) {
        Ok(m) => m,
        Err(e) => return Asked::Answer(error(None, PARSE, &e.to_string())),
    };
    let id = m.get("id");
    let good = id.filter(|i| i.is_string() || i.is_i64() || i.is_u64());
    let Some(method) = m["method"].as_str().filter(|_| m["jsonrpc"] == "2.0") else {
        return Asked::Answer(error(good, REQUEST, "this is no JSON-RPC 2.0 request"));
    };
    if id.is_none() {
        return if method == "notifications/cancelled" {
            Asked::Cancel(m["params"]["requestId"].clone())
        } else {
            Asked::Nothing
        };
    }
    let Some(id) = good else {
        return Asked::Answer(error(None, REQUEST, "id must be a string or an integer"));
    };
    let params = match m.get("params") {
        None => Map::new(),
        Some(Value::Object(p)) => p.clone(),
        Some(_) => return Asked::Answer(error(Some(id), PARAMS, "params must be an object")),
    };
    request(id, method, params, shaken, host).unwrap_or_else(|(code, why)| {
        let mut e = error(Some(id), code, &why);
        if code == UNSUPPORTED {
            let asked = &m["params"]["_meta"]["io.modelcontextprotocol/protocolVersion"];
            e["error"]["data"] = json!({"supported": [VERSION], "requested": asked});
        }
        Asked::Answer(e)
    })
}

fn request(
    id: &Value,
    method: &str,
    params: Map<String, Value>,
    shaken: &mut bool,
    host: &Host,
) -> Result<Asked, (i64, String)> {
    if method == "initialize" {
        let Some(asked) = params.get("protocolVersion").and_then(Value::as_str) else {
            return Err((PARAMS, "protocolVersion is missing".into()));
        };
        *shaken = true;
        let version = HANDSHAKE.iter().find(|v| **v == asked);
        return Ok(Asked::Answer(reply(
            id,
            false,
            json!({"protocolVersion": version.unwrap_or(&HANDSHAKE[0]),
                "capabilities": capabilities(host), "serverInfo": me(),
                "instructions": INSTRUCTIONS}),
        )));
    }
    let meta = |k: &str| {
        let m = params.get("_meta")?;
        m.get(format!("io.modelcontextprotocol/{k}"))
    };
    let modern = match meta("protocolVersion") {
        None if *shaken || method == "ping" => false,
        None => {
            return Err((
                PARAMS,
                format!(
                    "params._meta names no io.modelcontextprotocol/protocolVersion ({VERSION}), and there was no initialize ({})",
                    HANDSHAKE.join(", ")
                ),
            ))
        }
        Some(Value::String(v)) if v == VERSION => {
            if !meta("clientCapabilities").is_some_and(Value::is_object) {
                return Err((
                    PARAMS,
                    "params._meta has no io.modelcontextprotocol/clientCapabilities".into(),
                ));
            }
            true
        }
        Some(Value::String(_)) => {
            return Err((UNSUPPORTED, "Unsupported protocol version".into()))
        }
        Some(_) => return Err((PARAMS, "the protocol version must be a string".into())),
    };
    let lasting = |mut result: Value| {
        if modern {
            result["ttlMs"] = json!(3_600_000);
            result["cacheScope"] = json!("public");
        }
        Ok(Asked::Answer(reply(id, modern, result)))
    };
    match method {
        "ping" if !modern => Ok(Asked::Answer(reply(id, false, json!({})))),
        "server/discover" if modern => lasting(json!({"supportedVersions": [VERSION],
            "capabilities": capabilities(host), "instructions": INSTRUCTIONS})),
        "tools/list" if params.get("cursor").is_some_and(|c| !c.is_null()) => Err((
            PARAMS,
            "there is no such cursor: the list is one page".into(),
        )),
        "tools/list" => lasting(json!({"tools": tools(host)})),
        "tools/call" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let Some(tool) = Tool::ALL.into_iter().find(|t| t.name() == name) else {
                return Err((PARAMS, format!("Unknown tool: {name}")));
            };
            let args = match params.get("arguments") {
                None | Some(Value::Null) => json!({}),
                Some(a) if a.is_object() => a.clone(),
                Some(_) => return Err((PARAMS, "arguments must be an object".into())),
            };
            Ok(Asked::Call(Call {
                id: id.clone(),
                modern,
                tool,
                args,
            }))
        }
        "resources/list" if host.view.is_some() => {
            let all = host.view.iter();
            let all = all.map(|v| json!({"uri": v.uri, "name": "player", "mimeType": VIEW_TYPE}));
            lasting(json!({"resources": all.collect::<Vec<_>>()}))
        }
        "resources/templates/list" if host.view.is_some() => {
            lasting(json!({"resourceTemplates": []}))
        }
        "resources/read" if host.view.is_some() => {
            let uri = params.get("uri").and_then(Value::as_str);
            let Some(v) = host.view.iter().find(|v| Some(v.uri) == uri) else {
                return Err((PARAMS, "Resource not found".into()));
            };
            lasting(
                json!({"contents": [{"uri": v.uri, "mimeType": VIEW_TYPE, "text": v.html,
                "_meta": {"ui": {"csp": {"resourceDomains": v.origins, "connectDomains": v.origins},
                    "prefersBorder": true}}}]}),
            )
        }
        _ => Err((METHOD, format!("Method not found: {method}"))),
    }
}

fn capabilities(host: &Host) -> Value {
    match host.view {
        Some(_) => json!({"tools": {}, "resources": {}}),
        None => json!({"tools": {}}),
    }
}

#[derive(Clone, Copy)]
enum Tool {
    List,
    Describe,
    Check,
    Audit,
    Render,
}

impl Tool {
    const ALL: [Tool; 5] = [
        Tool::List,
        Tool::Describe,
        Tool::Check,
        Tool::Audit,
        Tool::Render,
    ];

    fn name(self) -> &'static str {
        match self {
            Tool::List => "list_modules",
            Tool::Describe => "describe",
            Tool::Check => "check_patch",
            Tool::Audit => "audit_patch",
            Tool::Render => "render_patch",
        }
    }
}

fn tools(host: &Host) -> Value {
    let source = json!({
        "patch": {
            "type": "object",
            "description": "The patch itself. Give this or `preset`.",
            "properties": {"instrument": {"type": "object"}, "performance": {"type": "object"}},
            "required": ["instrument", "performance"]
        },
        "preset": {"type": "string", "description": "The id of a preset, which plays its example phrase."},
        "set": {
            "type": "object",
            "description": "Settings to change first, by path: {\"macro.Brightness\": 0.8, \"filt.resonance\": 0.4, \"bpm\": 128, \"notes\": [...]}."
        }
    });
    let mut render = source.clone();
    render["file"] = json!({
        "type": "string",
        "description": host.file,
        "maxLength": MOST_NAME
    });
    render["rate"] = json!({"type": "integer", "minimum": 22050, "maximum": 192_000, "default": 48_000,
        "description": "Sample rate in Hz."});
    if !host.rates.is_empty() {
        render["rate"] = json!({"type": "integer", "enum": host.rates, "default": 48_000,
            "description": "Sample rate in Hz."});
    }
    render["part"] = json!({
        "type": "object",
        "description": "Render only this part.",
        "properties": {"from_beat": {"type": "number"}, "beats": {"type": "number"}},
        "required": ["from_beat", "beats"],
        "additionalProperties": false
    });
    let tool = |t: Tool, title: &str, about: &str, properties: Value, required: Value| {
        json!({
            "name": t.name(),
            "title": title,
            "description": about,
            "inputSchema": {"type": "object", "properties": properties, "required": required,
                "additionalProperties": false},
            "annotations": {
                "title": title,
                "readOnlyHint": !matches!(t, Tool::Render),
                "destructiveHint": false,
                "idempotentHint": true,
                "openWorldHint": false
            }
        })
    };
    let mut all = json!([
        tool(
            Tool::List,
            "List modules and presets",
            "Every module type and every preset, a line each. With `kind`, only the presets of that kind.",
            json!({"kind": {"type": "string", "enum": presets::KINDS}}),
            json!([])
        ),
        tool(
            Tool::Describe,
            "Describe a module, a preset or the format",
            "A module: its inputs and parameters with ranges, defaults and units. A preset: its whole patch. `format`: how a patch is written; read it before writing one.",
            json!({"id": {"type": "string", "description": "A module type, a preset id, or `format`."}}),
            json!(["id"])
        ),
        tool(
            Tool::Check,
            "Check a patch",
            "Whether a patch can be rendered, without rendering it. Gives each issue with its path, the problem and what is allowed there, up to 12 at once; a field of the wrong name or type hides the issues behind it, so check again after a repair. For a good patch: notices and the cost.",
            source.clone(),
            json!([])
        ),
        tool(
            Tool::Audit,
            "Find what is wrong with a sound",
            "Plays a patch or a preset in a fixed set of short probes, single notes, a loud chord, every macro at its ends, another sample rate, and lists what it finds: silence, a bent peak, a pitch off the note, clicks, loss in mono, DC, a sound that does not end, a macro that does nothing. Each finding has its level, the setting to look at, the probes, a figure with its limit, and a hint. A `fault` is hardly ever meant and makes `pass` false; a `warning` can be. `pass` is null when no fault was found but the patch is too heavy to play every probe; `skipped` then lists those left out, and nothing is known about them. Mostly takes under 20 s; a heavy patch up to about 30 s of processor time, which can be a minute on a busy machine.",
            source,
            json!([])
        ),
        tool(
            Tool::Render,
            "Render a patch to a WAV file",
            host.render,
            render,
            json!(["file"])
        ),
    ]);
    if let Some(v) = &host.view {
        all[4]["_meta"] = json!({"ui": {"resourceUri": v.uri}});
    }
    all
}

fn refused(r: &Rejected) -> Value {
    let mut v = told_as(json!({"issues": r.issues}));
    v["isError"] = json!(true);
    v
}

fn told_as(v: Value) -> Value {
    json!({"content": [{"type": "text", "text": v.to_string()}], "structuredContent": v, "isError": false})
}

/// One issue, with what is allowed there.
pub fn issue(path: &str, problem: impl Into<String>, allowed: impl Into<String>) -> Rejected {
    Rejected {
        issues: vec![Issue {
            path: path.into(),
            problem: problem.into(),
            allowed: Some(allowed.into()),
        }],
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Kind {
    kind: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Which {
    id: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Given {
    patch: Option<Value>,
    preset: Option<String>,
    set: Option<Map<String, Value>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Part {
    from_beat: f64,
    beats: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Render {
    patch: Option<Value>,
    preset: Option<String>,
    set: Option<Map<String, Value>>,
    file: String,
    rate: Option<u32>,
    part: Option<Part>,
}

impl Given {
    fn read(&self) -> Result<Patch, Rejected> {
        let p = match (&self.patch, &self.preset) {
            (Some(v @ Value::Object(_)), None) => Patch::from_json(v)?,
            (Some(_), None) => {
                return Err(issue(
                    "patch",
                    "it is not an object",
                    "{\"instrument\": ..., \"performance\": ...}",
                ))
            }
            (None, Some(id)) => presets::get(id)
                .ok_or_else(|| {
                    issue(
                        "preset",
                        format!("there is no preset `{id}`"),
                        "an id of list_modules",
                    )
                })?
                .patch()?,
            _ => {
                return Err(issue(
                    "patch",
                    "give one of `patch` and `preset`",
                    "a patch, or the id of a preset",
                ))
            }
        };
        match &self.set {
            Some(set) => Ok(p.with(set, &[])?.0),
            None => Ok(p),
        }
    }
}

/// What the calls work with.
pub struct Tools<'a> {
    /// The modules.
    pub registry: Registry,
    /// The server.
    pub host: &'a Host,
    /// Where renders go.
    pub output: &'a mut dyn Output,
    /// The folder of the recordings.
    pub samples: Option<PathBuf>,
}

impl Tools<'_> {
    /// The registry with the recordings a patch names.
    fn registry(&mut self, p: &Patch) -> Result<&Registry, Rejected> {
        if let Some(dir) = &self.samples {
            let read = self.registry.read_samples(dir, &p.instrument);
            read.map_err(no_samples)?;
        }
        Ok(&self.registry)
    }
}

fn no_samples(e: String) -> Rejected {
    issue(
        "samples",
        e,
        "a folder that can be read; the server takes one as --samples",
    )
}

/// A call of a tool.
pub struct Call {
    /// Of the request.
    pub id: Value,
    modern: bool,
    tool: Tool,
    args: Value,
}

impl Call {
    /// Of the tool.
    pub fn name(&self) -> &'static str {
        self.tool.name()
    }

    /// The answer; none when `stop` says that the client gave it up.
    pub fn run(&self, t: &mut Tools, stop: &dyn Fn() -> bool) -> Option<Value> {
        if stop() {
            return None;
        }
        let done = match self.tool {
            Tool::List => self.list(t).map(Some),
            Tool::Describe => self.describe(&t.registry).map(Some),
            Tool::Check => self.check(t).map(Some),
            Tool::Audit => self.audit(t, stop),
            Tool::Render => self.render(t, stop),
        };
        match done {
            Ok(v) => v.map(|v| self.answer(told_as(v))),
            Err(e) => Some(self.refuse(&e)),
        }
    }

    /// Estimated seconds of work of the call, for a server that counts them; 0
    /// for one that renders nothing or will be refused.
    pub fn work(&self, t: &mut Tools) -> f64 {
        match self.tool {
            Tool::List | Tool::Describe | Tool::Check => 0.0,
            Tool::Audit => AUDIT_WORK,
            Tool::Render => self.asked(t).map_or(0.0, |(p, o)| {
                let limits = &t.host.limits;
                let plan = t.registry(&p).and_then(|r| p.plan(r));
                plan.and_then(|p| limits.allow(&p, &o))
                    .map_or(0.0, |c| c.estimated_seconds)
            }),
        }
    }

    /// The answer to a call that is not run.
    pub fn refuse(&self, why: &Rejected) -> Value {
        self.answer(refused(why))
    }

    fn answer(&self, result: Value) -> Value {
        reply(&self.id, self.modern, result)
    }

    fn list(&self, t: &Tools) -> Result<Value, Rejected> {
        let Kind { kind } = from_value("", &self.args)?;
        if let Some(kind) = kind {
            let of: Vec<Value> = presets::of_kind(&kind).map(presets::Preset::line).collect();
            if of.is_empty() {
                let problem = format!("there is no kind `{kind}`");
                return Err(issue("kind", problem, presets::KINDS.join(", ")));
            }
            return Ok(json!({"presets": of}));
        }
        let presets: Vec<Value> = presets::PRESETS.iter().map(presets::Preset::line).collect();
        let mut all = json!({"modules": t.registry.catalog(), "presets": presets});
        if let Some(dir) = &t.samples {
            let mut names = names_in(dir).map_err(no_samples)?;
            all["samples"] = json!({"count": names.usable.len()});
            names.usable.truncate(MOST_LISTED);
            all["samples"]["names"] = json!(names.usable);
            if !names.refused.is_empty() {
                names.refused.truncate(MOST_LISTED);
                let refused = names.refused.iter();
                let refused = refused.map(|(n, why)| json!({"name": n, "problem": why}));
                all["samples"]["refused"] = refused.collect();
            }
        }
        Ok(all)
    }

    fn describe(&self, r: &Registry) -> Result<Value, Rejected> {
        let Which { id } = from_value("", &self.args)?;
        if id == "format" {
            return Ok(json!({"format": FORMAT}));
        }
        if let Some(d) = r.get(&id) {
            return Ok(json!({"module": d.describe()}));
        }
        if let Some(p) = presets::get(&id) {
            let mut v = p.value();
            return Ok(json!({"preset": id, "about": v["about"].take(),
                "patch": {"instrument": v["instrument"].take(), "performance": v["example"].take()}}));
        }
        Err(issue(
            "id",
            format!("there is no module and no preset `{id}`"),
            "a name of list_modules, or `format`",
        ))
    }

    fn check(&self, t: &mut Tools) -> Result<Value, Rejected> {
        let given: Given = from_value("", &self.args)?;
        let limits = &t.host.limits;
        let checked = given.read().and_then(|p| {
            let plan = p.plan(t.registry(&p)?)?;
            let cost = limits.allow(&plan, &Options::default())?;
            Ok(json!({"ok": true, "issues": [], "notices": plan.notices(), "cost": cost}))
        });
        Ok(checked.unwrap_or_else(|e| json!({"ok": false, "issues": e.issues})))
    }

    fn audit(&self, t: &mut Tools, stop: &dyn Fn() -> bool) -> Result<Option<Value>, Rejected> {
        let given: Given = from_value("", &self.args)?;
        let p = given.read()?;
        let limits = &t.host.limits;
        let r = t.registry(&p)?;
        if limits.memory_bytes != u64::MAX || limits.effect_bytes != u64::MAX {
            let plan = p.plan(r)?;
            let o = Options::default();
            limits.buffers(&plan, &o, plan.estimate(&o)?)?;
        }
        let done = audit_limited(&p, r, stop, &|plan, o, cost| {
            limits.buffers(plan, o, cost).is_ok()
        })?;
        Ok(done.map(|a| json!(a)))
    }

    /// The patch and the options of a render, once its file can be taken.
    fn asked(&self, t: &mut Tools) -> Result<(Patch, Options), Rejected> {
        let a: Render = from_value("", &self.args)?;
        t.output.begin(&a.file)?;
        let given = Given {
            patch: a.patch,
            preset: a.preset,
            set: a.set,
        };
        let mut o = Options::default();
        o.rate = a.rate.unwrap_or(o.rate);
        o.window = a.part.map(|p| (p.from_beat, p.beats));
        let rates = t.host.rates;
        if !rates.is_empty() && !rates.contains(&o.rate) {
            let allowed: Vec<String> = rates.iter().map(u32::to_string).collect();
            return Err(issue(
                "rate",
                format!("{} Hz is no rate of this server", o.rate),
                allowed.join(", "),
            ));
        }
        Ok((given.read()?, o))
    }

    fn render(&self, t: &mut Tools, stop: &dyn Fn() -> bool) -> Result<Option<Value>, Rejected> {
        let (p, o) = self.asked(t)?;
        let limits = &t.host.limits;
        let plan = p.plan(t.registry(&p)?)?;
        let limited = limits.work < MOST_WORK
            || limits.memory_bytes != u64::MAX
            || limits.effect_bytes != u64::MAX
            || limits.seconds.is_finite();
        let cost = limited.then(|| limits.allow(&plan, &o)).transpose()?;
        let Some(mut x) = plan.render_until(&o, stop)? else {
            return Ok(None);
        };
        if let Some(cost) = cost {
            x.report.cost = cost;
        }
        if stop() {
            return Ok(None);
        }
        let mut told = t.output.end(&x)?;
        told["report"] = json!(x.report);
        told["measures"] = json!(measure(&Sound {
            rate: x.rate,
            left: &x.left,
            right: &x.right,
        }));
        Ok(Some(told))
    }
}

/// The longest name of a file.
pub const MOST_NAME: usize = 100;
/// Names of recordings that list_modules gives.
const MOST_LISTED: usize = 500;

/// An error unless `name` is a plain file name on any system.
pub fn plain(name: &str) -> Result<(), Rejected> {
    let plain = name.len() <= MOST_NAME
        && name.starts_with(|c: char| c.is_ascii_alphanumeric())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || ".-_".contains(c))
        && name.ends_with(".wav");
    // Windows opens a device for these, whatever follows the dot.
    let stem = name.split('.').next().unwrap_or("").to_ascii_lowercase();
    let device = matches!(stem.as_str(), "con" | "prn" | "aux" | "nul")
        || stem.len() == 4
            && (stem.starts_with("com") || stem.starts_with("lpt"))
            && stem.ends_with(|c: char| c.is_ascii_digit());
    if !plain || device {
        return Err(issue(
            "file",
            "it is not a plain file name",
            format!("letters, digits, `.`, `_` and `-`, at most {MOST_NAME}, ending in .wav"),
        ));
    }
    Ok(())
}
