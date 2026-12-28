//! The Model Context Protocol over stdin and stdout, one JSON-RPC message a
//! line. The messages and the tools are in the library, `src/mcp.rs`.
//!
//! Tool calls run one at a time on a thread of their own, so that a ping or a
//! cancellation is read while a render goes on.

use autosynth::mcp::{
    ask, error, issue, plain, Asked, Call, Host, Limits, Output, Tools, INTERNAL, MOST_BYTES,
    REQUEST,
};
use autosynth::sample::names_in;
use autosynth::{wav, Registry, Rejected, Rendered};
use serde_json::{json, Value};
use std::io::{BufRead, Read, Write};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{sync_channel, TrySendError};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

const MOST_WAITING: usize = 16;
const FOLDER: &str = "autosynth-out";

const HOST: Host = Host {
    file: "Name of the new file, such as acid-1.wav: letters, digits, `.`, `_` and `-`, no folder. A file that exists is never replaced.",
    render: "Renders a patch or a preset to a new 32-bit float WAV file in the server's output folder. Gives its path and the measurements: seconds, peak, loudness, crest, level by band, brightness, attacks, stereo, DC, level and brightness over time.",
    rates: &[],
    limits: Limits::ENGINE,
    view: None,
};

/// Answers until the input ends and the calls that came in are done.
pub fn serve(out: Option<&str>, samples: Option<&str>) -> Result<(), String> {
    let mut folder = Folder {
        path: PathBuf::from(out.unwrap_or(FOLDER)),
        next: None,
    };
    let samples = samples.map(PathBuf::from);
    if let Some(dir) = &samples {
        names_in(dir)?;
    }
    let running = Running::default();
    std::thread::scope(|s| {
        let (calls, waiting) = sync_channel::<(Call, Arc<AtomicBool>)>(MOST_WAITING);
        let running = &running;
        s.spawn(move || {
            let mut tools = Tools {
                registry: Registry::standard(),
                host: &HOST,
                output: &mut folder,
                samples,
            };
            for (call, stop) in waiting {
                let stopped = || stop.load(Ordering::Relaxed);
                let done = catch_unwind(AssertUnwindSafe(|| call.run(&mut tools, &stopped)));
                running.remove(&stop);
                match done {
                    Ok(Some(answer)) => send(&answer),
                    Ok(None) => {}
                    Err(_) => send(&error(Some(&call.id), INTERNAL, "the tool failed")),
                }
            }
        });
        let mut shaken = false;
        let mut input = std::io::stdin().lock();
        while let Some(line) = read(&mut input).map_err(|e| format!("stdin: {e}"))? {
            let asked = match line {
                Some(line) if line.trim_ascii().is_empty() => Asked::Nothing,
                Some(line) => ask(&line, &mut shaken, &HOST),
                None => Asked::Answer(error(
                    None,
                    REQUEST,
                    &format!("a message is over {MOST_BYTES} bytes"),
                )),
            };
            match asked {
                Asked::Answer(a) => send(&a),
                Asked::Cancel(id) => running.stop(&id),
                Asked::Nothing => {}
                Asked::Call(call) => {
                    let stop = running.add(&call.id);
                    if let Err(
                        TrySendError::Full((c, stop)) | TrySendError::Disconnected((c, stop)),
                    ) = calls.try_send((call, stop))
                    {
                        running.remove(&stop);
                        let why = format!("{MOST_WAITING} calls wait already; call again later");
                        send(&c.refuse(&Rejected::one("", why)));
                    }
                }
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

/// The one place where files are made.
struct Folder {
    path: PathBuf,
    /// The file of the render that goes on, and when it began.
    next: Option<(PathBuf, Instant)>,
}

impl Output for Folder {
    fn begin(&mut self, name: &str) -> Result<(), Rejected> {
        self.next = Some((self.file(name)?, Instant::now()));
        Ok(())
    }

    fn end(&mut self, x: &Rendered) -> Result<Value, Rejected> {
        let (file, began) = self.next.take().expect("a render begins before it ends");
        let took = began.elapsed().as_secs_f64();
        self.write(&file, &wav::to_bytes(x.rate, &x.left, &x.right))?;
        Ok(json!({"file": file.to_string_lossy(), "seconds_to_render": took}))
    }
}

impl Folder {
    /// Where a file of that name goes. Nothing is made yet.
    fn file(&self, name: &str) -> Result<PathBuf, Rejected> {
        plain(name)?;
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
