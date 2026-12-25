# Agent guide

Offline modular synthesizer, one Rust crate with a library and a command line. Read [CONTRIBUTING.md](CONTRIBUTING.md) first.

## Layout

| Path | What |
|---|---|
| `src/registry.rs` | Module definitions: parameters, ports, checks, cost |
| `src/modules/` | The modules, listed in `mod.rs` |
| `src/patch.rs`, `src/compile.rs` | Patch data, and the checks that turn it into a plan |
| `src/overridden.rs` | Notices for settings that something else replaces or that lack their input |
| `src/convolve.rs` | Convolution with a long response, without delay |
| `src/sample.rs` | Recordings: names, limits, the WAV reader |
| `src/schedule.rs`, `src/render.rs` | Notes to voices, voices to samples |
| `src/variant.rs`, `src/measure.rs` | Variants of a patch, measures of a sound |
| `src/audit.rs` | What is likely wrong with a sound; limits in `docs/audit.md` |
| `src/bin/autosynth/` | Command line, and the MCP server over the same calls |
| `plugins/`, `.claude-plugin/` | Plugin: the server, and a skill on writing patches |
| `presets/` | Instruments, JSON only |
| `web/` | A page that renders in the browser, and a blind test; a crate of its own, with its limits in `web/src/lib.rs` |

## Where to look

- Pitch, aliasing, clicks, DC: `tests/dsp.rs`
- Decay, level, density, balance and motion of the reverb: `tests/reverb.rs`
- The room against its geometry, and the convolution: `tests/room.rs`
- The delay with two times: `tests/delay.rs`
- Voices, glide, envelopes: `tests/voices.rs`
- Bends, strings, ties and mutes of `pluck`: `tests/strings.rs`
- The limiter, and shared nodes that come out late: `tests/limiter.rs`
- Formants, and the level of the vowels: `tests/formant.rs`
- Partials of `additive`: place, level, decay, clicks: `tests/additive.rs`
- Warps of `wavetable`: shape, aliasing, clicks, the same at each pitch and rate, their cost; the level of its `morph`: `tests/wavetable.rs`
- The sampler: pitch, aliasing, loops, zones, clicks, the files it reads and refuses: `tests/sampler.rs`
- The three-band compressor: `tests/multiband.rs`
- Modes, level and open strings of `body`: `tests/body.rs`
- The ensemble of `chorus`: `tests/ensemble.rs`
- The phaser, against the analogue chain: `tests/phaser.rs`
- `sallen_key`, against the analogue circuit: `tests/circuits.rs`
- Outputs of a voice beside `voice_out`: `tests/buses.rs`
- Error messages and limits: `tests/refusals.rs`
- Presets, repeatability, variants, measures: `tests/patches.rs`
- What the audit finds: `tests/audit.rs`
- Defects found by measuring, one test each: `tests/regressions.rs`
- A module added from outside the crate: `tests/custom_module.rs`
- Limits of the page, and its presets under them: `web/tests/limits.rs`, run with `--manifest-path web/Cargo.toml`
- MCP server, and the patches of the skill: `tests/mcp.rs`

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
| A patch field | `docs/format.md`, a case in `tests/refusals.rs`, `plugins/autosynth/skills/write-patch/SKILL.md` if it speaks of it |
| A preset | The list in `src/presets.rs` for a new one; `autosynth audit` on it, without a fault |
| A known issue | Remove it from `docs/roadmap.md` |
| Anything a user notices | One line in `CHANGELOG.md` |

Fix this file in the same pull request that makes it stale.
