<a href="https://sit3kk.github.io/autosynth/"><img src="https://raw.githubusercontent.com/sit3kk/autosynth/main/docs/img/banner.jpg" alt="autosynth" width="100%"></a>

# autosynth

[![CI](https://github.com/sit3kk/autosynth/actions/workflows/ci.yml/badge.svg)](https://github.com/sit3kk/autosynth/actions/workflows/ci.yml)

Modular synthesizer for AI agents and programs: JSON patches in, WAV files out. It names the field that is wrong, and measures the sound.

**[▶ Play it in your browser](https://sit3kk.github.io/autosynth/)**: 115 presets to hear and shape, and a track that an AI agent wrote.

```text
$ autosynth check patch.json
instrument.voice_nodes[0].params.wave: "sawtooth" is not an option (allowed: sine, triangle, saw, pulse)
$ autosynth render dub_stab stab.wav --set macro.Brightness=0.9
```

<img src="https://raw.githubusercontent.com/sit3kk/autosynth/main/docs/img/how-it-works.svg" alt="A JSON patch with modules and notes feeds the voices, the voices feed the effects, and a WAV file with measurements comes out. You or an AI agent change the patch and render again." width="100%">

Early development: the API, the patch format and the sound can still change.

Made by [autodeck.studio](https://autodeck.studio), where your AI assistant mixes your own tracks.

## Modules

| | |
|---|---|
| Sources | `osc` `wavetable` `additive` `noise` `grains` `sampler` `pluck` `resonator` |
| Filters | `filter` `ladder` `svf` `sallen_key` `comb` `formant` `eq` `body` |
| Colour | `drive` `ring` |
| Modulation | `adsr` `lfo` `points` |
| Dynamics | `compressor` `multiband` `limiter` `duck` |
| Space | `chorus` `phaser` `delay` `reverb` `room` |
| Level | `amp` `width` `to_mono` |

115 [presets](https://github.com/sit3kk/autosynth/tree/main/presets), sorted by kind, with macros show how they fit together.

## Install

The command line, from [PyPI](https://pypi.org/project/autosynth-audio/) with [uv](https://docs.astral.sh/uv/) (`pipx` and `pip` work as well):

```bash
uv tool install autosynth-audio
```

Or from [crates.io](https://crates.io/crates/autosynth-audio):

```bash
cargo install autosynth-audio
```

The [releases](https://github.com/sit3kk/autosynth/releases) have ready programs for Linux, macOS and Windows.

The library, in a Rust project; its name in code is `autosynth`:

```bash
cargo add autosynth-audio serde_json
```

## Use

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

```bash
autosynth presets bass
autosynth modules ladder
autosynth presets acid > patch.json
autosynth check patch.json
autosynth audit patch.json
autosynth render patch.json out.wav
autosynth variants dub_stab out --vary "macro.*" --lock notes
```

A patch with a `sampler` takes `--samples DIR`, the folder of its WAV files.

`check` reports each error with the path of the wrong field, and a notice for a setting that is not heard because something else in the patch replaces it or an input is missing. `audit` plays the patch in short probes, lists what is likely wrong with the sound and exits with 2 on a fault ([how](https://github.com/sit3kk/autosynth/blob/main/docs/audit.md)). The same patch gives the same samples on the same build and machine.

## Live input (prototype)

The Rust library can play a patch from note and macro events into stereo buffers.
[Try a preset or your own JSON file](docs/live.md).
[Build the VST3 and CLAP instrument](plugin/README.md) to play the factory presets in a DAW.

## In a browser

[sit3kk.github.io/autosynth](https://sit3kk.github.io/autosynth/) renders the presets and your own patches in the browser and sends nothing. A link can hold a patch. Its source is in [`web/`](https://github.com/sit3kk/autosynth/tree/main/web).

## Get a sound from an AI chat

In **Synth**, choose **Prompt template** and say what it should sound like. You can also pick a role, start from the sound you have open, or give a tempo and key. Press **Copy prompt** and send it to any AI chat. The prompt includes the preset and the instructions the agent needs. The page sends nothing.

Copy the whole reply and press **Paste reply**, or **Paste** above the JSON of the sound. The browser checks it, then opens and plays it; **Undo** brings back the sound you had. If the reply has several sounds, choose **Listen** to hear one without replacing yours, **Open** to edit it, or **Copy the error for the agent** to ask for a correction.

An agent with the [MCP tools](#use-with-an-mcp-client) can check a patch and measure the sound itself.

## Use with an MCP client

`autosynth mcp` is a [Model Context Protocol](https://modelcontextprotocol.io) server on stdin and stdout. With uv nothing has to be installed first; add it to the client's configuration, with a folder of yours:

```json
{"mcpServers": {"autosynth": {"command": "uvx", "args": ["autosynth-audio", "mcp", "--out", "/home/me/sounds"]}}}
```

If it is installed, `"command": "autosynth"` does as well, without `"autosynth-audio"` in `args`. The name in the MCP registry:

`mcp-name: io.github.sit3kk/autosynth`

| Tool | |
|---|---|
| `list_modules` | Modules and presets, a line each; the presets of one kind with `kind` |
| `describe` | One module, one preset, or the patch format |
| `check_patch` | Issues with their paths, or notices and the cost |
| `audit_patch` | What is likely wrong with the sound, and what to change |
| `render_patch` | A new WAV file and its measurements |

It writes only into the folder of `--out`, `autosynth-out` in the working directory without it, and never replaces a file. Patches come in the call or as the name of a preset. It reads no files, except for the WAV files of `--samples DIR`, when that is given: a patch names them, `list_modules` lists them.

For Claude Code, a plugin adds the server and a [skill](https://github.com/sit3kk/autosynth/blob/main/plugins/autosynth/skills/write-patch/SKILL.md) on writing patches. It needs `autosynth` installed and writes to `autosynth-out` in the project.

```bash
claude plugin marketplace add sit3kk/autosynth
claude plugin install autosynth@autosynth
```

## Documentation

| | |
|---|---|
| [Patch format](https://github.com/sit3kk/autosynth/blob/main/docs/format.md) | Instrument, performance, modulation, automation |
| [Audit](https://github.com/sit3kk/autosynth/blob/main/docs/audit.md) | What `audit` plays, its limits and why they are there |
| [Architecture](https://github.com/sit3kk/autosynth/blob/main/docs/architecture.md) | From a patch to a sound, and which file does what |
| [Custom module](https://github.com/sit3kk/autosynth/blob/main/tests/custom_module.rs) | Add a module from outside the crate |
| [Known issues](https://github.com/sit3kk/autosynth/blob/main/docs/known-issues.md) | What to expect and how to work around it |

## Contributing

[CONTRIBUTING.md](https://github.com/sit3kk/autosynth/blob/main/CONTRIBUTING.md)

## Licence

[MIT](https://github.com/sit3kk/autosynth/blob/main/LICENSE-MIT) or [Apache-2.0](https://github.com/sit3kk/autosynth/blob/main/LICENSE-APACHE), at your option.
