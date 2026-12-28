//! The command line as a program: what it prints, and to whom.

use serde_json::Value;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const BIN: &str = env!("CARGO_BIN_EXE_autosynth");

/// An empty folder of this test's own.
fn folder(name: &str) -> PathBuf {
    let d = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("cli-{name}"));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn run(at: &Path, args: &[&str]) -> Output {
    Command::new(BIN)
        .args(args)
        .current_dir(at)
        .output()
        .unwrap()
}

#[test]
fn it_tells_its_version() {
    let at = folder("version");
    for flag in ["--version", "-V"] {
        let o = run(&at, &[flag]);
        assert!(o.status.success());
        let expected = format!("autosynth {}\n", env!("CARGO_PKG_VERSION"));
        assert_eq!(String::from_utf8(o.stdout).unwrap(), expected);
    }
}

#[test]
fn a_reader_that_stops_early_is_no_error() {
    // The long list is more than a pipe holds, so it always meets the closed end.
    let all: Vec<&str> = std::iter::once("modules").chain(["osc"; 40]).collect();
    for args in [&all[..], &["modules"], &["format"], &["presets"], &["help"]] {
        let mut child = Command::new(BIN)
            .args(args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        drop(child.stdout.take());
        let mut said = String::new();
        let mut err = child.stderr.take().unwrap();
        err.read_to_string(&mut said).unwrap();
        assert!(child.wait().unwrap().success(), "{args:?}: {said}");
        assert_eq!(said, "", "{args:?}");
    }
}

#[test]
fn a_printed_preset_is_a_patch_that_renders_the_same() {
    let at = folder("preset");
    let o = run(&at, &["presets", "acid"]);
    assert!(o.status.success());
    std::fs::write(at.join("my.json"), o.stdout).unwrap();
    let o = run(&at, &["check", "my.json"]);
    assert!(o.status.success());
    std::fs::write(at.join("checked.json"), o.stdout).unwrap();
    for (patch, out) in [
        ("my.json", "mine.wav"),
        ("checked.json", "checked.wav"),
        ("acid", "acid.wav"),
    ] {
        let o = run(&at, &["render", patch, out]);
        let said = String::from_utf8_lossy(&o.stderr).into_owned();
        assert!(o.status.success(), "{patch}: {said}");
    }
    let read = |f| std::fs::read(at.join(f)).unwrap();
    assert!(read("mine.wav") == read("acid.wav"));
    assert!(read("checked.wav") == read("acid.wav"));
}

#[test]
fn the_presets_of_a_kind_are_listed() {
    let at = folder("kinds");
    let read = |args: &[&str]| -> Value {
        let o = run(&at, args);
        assert!(o.status.success(), "{args:?}");
        serde_json::from_slice(&o.stdout).unwrap()
    };
    let all = read(&["presets"]);
    for word in ["bass", "bass/", "lead/"] {
        let kind = word.trim_end_matches('/');
        let mut of = all.as_array().unwrap().clone();
        of.retain(|p| p["kind"] == kind);
        assert!(!of.is_empty());
        assert_eq!(read(&["presets", word]), Value::from(of));
    }
    // A preset has the name of its kind here, and comes first.
    let o = run(&at, &["presets", "lead"]);
    let patch: Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(patch["instrument"]["name"], "Lead");
    assert!(String::from_utf8(o.stderr).unwrap().contains("lead/"));

    let o = run(&at, &["presets", "brass"]);
    assert_eq!(o.status.code(), Some(1));
    let said = String::from_utf8(o.stderr).unwrap();
    assert!(said.contains("bass, lead, keys"), "{said}");
}

#[test]
fn a_patch_file_may_be_what_powershell_writes() {
    let at = folder("powershell");
    let plain = run(&at, &["presets", "acid"]).stdout;
    let text = String::from_utf8(plain.clone()).unwrap();
    let utf16: Vec<u8> = "\u{feff}"
        .encode_utf16()
        .chain(text.encode_utf16())
        .flat_map(u16::to_le_bytes)
        .collect();
    let check = |bytes: &[u8]| {
        std::fs::write(at.join("p.json"), bytes).unwrap();
        run(&at, &["check", "p.json"])
    };
    let expected = check(&plain);
    assert!(expected.status.success());
    for bytes in [&utf16, &["\u{feff}".as_bytes(), &plain].concat()] {
        assert_eq!(check(bytes).stdout, expected.stdout);
    }
    for bytes in [&utf16[..utf16.len() - 1], b"\xff{}"] {
        assert_eq!(check(bytes).status.code(), Some(1));
    }
}

#[test]
fn variants_replace_no_file() {
    let at = folder("variants");
    let args = [
        "variants", "acid", "out", "--vary", "macro.*", "--count", "1",
    ];
    assert!(run(&at, &args).status.success());
    let wav = std::fs::read(at.join("out/1.wav")).unwrap();
    let o = run(&at, &[&args[..], &["--seed", "1"]].concat());
    assert_eq!(o.status.code(), Some(1));
    assert_eq!(std::fs::read(at.join("out/1.wav")).unwrap(), wav);

    // One name that is taken stops it before the first file.
    std::fs::rename(at.join("out/1.json"), at.join("out/2.json")).unwrap();
    std::fs::remove_file(at.join("out/1.wav")).unwrap();
    let o = run(&at, &["variants", "acid", "out", "--vary", "macro.*"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(!at.join("out/1.wav").exists());

    #[cfg(unix)]
    for name in ["1.wav", "1.json"] {
        let d = at.join(name);
        std::fs::create_dir(&d).unwrap();
        std::fs::write(at.join("other"), "kept").unwrap();
        std::os::unix::fs::symlink("../other", d.join(name)).unwrap();
        let o = run(&at, &["variants", "acid", name, "--vary", "macro.*"]);
        assert_eq!(o.status.code(), Some(1), "{name}");
        assert_eq!(std::fs::read(at.join("other")).unwrap(), b"kept", "{name}");
    }
}
