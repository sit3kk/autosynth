# Agent guide

Offline modular synthesizer, one Rust crate with a library and a command line. Read [CONTRIBUTING.md](CONTRIBUTING.md) first.

## Layout

| Path | What |
|---|---|
| `src/registry.rs` | Module definitions: parameters, ports, checks, cost |
| `src/modules/` | The modules, listed in `mod.rs` |
| `src/patch.rs`, `src/compile.rs` | Patch data, and the checks that turn it into a plan |
| `src/schedule.rs`, `src/render.rs` | Notes to voices, voices to samples |
| `src/variant.rs`, `src/measure.rs` | Variants of a patch, measures of a sound |
| `src/bin/autosynth.rs` | Command line |
| `presets/` | Instruments, JSON only |

## Where to look

- Pitch, aliasing, clicks, DC: `tests/dsp.rs`
- Voices, glide, envelopes: `tests/voices.rs`
- Error messages and limits: `tests/refusals.rs`
- Presets, repeatability, variants, measures: `tests/patches.rs`
- Defects found by measuring, one test each: `tests/regressions.rs`
- A module added from outside the crate: `tests/custom_module.rs`

## Commands

```bash
git config core.hooksPath .githooks       # once per clone
cargo test --release --test dsp           # one file
cargo test --release                      # everything, about a minute
cargo run --release -- render acid out.wav
```

## Rules

- One branch and one pull request per change. Never push to `main` and never merge.
- Keep the change to what was asked. No new dependency without asking.
- Write down only numbers you measured, with the command that gives them. You cannot hear the result, so do not say that it sounds better.
- Do not weaken or skip a test to make it pass.
- Commits and pull requests carry no agent names, co-author lines or session links.

## When you change

| Change | Also |
|---|---|
| A module | A test in `tests/dsp.rs`, the table in `README.md` for a new one |
| A patch field | `docs/format.md`, a case in `tests/refusals.rs` |
| A preset | The list in `src/presets.rs` for a new one |
| A known issue | Remove it from `docs/roadmap.md` |
| Anything a user notices | One line in `CHANGELOG.md` |

Fix this file in the same pull request that makes it stale.
