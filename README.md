<a href="https://sit3kk.github.io/autosynth/"><img src="https://raw.githubusercontent.com/sit3kk/autosynth/main/docs/img/banner.jpg" alt="autosynth" width="100%"></a>

**autosynth** is a modular synthesizer built around JSON patches. Shape a sound in the browser, then render the same patch to WAV from the command line, a Rust app or an AI agent.

**[Open the synth](https://sit3kk.github.io/autosynth/)** · [Documentation](#documentation) · [Presets](https://github.com/sit3kk/autosynth/tree/main/presets) · [Install the CLI](#install) · [Rust library](#rust-library) · [MCP server](#use-with-an-mcp-client)

## Shape a bass line in the browser

[Open Acid](https://sit3kk.github.io/autosynth/#preset=acid) and press **Play**. Acid loops by default. Move **Decay** to change how quickly the filter closes after each note. Try **Grit** next. It drives the filter harder while turning down the amplifier.

Choose **Download WAV** to keep the audio or **Copy link** to share an editable patch. To [render your edits with the CLI](#render-a-patch), choose **Copy** in **Patch JSON** and save the text as `my-sound.json`.

[Browser guide](https://github.com/sit3kk/autosynth/tree/main/web) · [Hear a track layer by layer](https://sit3kk.github.io/autosynth/#track) · [Design a sound with an AI chat](#get-a-sound-from-an-ai-chat)

## Install

Install the `autosynth` command from [PyPI](https://pypi.org/project/autosynth-audio/) with [uv](https://docs.astral.sh/uv/), `pipx` or `pip`.

```bash
uv tool install autosynth-audio
```

You can also install it from [crates.io](https://crates.io/crates/autosynth-audio) with `cargo install autosynth-audio` or [download a binary](https://github.com/sit3kk/autosynth/releases) for Linux, macOS or Windows.

## Render a patch

### From the browser

In **Patch JSON**, choose **Copy** and save the text as `my-sound.json`. This patch pairs an `instrument` with a `performance`. **Download JSON** saves a preset with an `example` phrase for reopening in the editor.

```bash
autosynth check my-sound.json
autosynth render my-sound.json my-sound.wav
```

Patches with custom wave frames, including Aurora, require a newer CLI than `v0.2.0`. To use the same engine as a local editor build, run `cargo run --release -- render my-sound.json my-sound.wav` from the same checkout.

### From a built-in preset

Render the Acid preset, then compare it with a version that keeps the filter open longer. Both play the same notes.

```bash
autosynth render acid acid.wav
autosynth render acid long-decay.wav --set macro.Decay=0.8
```

To edit the instrument or the notes, export the original Acid patch to a new file.

```bash
autosynth presets acid > acid-original.json
autosynth check acid-original.json
autosynth audit acid-original.json
autosynth render acid-original.json out.wav
```

- `check` validates the patch and reports settings that have no effect. If a field is invalid, the error includes its path and the allowed values when available.
- [`audit`](https://github.com/sit3kk/autosynth/blob/main/docs/audit.md) renders short probes to detect problems such as clicks or clipping. It exits with code `2` on a fault.
- `render` writes a WAV file and reports measurements. The same patch produces the same samples on the same build and machine. For a `sampler` patch, pass `--samples DIR` to point to its WAV files.

Explore other bass presets, inspect the ladder filter or generate variations of a chord while keeping the notes fixed.

```bash
autosynth presets bass
autosynth modules ladder
autosynth variants dub_stab out --vary "macro.*" --lock notes
```

## Modules

A macro can change several module settings at once, as **Grit** does in Acid.

<img src="https://raw.githubusercontent.com/sit3kk/autosynth/main/docs/img/how-it-works.svg" alt="A JSON patch with modules and notes feeds the voices, the voices feed the effects, and a WAV file with measurements comes out. You or an AI agent change the patch and render again." width="100%">

Each note in the **patch** triggers a **voice**. Shared **effects** process the combined voices. The renderer writes a **WAV** and reports measurements.

| Role | Modules |
|---|---|
| Sources | `osc` `wavetable` `additive` `noise` `grains` `sampler` `pluck` `resonator` |
| Filters | `filter` `ladder` `svf` `sallen_key` `comb` `formant` `eq` `body` |
| Colour | `drive` `ring` |
| Modulation | `adsr` `lfo` `points` |
| Dynamics | `compressor` `multiband` `limiter` `duck` |
| Space | `chorus` `phaser` `delay` `reverb` `room` |
| Level | `amp` `width` `to_mono` |

[Patch format](https://github.com/sit3kk/autosynth/blob/main/docs/format.md) · [Engine architecture](https://github.com/sit3kk/autosynth/blob/main/docs/architecture.md) · [Add a custom module](https://github.com/sit3kk/autosynth/blob/main/tests/custom_module.rs)

## Rust library

Add the library and the JSON parser to your project. Import the library as `autosynth`.

```bash
cargo add autosynth-audio serde_json
```

This patch plays a triangle wave. An envelope controls the amplifier, which sends the result to `tone.wav`.

```rust,no_run
use autosynth::{variant::Patch, wav, Options, Registry};
use serde_json::json;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let registry = Registry::standard();
    let patch = Patch::from_json(&json!({
        "instrument": {
            "voice_nodes": [
                {"id": "osc", "type": "osc", "params": {"wave": "triangle"}},
                {"id": "env", "type": "adsr"},
                {"id": "vca", "type": "amp", "inputs": {"in": "osc", "gain": "env"}}
            ],
            "voice_out": "vca"
        },
        "performance": {"bars": 1, "bpm": 120, "notes": [{"bar": 0, "beat": 0, "length_beats": 2, "note": "A3"}]}
    }))?;
    let sound = patch.plan(&registry)?.render(&Options::default())?;
    std::fs::write("tone.wav", wav::to_bytes(sound.rate, &sound.left, &sound.right))?;
    Ok(())
}
```

## Live input (prototype)

The `Live` API in this checkout accepts note and macro events from a host and writes stereo buffers. To [try the live example](https://github.com/sit3kk/autosynth/blob/main/docs/live.md), build from source. The prototype is unavailable in `v0.2.0`.

To play the factory presets in a DAW, [install or build the VST3 or CLAP instrument](https://github.com/sit3kk/autosynth/blob/main/plugin/README.md). Use your host’s parameter controls to choose a preset and adjust its macros.

## Get a sound from an AI chat

In **Synth**, open **Prompt template** and describe the sound. For example, try “A soft bass that opens up on accented notes. Give me a knob for the filter decay.”

Choose **Copy prompt** and paste it into your chat. The prompt includes a preset and the instructions for editing it. You decide what to send.

Copy the full reply and choose **Paste reply** in the dialog or **Paste** in **Patch JSON**. If the reply contains several sounds, use **Listen** to preview one and **Open** to edit it. If a patch fails, **Copy the error for the agent** gives the chat the details it needs to try again.

## Use with an MCP client

`autosynth mcp` runs a [Model Context Protocol](https://modelcontextprotocol.io) server over standard input and output. With uv installed, add this entry to your client configuration and replace the output path with a directory of your own.

```json
{
  "mcpServers": {
    "autosynth": {
      "command": "uvx",
      "args": ["autosynth-audio", "mcp", "--out", "/home/me/sounds"]
    }
  }
}
```

If you installed the CLI, set `command` to `autosynth` and remove `"autosynth-audio"` from `args`.

| Tool | What the agent gets |
|---|---|
| `list_modules` | Available modules and presets, with an optional `kind` filter for presets |
| `describe` | Details of a module, a preset or the patch format |
| `check_patch` | Validation errors with field paths, notices and estimated cost |
| `audit_patch` | Likely audio problems and suggested changes |
| `render_patch` | A new WAV file and its measurements |

The server accepts patches directly or by preset name. It writes only to `--out`, which defaults to `autosynth-out` in the working directory. It never overwrites a file. To let a patch use local recordings, supply `--samples DIR`. The server can then list and read WAV files in that directory.

MCP registry identifier · `mcp-name: io.github.sit3kk/autosynth`

### Claude Code

The plugin adds the server and a [guide to writing patches](https://github.com/sit3kk/autosynth/blob/main/plugins/autosynth/skills/write-patch/SKILL.md). It requires the installed `autosynth` command and writes to `autosynth-out` in your project.

```bash
claude plugin marketplace add sit3kk/autosynth
claude plugin install autosynth@autosynth
```

## Documentation

| Guide | What it covers |
|---|---|
| [Browser editor](https://github.com/sit3kk/autosynth/tree/main/web) | Play, edit, save and share a sound |
| [Patch format](https://github.com/sit3kk/autosynth/blob/main/docs/format.md) | Instruments, notes, modulation and automation |
| [Audit](https://github.com/sit3kk/autosynth/blob/main/docs/audit.md) | Audio probes, thresholds and limitations |
| [Architecture](https://github.com/sit3kk/autosynth/blob/main/docs/architecture.md) | Signal flow and a map of the source code |
| [VST3 and CLAP](https://github.com/sit3kk/autosynth/blob/main/plugin/README.md) | Install the instrument and play factory presets in a DAW |
| [Live input](https://github.com/sit3kk/autosynth/blob/main/docs/live.md) | Prepare a patch and send events from a host |
| [Known issues](https://github.com/sit3kk/autosynth/blob/main/docs/known-issues.md) | Current limitations and workarounds |

## Contributing

The API, patch format and sound can still change. See the [changelog](https://github.com/sit3kk/autosynth/blob/main/CHANGELOG.md) and [contribution guide](https://github.com/sit3kk/autosynth/blob/main/CONTRIBUTING.md).

[![CI](https://github.com/sit3kk/autosynth/actions/workflows/ci.yml/badge.svg)](https://github.com/sit3kk/autosynth/actions/workflows/ci.yml)

## Licence

[MIT](https://github.com/sit3kk/autosynth/blob/main/LICENSE-MIT) or [Apache-2.0](https://github.com/sit3kk/autosynth/blob/main/LICENSE-APACHE), at your option. Presets hold no recordings; [CREDITS.md](https://github.com/sit3kk/autosynth/blob/main/CREDITS.md) names those that some were fitted to.

Built by [autodeck.studio](https://autodeck.studio).
