# Agent guide

Modular synthesizer, one Rust crate with a library and a command line. Read [CONTRIBUTING.md](CONTRIBUTING.md) first.

## Layout

| Path | What |
|---|---|
| `src/registry.rs` | Module definitions: parameters, ports, checks, cost |
| `src/modules/` | The modules, listed in `mod.rs` |
| `src/patch.rs`, `src/compile.rs` | Patch data, and the checks that turn it into a plan |
| `src/overridden.rs` | Notices for settings that something else replaces or that lack their input |
| `src/bank.rs` | The waves of `wavetable` and `grains` that a patch lists |
| `src/convolve.rs` | Convolution with a long response, without delay |
| `src/sample.rs` | Recordings: names, limits, the WAV reader |
| `src/schedule.rs`, `src/render.rs` | Notes to voices, voices to samples |
| `src/render/live.rs` | Live input, voice reuse and host buffers (prototype) |
| `src/variant.rs`, `src/measure.rs` | Variants of a patch, measures of a sound |
| `src/audit.rs` | What is likely wrong with a sound; limits in `docs/audit.md` |
| `src/mcp.rs` | The MCP tools and messages, whatever carries them |
| `src/bin/autosynth/` | Command line, and the MCP server on stdin and stdout |
| `plugins/`, `.claude-plugin/` | Plugin: the server, and a skill on writing patches |
| `presets/` | Instruments, JSON only, a folder for each kind; `presets/README.md` is the index: read it first, then one file |
| `pyproject.toml` | The command as a Python wheel; releasing is in `docs/releasing.md` |
| `.github/workflows/` | CI; a new job goes into the `needs` of `test` |
| `deny.toml` | Licences allowed for dependencies |
| `plugin/` | VST3 and CLAP instrument, a separate crate over `Live` (prototype) |
| `web/` | A page that renders in the browser; a crate of its own, with its limits in `web/src/lib.rs` |
| `remote/` | The MCP server over HTTP for a Cloudflare Worker; a crate of its own, with its limits in `remote/src/lib.rs`, `remote/worker/budget.js`, `remote/worker/access.js` and `remote/wrangler.toml`. The two-account setup uses `remote/proxy.toml` and `remote/worker/origin.js` |

## Tests

Named after what they cover: a file for each module or part in `tests/`. Those with less obvious names:

- Pitch, aliasing, clicks, DC of any module: `tests/dsp.rs`
- Bends, strings, ties and mutes of `pluck`: `tests/strings.rs`
- `sallen_key`, against the analogue circuit: `tests/circuits.rs`
- Outputs of a voice beside `voice_out`: `tests/buses.rs`
- Error messages and limits: `tests/refusals.rs`
- The MCP server on stdio: `tests/mcp.rs`; what another server can set: `tests/hosts.rs`
- The list and the index of the presets: `tests/presets.rs`
- What the presets do, repeatability, variants, measures: `tests/patches.rs`
- Defects found by measuring, one test each: `tests/regressions.rs`
- The instrument in a test host and the factory bank: `cargo test --release --locked --manifest-path plugin/Cargo.toml`
- The page and its limits: `web/tests/`, run with `--manifest-path web/Cargo.toml`
- The server over HTTP: `remote/tests/`, run with `--manifest-path remote/Cargo.toml`, and after `npm ci --prefix remote --ignore-scripts` and `remote/build.sh` with `node --test remote/tests/*.test.mjs`. The OAuth smoke test is in `remote/README.md`

## Commands

```bash
git config core.hooksPath .githooks       # once per clone
cargo test --release --test dsp           # one file
cargo test --release                      # everything, 5 to 6 minutes on the CI machine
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
| A patch field | `docs/format.md`, a case in `tests/refusals.rs`, `plugins/autosynth/skills/write-patch/SKILL.md` if it mentions it |
| A preset | Its kind and id in the list of `src/presets.rs` for a new one; the index, written by `cargo test --test presets -- --ignored`; `autosynth audit` on it, without a fault |
| A known issue | Remove it from `docs/known-issues.md` |
| Anything a user notices | One line in `CHANGELOG.md` |

Fix this file in the same pull request that makes it stale.
