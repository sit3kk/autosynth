//! The Model Context Protocol over stdin and stdout, one JSON-RPC message a
//! line: revision 2026-07-28, where each request names its version, and the
//! two before it, which open with `initialize`.
//! <https://modelcontextprotocol.io/specification/2026-07-28>
//!
//! Tool calls run one at a time on a thread of their own, so that a ping or a
//! cancellation is read while a render goes on.

use super::told;
use autosynth::audit::audit_until;
use autosynth::patch::from_value;
use autosynth::sample::names_in;
use autosynth::variant::Patch;
use autosynth::{presets, wav, Issue, Options, Registry, Rejected, FORMAT};
use serde::Deserialize;
use serde_json::{json, Map, Value};
use std::io::{BufRead, Read, Write};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{sync_channel, SyncSender, TrySendError};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

const VERSION: &str = "2026-07-28";
/// Revisions with a handshake, the latest first.
const HANDSHAKE: [&str; 2] = ["2025-11-25", "2025-06-18"];
/// The longest message that is read.
const MOST_BYTES: usize = 512 << 10;
const MOST_WAITING: usize = 16;
const FOLDER: &str = "autosynth-out";

const PARSE: i64 = -32700;
const REQUEST: i64 = -32600;
const METHOD: i64 = -32601;
const PARAMS: i64 = -32602;
const INTERNAL: i64 = -32603;
const UNSUPPORTED: i64 = -32022;

const INSTRUCTIONS: &str = "A synthesizer controlled by JSON patches. \
Call describe with `format` for how a patch is written, list_modules for the modules and presets, \
describe for the parameters of a module or the patch of a preset. \
A preset is often the quickest start: name it as `preset` instead of a `patch`, \
and change settings of either by path with `set`, such as {\"macro.Brightness\": 0.8}. \
Then call check_patch until there are no issues, \
audit_patch for what is likely wrong with the sound, \
render_patch for a WAV file and its measurements.";

/// Answers until the input ends and the calls that came in are done.
pub fn serve(out: Option<&str>, samples: Option<&str>) -> Result<(), String> {
    let folder = Folder {
        path: PathBuf::from(out.unwrap_or(FOLDER)),
    };
    let samples = samples.map(PathBuf::from);
    if let Some(dir) = &samples {
        names_in(dir)?;
    }
    let running = Running::default();
    std::thread::scope(|s| {
        let (calls, waiting) = sync_channel::<Call>(MOST_WAITING);
        let running = &running;
        s.spawn(move || {
            let mut tools = Tools {
                registry: Registry::standard(),
                folder,
                samples,
            };
            for call in waiting {
                let done = catch_unwind(AssertUnwindSafe(|| call.run(&mut tools)));
                running.remove(&call.stop);
                match done {
                    Ok(Some(result)) => send(&reply(&call.id, call.modern, result)),
                    Ok(None) => {}
                    Err(_) => send(&error(Some(&call.id), INTERNAL, "the tool failed")),
                }
            }
        });
        let mut session = Session {
            shaken: false,
            running,
            calls,
        };
        let mut input = std::io::stdin().lock();
        while let Some(line) = read(&mut input).map_err(|e| format!("stdin: {e}"))? {
            let answer = match line {
                Some(line) if line.trim_ascii().is_empty() => None,
                Some(line) => session.message(&line),
                None => Some(error(
                    None,
                    REQUEST,
                    &format!("a message is over {MOST_BYTES} bytes"),
                )),
            };
            if let Some(a) = answer {
                send(&a);
            }
        }
        Ok(())
    })
}

/// The next line, `Some(None)` for one that is too long, `None` at the end.
fn read(input: &mut impl BufRead) -> std::io::Result<Option<Option<Vec<u8>>>> {
    let mut line = Vec::new();
    let most = MOST_BYTES as u64 + 1;
    if input.by_ref().take(most).read_until(b'\n', &mut line)? == 0 {
        return Ok(None);
    }
    if line.len() <= MOST_BYTES || line.ends_with(b"\n") {
        return Ok(Some(Some(line)));
    }
    loop {
        let more = input.fill_buf()?;
        if more.is_empty() {
            return Ok(Some(None));
        }
        let end = more.iter().position(|b| *b == b'\n');
        let n = end.map_or(more.len(), |k| k + 1);
        input.consume(n);
        if end.is_some() {
            return Ok(Some(None));
        }
    }
}

fn send(message: &Value) {
    let mut out = std::io::stdout().lock();
    if writeln!(out, "{message}")
        .and_then(|()| out.flush())
        .is_err()
    {
        // Nobody listens any more.
        std::process::exit(1);
    }
}

fn reply(id: &Value, modern: bool, mut result: Value) -> Value {
    if modern {
        result["resultType"] = json!("complete");
        result["_meta"] = json!({"io.modelcontextprotocol/serverInfo": me()});
    }
    json!({"jsonrpc": "2.0", "id": id, "result": result})
}

fn error(id: Option<&Value>, code: i64, message: &str) -> Value {
    let mut e = json!({"jsonrpc": "2.0", "error": {"code": code, "message": message}});
    if let Some(id) = id {
        e["id"] = id.clone();
    }
    e
}

fn me() -> Value {
    json!({"name": "autosynth", "title": "autosynth", "version": env!("CARGO_PKG_VERSION")})
}

/// The calls that wait or run, each with what stops it.
#[derive(Default)]
struct Running(Mutex<Vec<(Value, Arc<AtomicBool>)>>);

impl Running {
    fn with<T>(&self, f: impl FnOnce(&mut Vec<(Value, Arc<AtomicBool>)>) -> T) -> T {
        f(&mut self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }

    fn add(&self, id: &Value) -> Arc<AtomicBool> {
        let stop = Arc::new(AtomicBool::new(false));
        self.with(|v| v.push((id.clone(), stop.clone())));
        stop
    }

    fn remove(&self, stop: &Arc<AtomicBool>) {
        self.with(|v| v.retain(|(_, s)| !Arc::ptr_eq(s, stop)));
    }

    fn stop(&self, id: &Value) {
        self.with(|v| {
            for (_, stop) in v.iter().filter(|(i, _)| i == id) {
                stop.store(true, Ordering::Relaxed);
            }
        });
    }
}

struct Session<'a> {
    /// Whether `initialize` came: then requests need not name their version.
    shaken: bool,
    running: &'a Running,
    calls: SyncSender<Call>,
}

impl Session<'_> {
    fn message(&mut self, line: &[u8]) -> Option<Value> {
        let m: Value = match serde_json::from_slice(line) {
            Ok(m) => m,
            Err(e) => return Some(error(None, PARSE, &e.to_string())),
        };
        let id = m.get("id");
        let good = id.filter(|i| i.is_string() || i.is_i64() || i.is_u64());
        let Some(method) = m["method"].as_str().filter(|_| m["jsonrpc"] == "2.0") else {
            return Some(error(good, REQUEST, "this is no JSON-RPC 2.0 request"));
        };
        if id.is_none() {
            if method == "notifications/cancelled" {
                self.running.stop(&m["params"]["requestId"]);
            }
            return None;
        }
        let Some(id) = good else {
            return Some(error(None, REQUEST, "id must be a string or an integer"));
        };
        let params = match m.get("params") {
            None => Map::new(),
            Some(Value::Object(p)) => p.clone(),
            Some(_) => return Some(error(Some(id), PARAMS, "params must be an object")),
        };
        self.request(id, method, params)
            .unwrap_or_else(|(code, why)| {
                let mut e = error(Some(id), code, &why);
                if code == UNSUPPORTED {
                    let asked = &m["params"]["_meta"]["io.modelcontextprotocol/protocolVersion"];
                    e["error"]["data"] = json!({"supported": [VERSION], "requested": asked});
                }
                Some(e)
            })
    }

    /// The answer; none when the call gives it later.
    fn request(
        &mut self,
        id: &Value,
        method: &str,
        params: Map<String, Value>,
    ) -> Result<Option<Value>, (i64, String)> {
        if method == "initialize" {
            let Some(asked) = params.get("protocolVersion").and_then(Value::as_str) else {
                return Err((PARAMS, "protocolVersion is missing".into()));
            };
            self.shaken = true;
            let version = HANDSHAKE.iter().find(|v| **v == asked);
            return Ok(Some(reply(
                id,
                false,
                json!({"protocolVersion": version.unwrap_or(&HANDSHAKE[0]),
                    "capabilities": {"tools": {}}, "serverInfo": me(),
                    "instructions": INSTRUCTIONS}),
            )));
        }
        let meta = |k: &str| {
            let m = params.get("_meta")?;
            m.get(format!("io.modelcontextprotocol/{k}"))
        };
        let modern = match meta("protocolVersion") {
            None if self.shaken || method == "ping" => false,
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
            Ok(Some(reply(id, modern, result)))
        };
        match method {
            "ping" if !modern => Ok(Some(reply(id, false, json!({})))),
            "server/discover" if modern => lasting(json!({"supportedVersions": [VERSION],
                "capabilities": {"tools": {}}, "instructions": INSTRUCTIONS})),
            "tools/list" if params.get("cursor").is_some_and(|c| !c.is_null()) => Err((
                PARAMS,
                "there is no such cursor: the list is one page".into(),
            )),
            "tools/list" => lasting(json!({"tools": tools()})),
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
                let stop = self.running.add(id);
                let call = Call {
                    id: id.clone(),
                    modern,
                    tool,
                    args,
                    stop,
                };
                match self.calls.try_send(call) {
                    Ok(()) => Ok(None),
                    Err(TrySendError::Full(c) | TrySendError::Disconnected(c)) => {
                        self.running.remove(&c.stop);
                        let why = format!("{MOST_WAITING} calls wait already; call again later");
                        Ok(Some(reply(id, modern, refused(&Rejected::one("", why)))))
                    }
                }
            }
            _ => Err((METHOD, format!("Method not found: {method}"))),
        }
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

fn tools() -> Value {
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
        "description": "Name of the new file, such as acid-1.wav: letters, digits, `.`, `_` and `-`, no folder. A file that exists is never replaced.",
        "maxLength": MOST_NAME
    });
    render["rate"] = json!({"type": "integer", "minimum": 22050, "maximum": 192_000, "default": 48_000,
        "description": "Sample rate in Hz."});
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
    json!([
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
            "Renders a patch or a preset to a new 32-bit float WAV file in the server's output folder. Gives its path and the measurements: seconds, peak, loudness, crest, level by band, brightness, attacks, stereo, DC, level and brightness over time.",
            render,
            json!(["file"])
        ),
    ])
}

fn refused(r: &Rejected) -> Value {
    let mut v = told_as(json!({"issues": r.issues}));
    v["isError"] = json!(true);
    v
}

fn told_as(v: Value) -> Value {
    json!({"content": [{"type": "text", "text": v.to_string()}], "structuredContent": v, "isError": false})
}

fn issue(path: &str, problem: impl Into<String>, allowed: impl Into<String>) -> Rejected {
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
struct Tools {
    registry: Registry,
    folder: Folder,
    /// The folder of the recordings.
    samples: Option<PathBuf>,
}

impl Tools {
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

struct Call {
    id: Value,
    modern: bool,
    tool: Tool,
    args: Value,
    stop: Arc<AtomicBool>,
}

impl Call {
    fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    /// The result of the tool; none when the client gave it up.
    fn run(&self, t: &mut Tools) -> Option<Value> {
        if self.stopped() {
            return None;
        }
        let done = match self.tool {
            Tool::List => self.list(t).map(Some),
            Tool::Describe => self.describe(&t.registry).map(Some),
            Tool::Check => self.check(t).map(Some),
            Tool::Audit => self.audit(t),
            Tool::Render => self.render(t),
        };
        match done {
            Ok(v) => v.map(told_as),
            Err(e) => Some(refused(&e)),
        }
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
        let checked = given.read().and_then(|p| {
            let plan = p.plan(t.registry(&p)?)?;
            let cost = plan.cost(&Options::default())?;
            Ok(json!({"ok": true, "issues": [], "notices": plan.notices(), "cost": cost}))
        });
        Ok(checked.unwrap_or_else(|e| json!({"ok": false, "issues": e.issues})))
    }

    fn audit(&self, t: &mut Tools) -> Result<Option<Value>, Rejected> {
        let given: Given = from_value("", &self.args)?;
        let p = given.read()?;
        let done = audit_until(&p, t.registry(&p)?, &|| self.stopped())?;
        Ok(done.map(|a| json!(a)))
    }

    fn render(&self, tools: &mut Tools) -> Result<Option<Value>, Rejected> {
        let a: Render = from_value("", &self.args)?;
        let file = tools.folder.file(&a.file)?;
        let given = Given {
            patch: a.patch,
            preset: a.preset,
            set: a.set,
        };
        let mut o = Options::default();
        o.rate = a.rate.unwrap_or(o.rate);
        o.window = a.part.map(|p| (p.from_beat, p.beats));
        let t = Instant::now();
        let p = given.read()?;
        let plan = p.plan(tools.registry(&p)?)?;
        let Some(x) = plan.render_until(&o, &|| self.stopped())? else {
            return Ok(None);
        };
        let took = t.elapsed().as_secs_f64();
        if self.stopped() {
            return Ok(None);
        }
        tools
            .folder
            .write(&file, &wav::to_bytes(x.rate, &x.left, &x.right))?;
        Ok(Some(told(&file.to_string_lossy(), took, &x)))
    }
}

const MOST_NAME: usize = 100;
/// Names of recordings that list_modules gives.
const MOST_LISTED: usize = 500;

/// The one place where files are made.
struct Folder {
    path: PathBuf,
}

impl Folder {
    /// Where a file of that name goes. Nothing is made yet.
    fn file(&self, name: &str) -> Result<PathBuf, Rejected> {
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
        let file = self.open()?.join(name);
        if file.symlink_metadata().is_ok() {
            return Err(taken(name));
        }
        Ok(file)
    }

    /// The folder itself, which may not exist yet.
    fn open(&self) -> Result<PathBuf, Rejected> {
        let path = std::path::absolute(&self.path).map_err(|e| self.fails(&e))?;
        // Without a slash at the end, which would follow the link.
        let folder: PathBuf = path.components().collect();
        // It may stand in a project that somebody else filled.
        if folder.is_symlink() {
            return Err(issue(
                "file",
                format!("{} is a link", folder.display()),
                "--out with the folder it leads to",
            ));
        }
        Ok(folder)
    }

    fn write(&self, file: &Path, bytes: &[u8]) -> Result<(), Rejected> {
        std::fs::create_dir_all(self.open()?).map_err(|e| self.fails(&e))?;
        // `create_new` follows no link, not even one that leads nowhere.
        let mut f = std::fs::File::create_new(file).map_err(|e| match e.kind() {
            std::io::ErrorKind::AlreadyExists => {
                taken(&file.file_name().unwrap_or_default().to_string_lossy())
            }
            _ => self.fails(&e),
        })?;
        f.write_all(bytes).map_err(|e| {
            let _ = std::fs::remove_file(file);
            self.fails(&e)
        })
    }

    fn fails(&self, e: &std::io::Error) -> Rejected {
        issue(
            "file",
            format!("{}: {e}", self.path.display()),
            "an output folder that can be written; the server takes one as --out",
        )
    }
}

fn taken(name: &str) -> Rejected {
    issue("file", format!("{name} exists"), "a name not used yet")
}
