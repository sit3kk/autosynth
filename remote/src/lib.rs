//! The MCP server of autosynth for a Worker. JavaScript writes a request to
//! where [`input`] says and calls [`look`], then [`run`] when there is a tool
//! to run. A request is a line with a [`Context`] and the body as it came.

pub mod room;

use autosynth::mcp::{
    ask, error, plain, Asked, Call, Host, Limits, Output, Tools, View, HANDSHAKE, REQUEST,
    UNSUPPORTED, VERSION,
};
use autosynth::{wav, Registry, Rejected, Rendered};
use rusty_mp3::{Mp3Encoder, Mp3EncoderConfig};
use serde::Deserialize;
use serde_json::{json, Value};
use std::cell::RefCell;

/// The longest message. The time to read a patch grows with the square of its
/// nodes.
pub const MOST_BYTES: usize = 64 << 10;
/// The most objects and lists in it. Each takes some 600 bytes once it is read,
/// however short it was; a patch of the longest message has half as many notes.
const MOST_PARTS: usize = 3000;
/// Working buffers must fit in the large allocation area. The remaining
/// linear memory is for the stack, permanent tables and small allocations.
pub const LIMITS: Limits = Limits {
    work: 8.0,
    memory_bytes: 60_000_000,
    // Many reverb lines are too small to go into the 60 MiB room. Leave
    // half of the remaining 16 MiB for non-effect allocations.
    effect_bytes: 8 << 20,
    seconds: 30.0,
};
// Keep the large allocation area inside the linker ceiling, with space
// for the stack, small allocations and permanent tables.
const _: () = assert!(LIMITS.memory_bytes <= room::ROOM as u64);
const _: () = assert!(room::ROOM as u64 + LIMITS.effect_bytes + (8 << 20) <= 76 << 20);

/// The sample rates MP3 has, from the lowest of the engine.
const RATES: [u32; 5] = [22_050, 24_000, 32_000, 44_100, 48_000];
const KBPS: u32 = 192;

const MISMATCH: i64 = -32020;
const NO_REQUEST: [i64; 4] = [-32700, REQUEST, UNSUPPORTED, MISMATCH];
const NO_METHOD: i64 = -32601;

/// What the Worker knows of a request beside its body.
#[derive(Default, Deserialize)]
#[serde(default)]
pub struct Context {
    /// The headers of revision 2026-07-28.
    pub version: Option<String>,
    /// `Mcp-Method`.
    pub method: Option<String>,
    /// `Mcp-Name`.
    pub name: Option<String>,
    /// Of this server, such as `https://example.com`.
    pub origin: String,
    /// The folder the files will be in, as a URL with a slash at the end.
    pub folder: String,
    /// When they go away.
    pub expires: String,
    /// Why the call is not to be run.
    pub refuse: Option<String>,
}

fn host(c: &Context) -> Host {
    Host {
        file: "Name of the sound, such as acid-1.wav: letters, digits, `.`, `_` and `-`, ending in .wav.",
        render: "Renders a patch or a preset, at most 30 s of sound. Gives links to an MP3 and to a 32-bit float WAV file, which stop working after a day, and the measurements: seconds, peak, loudness, crest, level by band, brightness, attacks, stereo, DC, level and brightness over time. Give the user both links. This server has no recordings for a `sampler`.",
        rates: &RATES,
        limits: LIMITS,
        view: Some(View {
            uri: "ui://autosynth/player.html",
            html: include_str!("../page/player.html"),
            origins: vec![c.origin.clone()],
        }),
    }
}

/// The files of a render.
#[derive(Default)]
pub struct Files {
    folder: String,
    expires: String,
    stem: String,
    /// The MP3; empty when nothing was rendered.
    pub mp3: Vec<u8>,
    /// The WAV file.
    pub wav: Vec<u8>,
}

impl Output for Files {
    fn begin(&mut self, name: &str) -> Result<(), Rejected> {
        plain(name)?;
        self.stem = name.strip_suffix(".wav").unwrap_or(name).into();
        Ok(())
    }

    fn end(&mut self, x: &Rendered) -> Result<Value, Rejected> {
        self.mp3 = mp3(x)?;
        self.wav = wav::to_bytes(x.rate, &x.left, &x.right);
        let link = |end| format!("{}{}.{end}", self.folder, self.stem);
        Ok(json!({"mp3": link("mp3"), "wav": link("wav"), "expires": self.expires}))
    }
}

fn mp3(x: &Rendered) -> Result<Vec<u8>, Rejected> {
    let failed = |e: rusty_mp3::Error| Rejected::one("MP3", e.to_string());
    let mut encoder = Mp3Encoder::new(Mp3EncoderConfig {
        bitrate_kbps: KBPS,
        vbr_quality: None,
    });
    let mut both = Vec::new();
    for (l, r) in x.left.chunks(4096).zip(x.right.chunks(4096)) {
        both.clear();
        both.extend(l.iter().zip(r).flat_map(|(l, r)| [*l, *r]));
        encoder.push_pcm_f32(&both, 2, x.rate).map_err(failed)?;
    }
    encoder.finish();
    let mut out = Vec::new();
    while let Ok(p) = encoder.next_packet() {
        out.extend_from_slice(&p);
    }
    Ok(out)
}

/// The context and the body of a request.
fn split(request: &[u8]) -> (Context, &[u8]) {
    let end = request.iter().position(|b| *b == b'\n');
    let (c, body) = request.split_at(end.unwrap_or(request.len()));
    let c = serde_json::from_slice(c).expect("the Worker writes the context");
    (c, body.get(1..).unwrap_or_default())
}

/// What is wrong with the headers. Before revision 2026-07-28 there was only
/// the version, and it could be left out.
fn mismatch(c: &Context, body: &[u8]) -> Option<Value> {
    let m: Value = serde_json::from_slice(body).ok()?;
    let p = &m["params"];
    let version = p["_meta"]["io.modelcontextprotocol/protocolVersion"].as_str();
    let method = m["method"].as_str()?;
    if version.is_none() {
        let given = c.version.as_deref()?;
        if HANDSHAKE.contains(&given) {
            return None;
        }
        if given != VERSION {
            let mut e = error(m.get("id"), UNSUPPORTED, "Unsupported protocol version");
            let all = [&[VERSION], &HANDSHAKE[..]].concat();
            e["error"]["data"] = json!({"supported": all, "requested": given});
            return Some(e);
        }
    }
    let name = match method {
        "tools/call" => p["name"].as_str(),
        "resources/read" => p["uri"].as_str(),
        _ => None,
    };
    let all = [
        ("MCP-Protocol-Version", &c.version, version.or(Some(""))),
        ("Mcp-Method", &c.method, Some(method)),
        ("Mcp-Name", &c.name, name),
    ];
    let (header, ..) = all.into_iter().find(|(_, given, body)| {
        body.is_some_and(|b| given.as_deref() != Some(b) && **given != Some(encoded(b)))
    })?;
    let why = format!("Header mismatch: {header} is missing or is not what the body says");
    Some(error(m.get("id"), MISMATCH, &why))
}

/// Base64, as a header has what is not plain ASCII.
fn encoded(text: &str) -> String {
    const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::from("=?base64?");
    for three in text.as_bytes().chunks(3) {
        let n = (0..3).fold(0, |n, k| {
            n << 8 | usize::from(three.get(k).copied().unwrap_or(0))
        });
        for k in 0..4 {
            let digit = DIGITS[n >> (18 - 6 * k) & 63];
            out.push(if k > three.len() { '=' } else { digit.into() });
        }
    }
    out + "?="
}

fn asked(c: &Context, body: &[u8]) -> Asked {
    if body.len() > MOST_BYTES {
        let why = format!("a message is over {MOST_BYTES} bytes");
        return Asked::Answer(error(None, REQUEST, &why));
    }
    if body.iter().filter(|b| b"{[".contains(b)).count() > MOST_PARTS {
        let why = format!("a message has over {MOST_PARTS} objects and lists");
        return Asked::Answer(error(None, REQUEST, &why));
    }
    match mismatch(c, body) {
        Some(e) => Asked::Answer(e),
        // There is no session, so none can miss its handshake.
        None => ask(body, &mut true, &host(c)),
    }
}

fn with<T>(c: &Context, f: impl FnOnce(&mut Tools) -> T) -> (T, Files) {
    let host = host(c);
    let mut files = Files {
        folder: c.folder.clone(),
        expires: c.expires.clone(),
        ..Files::default()
    };
    let done = f(&mut Tools {
        registry: Registry::standard(),
        host: &host,
        output: &mut files,
        samples: None,
    });
    (done, files)
}

fn status(answer: &Value) -> u16 {
    match answer["error"]["code"].as_i64() {
        Some(NO_METHOD) => 404,
        Some(c) if NO_REQUEST.contains(&c) => 400,
        _ => 200,
    }
}

/// `{"status", "answer"}`, `{"status": 202}` for a notification, or `{"id",
/// "tool", "counts", "work"}` for a call to run: whether it takes from the
/// budget. Only native diagnostics ask for a work estimate. Compiling a patch
/// to make one before admission would let refused requests run up CPU time.
pub fn looked(request: &[u8], estimate: bool) -> Value {
    let (c, body) = split(request);
    match asked(&c, body) {
        Asked::Answer(a) => json!({"status": status(&a), "answer": a}),
        Asked::Call(call) => {
            let tool = call.name();
            // The time to read a patch counts even when it is refused.
            let counts = !["list_modules", "describe"].contains(&tool);
            let work = estimate.then(|| with(&c, |t| call.work(t)).0);
            json!({"id": call.id, "tool": tool, "counts": counts, "work": work})
        }
        Asked::Cancel(_) | Asked::Nothing => json!({"status": 202}),
    }
}

/// The answer to a call, and its files.
pub fn ran(request: &[u8]) -> (Value, Files) {
    let (c, body) = split(request);
    let Asked::Call(call) = asked(&c, body) else {
        panic!("only a call is run");
    };
    let run = |call: &Call, t: &mut Tools| call.run(t, &|| false).expect("nothing stops it");
    match &c.refuse {
        Some(why) => (
            call.refuse(&Rejected::one("", why.as_str())),
            Files::default(),
        ),
        None => with(&c, |t| run(&call, t)),
    }
}

thread_local! {
    static INPUT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    static TEXT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    static FILES: RefCell<Files> = RefCell::new(Files::default());
}

/// Room for a request of `n` bytes.
#[no_mangle]
pub extern "C" fn input(n: usize) -> *mut u8 {
    #[cfg(target_arch = "wasm32")]
    room::open();
    INPUT.with_borrow_mut(|b| {
        *b = vec![0; n];
        b.as_mut_ptr()
    })
}

/// [`looked`] at the input, to [`text`].
#[no_mangle]
pub extern "C" fn look() {
    TEXT.set(looked(&INPUT.take(), false).to_string().into_bytes());
}

/// [`ran`] with the input, to [`text`], [`mp3_at`] and [`wav_at`].
#[no_mangle]
pub extern "C" fn run() {
    let (answer, files) = ran(&INPUT.take());
    TEXT.set(answer.to_string().into_bytes());
    FILES.set(files);
}

/// Lets go of what the last call left.
#[no_mangle]
pub extern "C" fn clear() {
    TEXT.take();
    FILES.take();
}

/// Where the JSON of the last call is.
#[no_mangle]
pub extern "C" fn text() -> *const u8 {
    TEXT.with_borrow(|b| b.as_ptr())
}

/// Its length in bytes.
#[no_mangle]
pub extern "C" fn text_len() -> usize {
    TEXT.with_borrow(Vec::len)
}

/// Where the MP3 is.
#[no_mangle]
pub extern "C" fn mp3_at() -> *const u8 {
    FILES.with_borrow(|f| f.mp3.as_ptr())
}

/// Its length in bytes; 0 when nothing was rendered.
#[no_mangle]
pub extern "C" fn mp3_len() -> usize {
    FILES.with_borrow(|f| f.mp3.len())
}

/// Where the WAV file is.
#[no_mangle]
pub extern "C" fn wav_at() -> *const u8 {
    FILES.with_borrow(|f| f.wav.as_ptr())
}

/// Its length in bytes.
#[no_mangle]
pub extern "C" fn wav_len() -> usize {
    FILES.with_borrow(|f| f.wav.len())
}
