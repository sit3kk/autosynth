//! The command line as a program: what it prints, and to whom.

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
    for (patch, out) in [("my.json", "mine.wav"), ("acid", "acid.wav")] {
        let o = run(&at, &["render", patch, out]);
        let said = String::from_utf8_lossy(&o.stderr).into_owned();
        assert!(o.status.success(), "{patch}: {said}");
    }
    let read = |f| std::fs::read(at.join(f)).unwrap();
    assert!(read("mine.wav") == read("acid.wav"));
}
