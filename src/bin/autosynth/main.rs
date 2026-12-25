//! The command line of the library: lists modules and presets; checks, audits,
//! renders and varies patches. Reads patches, writes WAV files, prints JSON.

mod mcp;

use autosynth::audit::{audit, Audit};
use autosynth::measure::{measure, Sound};
use autosynth::variant::{Explore, Patch};
use autosynth::{presets, wav, Options, Registry, Rejected, Rendered};
use serde_json::{json, Value};
use std::io::{ErrorKind, Write};
use std::process::ExitCode;
use std::time::Instant;

const HELP: &str = "autosynth: an offline modular synthesizer controlled by JSON patches

autosynth format               how a patch is written
autosynth modules [ID...]      the module types; with ids, their ports and parameters
autosynth presets [KIND | ID]  the instruments that come with it, all or of a kind such as bass; with an id, its patch
autosynth check PATCH          checks a patch and prints it with the defaults that are heard filled in
autosynth audit PATCH          plays short probes and lists what is likely wrong with the sound; exits with 2 on a fault, 3 when too heavy to play them all
autosynth render PATCH OUT.wav [--rate HZ] [--part FROM_BEAT,BEATS] [--set PATH=VALUE]...
autosynth variants PATCH DIR --vary PATH[,PATH...] [--count N] [--amount 0..1] [--seed N] [--lock WHAT[,WHAT...]]
                               writes 1.wav, 1.json and so on into DIR, and never over a file that is there
autosynth mcp [--out DIR] [--samples DIR]
                               an MCP server on stdin and stdout; writes only into the DIR of --out (autosynth-out)
autosynth --version            the version of this program

PATCH is a JSON file {\"instrument\": ..., \"performance\": ...}, or the name of
a preset, which plays its example. What `check` prints is a patch too.
VALUE is JSON, or else text.
check, audit, render and variants take --samples DIR, the folder of the WAV
files that a `sampler` names; without it a patch that names one is refused.";

/// What `audit` ends with when it finds one.
const FAULTS: &str = "there are faults";

/// And when it finds none but did not play every probe.
const UNKNOWN: &str = "no fault in what was played";

/// What stderr says beside the result of an audit.
fn left_out(a: &Audit) -> Option<String> {
    let n = a.skipped.len();
    (n > 0).then(|| format!("{n} probes were left out, as the patch is too heavy: see `skipped`"))
}

fn verdict(a: &Audit) -> Result<(), &'static str> {
    match a.pass {
        Some(true) => Ok(()),
        Some(false) => Err(FAULTS),
        None => Err(UNKNOWN),
    }
}

/// The exit code of a failure.
fn code(e: &str) -> u8 {
    match e {
        FAULTS => 2,
        UNKNOWN => 3,
        _ => 1,
    }
}

pub fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::from(code(&e))
        }
    }
}

fn run(args: &[String]) -> Result<(), String> {
    let mut r = Registry::standard();
    let Some((command, rest)) = args.split_first() else {
        return print(HELP);
    };
    match command.as_str() {
        "format" => print(autosynth::FORMAT),
        "modules" if rest.is_empty() => show(&r.catalog()),
        "modules" => {
            for id in rest {
                let d = r.get(id).ok_or(format!("there is no module {id}"))?;
                show(&d.describe())?;
            }
            Ok(())
        }
        "presets" => match rest.first() {
            None => list(presets::PRESETS.iter()),
            Some(word) => {
                // `lead` is a preset and a kind: the preset, and `lead/` the kind.
                if let Some(p) = presets::get(word) {
                    if presets::KINDS.contains(&p.id) {
                        eprintln!("{word} is a kind too: `autosynth presets {word}/` lists it");
                    }
                    let v = p.value();
                    return show(
                        &json!({"instrument": v["instrument"], "performance": v["example"]}),
                    );
                }
                let kind = word.strip_suffix('/').unwrap_or(word);
                if !presets::KINDS.contains(&kind) {
                    let kinds = presets::KINDS.join(", ");
                    return Err(format!(
                        "there is no preset and no kind {word}; the kinds are {kinds}"
                    ));
                }
                list(presets::of_kind(kind))
            }
        },
        "check" => {
            let (free, flags) = split(rest, &[SAMPLES])?;
            let p = patch(one(&free, 0, "PATCH")?)?;
            samples(&mut r, &flags, &p)?;
            let plan = p.plan(&r).map_err(said)?;
            let cost = plan.cost(&Options::default()).map_err(said)?;
            let (instrument, performance) = plan.normalized();
            show(
                &json!({"instrument": instrument, "performance": performance,
                "cost": cost, "notices": plan.notices()}),
            )
        }
        "audit" => {
            let (free, flags) = split(rest, &[SAMPLES])?;
            let p = patch(one(&free, 0, "PATCH")?)?;
            samples(&mut r, &flags, &p)?;
            let a = audit(&p, &r).map_err(said)?;
            show(&json!(a))?;
            if let Some(l) = left_out(&a) {
                eprintln!("{l}");
            }
            verdict(&a).map_err(Into::into)
        }
        "render" => {
            let (free, flags) = split(rest, &["--rate", "--part", "--set", SAMPLES])?;
            let mut p = patch(one(&free, 0, "PATCH")?)?;
            let out = one(&free, 1, "OUT.wav")?;
            let mut o = Options::default();
            let mut set = serde_json::Map::new();
            for &(flag, v) in &flags {
                match flag {
                    SAMPLES => {}
                    "--rate" => o.rate = number(v)?,
                    "--part" => {
                        let (a, b) = v.split_once(',').ok_or("--part takes FROM_BEAT,BEATS")?;
                        o.window = Some((number(a)?, number(b)?));
                    }
                    _ => {
                        let (path, v) = v.split_once('=').ok_or("--set takes PATH=VALUE")?;
                        let v = serde_json::from_str(v).unwrap_or_else(|_| json!(v));
                        set.insert(path.to_string(), v);
                    }
                }
            }
            if !set.is_empty() {
                p = p.with(&set, &[]).map_err(said)?.0;
            }
            samples(&mut r, &flags, &p)?;
            let t = Instant::now();
            let x = p.plan(&r).and_then(|p| p.render(&o)).map_err(said)?;
            let took = t.elapsed().as_secs_f64();
            std::fs::write(out, bytes(&x)).map_err(|e| format!("{out}: {e}"))?;
            show(&told(out, took, &x))
        }
        "variants" => {
            let (free, flags) = split(
                rest,
                &["--vary", "--count", "--amount", "--seed", "--lock", SAMPLES],
            )?;
            let base = patch(one(&free, 0, "PATCH")?)?;
            samples(&mut r, &flags, &base)?;
            let dir = one(&free, 1, "DIR")?;
            let mut e = Explore {
                count: 3,
                vary: Vec::new(),
                amount: 0.5,
                seed: 0,
            };
            let mut locks = Vec::new();
            let list = |v: &str| v.split(',').map(str::to_string).collect::<Vec<_>>();
            for (flag, v) in flags {
                match flag {
                    SAMPLES => {}
                    "--vary" => e.vary.extend(list(v)),
                    "--count" => e.count = number(v)?,
                    "--amount" => e.amount = number(v)?,
                    "--seed" => e.seed = number(v)?,
                    _ => locks.extend(list(v)),
                }
            }
            std::fs::create_dir_all(dir).map_err(|e| format!("{dir}: {e}"))?;
            let sets = base.explore(&r, &e, &locks).map_err(said)?;
            let name = |k: usize, kind| format!("{dir}/{}.{kind}", k + 1);
            for file in (0..sets.len()).flat_map(|k| [name(k, "wav"), name(k, "json")]) {
                if std::fs::symlink_metadata(&file).is_ok() {
                    return Err(format!("{file} is there already: give an empty folder"));
                }
            }
            let mut all = Vec::new();
            for (k, set) in sets.iter().enumerate() {
                let (p, changes) = base.with(set, &locks).map_err(said)?;
                let x = p
                    .plan(&r)
                    .and_then(|p| p.render(&Options::default()))
                    .map_err(said)?;
                let file = name(k, "wav");
                create(&file, &bytes(&x))?;
                let text = json!({"instrument": p.instrument, "performance": p.performance});
                create(&name(k, "json"), pretty(&text)?.as_bytes())?;
                all.push(
                    json!({"file": file, "changes": changes, "notices": x.report.notices,
                        "measures": measure(&sound(&x))}),
                );
            }
            show(&json!(all))
        }
        "mcp" => {
            let (free, flags) = split(rest, &["--out", SAMPLES])?;
            if let Some(x) = free.first() {
                return Err(format!("mcp takes no {x}"));
            }
            let of = |flag| flags.iter().rfind(|f| f.0 == flag).map(|f| f.1);
            mcp::serve(of("--out"), of(SAMPLES))
        }
        "help" | "--help" | "-h" => print(HELP),
        "--version" | "-V" => print(concat!("autosynth ", env!("CARGO_PKG_VERSION"))),
        other => Err(format!("there is no command {other}\n\n{HELP}")),
    }
}

/// The folder of the recordings.
const SAMPLES: &str = "--samples";

/// Reads the recordings a patch names, when there is a folder of them.
fn samples(r: &mut Registry, flags: &[(&str, &str)], p: &Patch) -> Result<(), String> {
    match flags.iter().rfind(|f| f.0 == SAMPLES) {
        Some((_, dir)) => r.read_samples(dir.as_ref(), &p.instrument),
        None => Ok(()),
    }
}

/// Words, and flags each with its value.
type Split<'a> = (Vec<&'a str>, Vec<(&'a str, &'a str)>);

fn split<'a>(args: &'a [String], known: &[&str]) -> Result<Split<'a>, String> {
    let (mut free, mut flags) = (Vec::new(), Vec::new());
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if a.starts_with("--") {
            if !known.contains(&a.as_str()) {
                return Err(format!("there is no option {a} here"));
            }
            let v = it.next().ok_or(format!("{a} needs a value"))?;
            flags.push((a.as_str(), v.as_str()));
        } else {
            free.push(a.as_str());
        }
    }
    Ok((free, flags))
}

fn one<'a>(free: &[&'a str], k: usize, what: &str) -> Result<&'a str, String> {
    free.get(k).copied().ok_or(format!("give {what}\n\n{HELP}"))
}

fn list(all: impl Iterator<Item = &'static presets::Preset>) -> Result<(), String> {
    show(&all.map(presets::Preset::line).collect())
}

fn number<T: std::str::FromStr>(s: &str) -> Result<T, String> {
    s.trim()
        .parse()
        .map_err(|_| format!("{s} is not a number that fits here"))
}

fn said(e: Rejected) -> String {
    e.to_string()
}

fn patch(name: &str) -> Result<Patch, String> {
    if let Some(p) = presets::get(name) {
        return p.patch().map_err(said);
    }
    let text = std::fs::read(name).map_err(|e| format!("{name}: {e}"))?;
    let text = decoded(&text).ok_or_else(|| format!("{name}: the text is not UTF-8"))?;
    let mut v: Value = serde_json::from_str(&text).map_err(|e| format!("{name}: {e}"))?;
    // What `check` prints is a patch with these two beside it.
    if let Some(v) = v.as_object_mut() {
        v.remove("cost");
        v.remove("notices");
    }
    Patch::from_json(&v).map_err(said)
}

/// UTF-8, or the UTF-16 that `>` writes in the PowerShell of Windows.
fn decoded(b: &[u8]) -> Option<String> {
    if let Some(b) = b.strip_prefix(&[0xff, 0xfe]) {
        let units = b
            .chunks(2)
            .map(|x| Some(u16::from_le_bytes(x.try_into().ok()?)));
        return String::from_utf16(&units.collect::<Option<Vec<_>>>()?).ok();
    }
    let b = b.strip_prefix("\u{feff}".as_bytes()).unwrap_or(b);
    String::from_utf8(b.to_vec()).ok()
}

fn pretty(v: &Value) -> Result<String, String> {
    serde_json::to_string_pretty(v).map_err(|e| e.to_string())
}

fn show(v: &Value) -> Result<(), String> {
    print(&pretty(v)?)
}

/// Writes a text and a line end. A reader that has seen enough, such as `head`,
/// is no error.
fn print(text: &str) -> Result<(), String> {
    let mut out = std::io::stdout().lock();
    match writeln!(out, "{text}").and_then(|()| out.flush()) {
        Err(e) if e.kind() != ErrorKind::BrokenPipe => Err(format!("stdout: {e}")),
        _ => Ok(()),
    }
}

fn sound(x: &Rendered) -> Sound<'_> {
    Sound {
        rate: x.rate,
        left: &x.left,
        right: &x.right,
    }
}

/// What a render says of itself.
fn told(file: &str, took: f64, x: &Rendered) -> Value {
    json!({"file": file, "seconds_to_render": took, "report": x.report,
        "measures": measure(&sound(x))})
}

fn bytes(x: &Rendered) -> Vec<u8> {
    wav::to_bytes(x.rate, &x.left, &x.right)
}

/// Writes a new file. The caller did not name it, so nothing is replaced and
/// no link is followed.
fn create(file: &str, bytes: &[u8]) -> Result<(), String> {
    let mut f = std::fs::File::create_new(file).map_err(|e| format!("{file}: {e}"))?;
    f.write_all(bytes).map_err(|e| {
        let _ = std::fs::remove_file(file);
        format!("{file}: {e}")
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use autosynth::audit::Tuning;

    #[test]
    fn an_audit_that_left_probes_out_does_not_pass() {
        let mut a = Audit {
            pass: None,
            tuning: Tuning::NotJudged,
            probes: 3,
            skipped: vec!["the tail".into(), "22.05 kHz".into()],
            findings: Vec::new(),
        };
        assert_eq!(code(verdict(&a).unwrap_err()), 3);
        assert!(left_out(&a).unwrap().starts_with("2 probes were left out"));
        a.pass = Some(false);
        assert_eq!(code(verdict(&a).unwrap_err()), 2);
        a.pass = Some(true);
        a.skipped.clear();
        assert_eq!((verdict(&a), left_out(&a)), (Ok(()), None));
    }
}
