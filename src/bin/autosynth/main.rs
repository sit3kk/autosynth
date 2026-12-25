//! The command line of the library: lists modules and presets; checks, audits,
//! renders, varies and times patches. Reads patches, writes WAV files, prints
//! JSON.

mod mcp;

use autosynth::audit::{audit, Audit};
use autosynth::measure::{measure, Sound};
use autosynth::variant::{Explore, Patch};
use autosynth::{presets, wav, Options, Registry, Rejected, Rendered};
use serde_json::{json, Value};
use std::process::ExitCode;
use std::time::Instant;

const HELP: &str = "autosynth: an offline modular synthesizer controlled by JSON patches

autosynth format               how a patch is written
autosynth modules [ID...]      the module types; with ids, their ports and parameters
autosynth presets [ID]         the instruments that come with it; with an id, its JSON
autosynth check PATCH          checks a patch and prints it with the defaults that are heard filled in
autosynth audit PATCH          plays short probes and lists what is likely wrong with the sound; exits with 2 on a fault, 3 when too heavy to play them all
autosynth render PATCH OUT.wav [--rate HZ] [--part FROM_BEAT,BEATS] [--set PATH=VALUE]...
autosynth variants PATCH DIR --vary PATH[,PATH...] [--count N] [--amount 0..1] [--seed N] [--lock WHAT[,WHAT...]]
autosynth bench [--runs N]     times a short part, 16 bars, a heavy patch and a series of variants
autosynth mcp [--out DIR] [--samples DIR]
                               an MCP server on stdin and stdout; writes only into the DIR of --out (autosynth-out)

PATCH is a JSON file {\"instrument\": ..., \"performance\": ...}, or the name of
a preset, which plays its example. VALUE is JSON, or else text.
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

fn main() -> ExitCode {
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
        println!("{HELP}");
        return Ok(());
    };
    match command.as_str() {
        "format" => {
            println!("{}", autosynth::FORMAT);
            Ok(())
        }
        "modules" if rest.is_empty() => show(&r.catalog()),
        "modules" => {
            for id in rest {
                let d = r.get(id).ok_or(format!("there is no module {id}"))?;
                show(&d.describe())?;
            }
            Ok(())
        }
        "presets" => match rest.first() {
            None => show(&json!(presets::PRESETS
                .iter()
                .map(presets::Preset::line)
                .collect::<Vec<_>>())),
            Some(id) => show(
                &presets::get(id)
                    .ok_or(format!("there is no preset {id}"))?
                    .value(),
            ),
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
            write(out, &x)?;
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
            let mut all = Vec::new();
            for (k, set) in base
                .explore(&r, &e, &locks)
                .map_err(said)?
                .iter()
                .enumerate()
            {
                let (p, changes) = base.with(set, &locks).map_err(said)?;
                let x = p
                    .plan(&r)
                    .and_then(|p| p.render(&Options::default()))
                    .map_err(said)?;
                let file = format!("{dir}/{}.wav", k + 1);
                write(&file, &x)?;
                let text = json!({"instrument": p.instrument, "performance": p.performance});
                std::fs::write(format!("{dir}/{}.json", k + 1), pretty(&text)?)
                    .map_err(|e| format!("{dir}: {e}"))?;
                all.push(
                    json!({"file": file, "changes": changes, "notices": x.report.notices,
                        "measures": measure(&sound(&x))}),
                );
            }
            show(&json!(all))
        }
        "bench" => {
            let (_, flags) = split(rest, &["--runs"])?;
            let runs = flags.first().map_or(Ok(5), |f| number(f.1))?;
            bench(&r, runs)
        }
        "mcp" => {
            let (free, flags) = split(rest, &["--out", SAMPLES])?;
            if let Some(x) = free.first() {
                return Err(format!("mcp takes no {x}"));
            }
            let of = |flag| flags.iter().rfind(|f| f.0 == flag).map(|f| f.1);
            mcp::serve(of("--out"), of(SAMPLES))
        }
        "help" | "--help" | "-h" => {
            println!("{HELP}");
            Ok(())
        }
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
    let text = std::fs::read_to_string(name).map_err(|e| format!("{name}: {e}"))?;
    let v: Value = serde_json::from_str(&text).map_err(|e| format!("{name}: {e}"))?;
    Patch::from_json(&v).map_err(said)
}

fn pretty(v: &Value) -> Result<String, String> {
    serde_json::to_string_pretty(v).map_err(|e| e.to_string())
}

fn show(v: &Value) -> Result<(), String> {
    println!("{}", pretty(v)?);
    Ok(())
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

fn write(file: &str, x: &Rendered) -> Result<(), String> {
    std::fs::write(file, wav::to_bytes(x.rate, &x.left, &x.right))
        .map_err(|e| format!("{file}: {e}"))
}

/// The most this process has held, where the system says so.
fn held_mb() -> Option<f64> {
    let s = std::fs::read_to_string("/proc/self/status").ok()?;
    let line = s.lines().find(|l| l.starts_with("VmHWM"))?;
    let kb: f64 = line.split_whitespace().nth(1)?.parse().ok()?;
    Some(kb / 1024.0)
}

/// A preset over 16 bars: its phrase again and again.
fn sixteen(id: &str) -> Result<Patch, String> {
    let mut p = presets::get(id).ok_or("no preset")?.patch().map_err(said)?;
    let long = p.performance.total_beats();
    let notes = p.performance.notes.clone();
    p.performance.beats = None;
    p.performance.bars = Some(16);
    p.performance.automation.clear();
    p.performance.notes.clear();
    for k in 0..64 / long {
        for n in &notes {
            let mut n = n.clone();
            n.bar += k * long / 4;
            p.performance.notes.push(n);
        }
    }
    Ok(p)
}

/// Close to the most that is let through: 8 voices of four oscillators with
/// five copies each at 4x, through two ladders, a chorus and a room.
fn heavy() -> Result<Patch, String> {
    let mut nodes: Vec<Value> = (0..4)
        .map(|k| {
            json!({"id": format!("o{k}"), "type": "osc",
            "params": {"wave": "saw", "unison": 5, "detune_cents": 6 * k + 5}})
        })
        .collect();
    nodes.extend([
        json!({"id": "f", "type": "ladder", "inputs": {"in": ["o0", "o1", "o2", "o3"]},
            "params": {"cutoff_hz": 2000, "resonance": 0.5}}),
        json!({"id": "g", "type": "ladder", "inputs": {"in": "f"}, "params": {"cutoff_hz": 6000}}),
        json!({"id": "e", "type": "adsr", "params": {"release_ms": 800}}),
        json!({"id": "v", "type": "amp", "inputs": {"in": "g", "gain": "e"}, "params": {"level_db": -30}}),
    ]);
    let notes: Vec<Value> = (0..16)
        .flat_map(|bar| {
            [1, 3, 5, 7, 8, 10]
                .map(|d| json!({"bar": bar, "beat": 0, "length_beats": 3.5, "degree": d}))
        })
        .collect();
    Patch::from_json(&json!({
        "instrument": {"voice": {"polyphony": 8}, "voice_nodes": nodes, "voice_out": "v",
            "shared_nodes": [
                {"id": "c", "type": "chorus", "inputs": {"in": "voices"}},
                {"id": "r", "type": "reverb", "inputs": {"in": "c"}}],
            "out": "r", "oversample": 4},
        "performance": {"bars": 16, "bpm": 132, "key": {"root": "A", "mode": "minor"}, "notes": notes}
    }))
    .map_err(said)
}

fn bench(r: &Registry, runs: usize) -> Result<(), String> {
    let part = Options {
        window: Some((8.0, 8.0)),
        ..Options::default()
    };
    let whole = Options::default();
    let mut series = Vec::new();
    let bass = sixteen("pulse_bass")?;
    let e = Explore {
        count: 8,
        vary: vec!["macro.*".into()],
        amount: 0.6,
        seed: 1,
    };
    for s in bass.explore(r, &e, &[]).map_err(said)? {
        series.push(bass.with(&s, &[]).map_err(said)?.0);
    }
    let cases: Vec<(&str, Vec<Patch>, &Options)> = vec![
        ("2 bars of a mono bass", vec![bass.clone()], &part),
        ("2 bars of a pad", vec![sixteen("evolving_pad")?], &part),
        ("16 bars of a mono bass", vec![bass], &whole),
        ("16 bars of a sequence", vec![sixteen("sequence")?], &whole),
        ("16 bars of a pad", vec![sixteen("evolving_pad")?], &whole),
        ("16 bars of a heavy patch", vec![heavy()?], &whole),
        ("8 variants, 2 bars each", series, &part),
    ];
    println!(
        "{} runs each, one thread, 48 kHz; the median and the slowest",
        runs.max(1)
    );
    println!("| Case | Audio s | Render s | Slowest s | Render / audio | Estimate s | Memory MB |");
    println!("| --- | ---: | ---: | ---: | ---: | ---: | ---: |");
    for (name, patches, o) in cases {
        let mut times = Vec::new();
        let (mut audio, mut guess, mut memory) = (0.0, 0.0, 0u64);
        for run in 0..runs.max(1) {
            let t = Instant::now();
            for p in &patches {
                let x = p.plan(r).and_then(|p| p.render(o)).map_err(said)?;
                if run == 0 {
                    audio += x.left.len() as f64 / f64::from(x.rate);
                    guess += x.report.cost.estimated_seconds;
                    memory = memory.max(x.report.cost.memory_bytes);
                }
            }
            times.push(t.elapsed().as_secs_f64());
        }
        times.sort_by(f64::total_cmp);
        let mid = times[times.len() / 2];
        println!(
            "| {name} | {audio:.1} | {mid:.3} | {:.3} | {:.3} | {guess:.2} | {:.0} |",
            times[times.len() - 1],
            mid / audio,
            memory as f64 / 1e6
        );
    }
    if let Some(mb) = held_mb() {
        println!("\nThe most the process held: {mb:.0} MB");
    }
    Ok(())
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
