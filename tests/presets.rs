//! The folders of the presets, the list in `src/presets.rs` and the index.
use autosynth::presets::{get, of_kind, KINDS, PRESETS};
use std::fmt::Write;
use std::path::{Path, PathBuf};

fn folder() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("presets")
}

/// What `presets/README.md` has to say.
fn index() -> String {
    let mut text = String::from(
        "# Presets

Find a preset here, then read only its file, or print its patch with `autosynth presets ID`. \
`autosynth presets KIND` lists one kind. A file holds `about`, the `instrument`, and an `example` phrase to try it on.

This index is written by `cargo test --test presets -- --ignored`; do not edit it.
",
    );
    for kind in KINDS {
        let title = kind[..1].to_uppercase() + &kind[1..];
        write!(
            text,
            "\n## {title}\n\n| Preset | About | Macros |\n|---|---|---|\n"
        )
        .unwrap();
        for p in of_kind(kind) {
            let line = p.line();
            let macros: Vec<&str> = line["macros"]
                .as_array()
                .unwrap()
                .iter()
                .map(|m| m.as_str().unwrap())
                .collect();
            let about = line["about"].as_str().unwrap().replace('|', "\\|");
            let (id, macros) = (p.id, macros.join(", "));
            writeln!(text, "| [{id}]({kind}/{id}.json) | {about} | {macros} |").unwrap();
        }
    }
    text
}

#[test]
fn every_file_is_in_the_list_with_its_folder() {
    let mut files = Vec::new();
    let mut folders = vec![folder()];
    while let Some(d) = folders.pop() {
        for e in std::fs::read_dir(d).unwrap() {
            let path = e.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else if path != folder().join("README.md") {
                files.push(path);
            }
        }
    }
    let mut listed: Vec<PathBuf> = PRESETS
        .iter()
        .map(|p| folder().join(p.kind).join(format!("{}.json", p.id)))
        .collect();
    files.sort();
    listed.sort();
    assert_eq!(files, listed);
}

#[test]
fn an_id_is_there_once() {
    for p in PRESETS {
        assert_eq!(get(p.id).unwrap().kind, p.kind, "{}", p.id);
        assert_eq!(PRESETS.iter().filter(|q| q.id == p.id).count(), 1);
    }
}

#[test]
fn the_index_is_up_to_date() {
    let there = std::fs::read_to_string(folder().join("README.md")).unwrap_or_default();
    assert!(
        there == index(),
        "presets/README.md is out of date; write it with `cargo test --test presets -- --ignored`"
    );
}

#[test]
#[ignore = "writes presets/README.md"]
fn write_the_index() {
    std::fs::write(folder().join("README.md"), index()).unwrap();
}
