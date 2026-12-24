<img src="docs/img/banner.png" alt="autosynth" width="100%">

# autosynth

[![CI](https://github.com/sit3kk/autosynth/actions/workflows/ci.yml/badge.svg)](https://github.com/sit3kk/autosynth/actions/workflows/ci.yml)

Modular synthesizer for programs and AI agents. An instrument is a JSON graph of modules, rendered offline to audio.

```text
$ autosynth render acid acid.wav --set macro.Brightness=0.8
```

Early development: the API, the patch format and the sound can still change.

## Modules

| | |
|---|---|
| Sources | `osc` `wavetable` `noise` `grains` `pluck` `resonator` |
| Filters | `filter` `ladder` `svf` `comb` `eq` |
| Colour | `drive` `ring` |
| Modulation | `adsr` `lfo` `points` |
| Dynamics | `compressor` `duck` |
| Space | `chorus` `delay` `reverb` |
| Level | `amp` `width` `to_mono` |

17 [presets](presets) with macros show how they fit together.

## Install

```toml
[dependencies]
autosynth = { git = "https://github.com/sit3kk/autosynth" }
```

For the command line:

```bash
cargo install --git https://github.com/sit3kk/autosynth
```

## Use

```rust
use autosynth::{variant::Patch, wav, Options, Registry};
use serde_json::json;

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
let file: Vec<u8> = wav::to_bytes(sound.rate, &sound.left, &sound.right);
assert_eq!(sound.left.len(), 96_000);
# Ok::<(), autosynth::Rejected>(())
```

```bash
autosynth presets
autosynth modules ladder
autosynth check patch.json
autosynth render patch.json out.wav
autosynth variants pulse_bass out --vary 'macro.*' --lock notes
```

`check` reports each error with the path of the wrong field. The same patch gives the same samples on the same build and machine.

## Documentation

| | |
|---|---|
| [Patch format](docs/format.md) | Instrument, performance, modulation, automation |
| [Custom module](tests/custom_module.rs) | Add a module from outside the crate |
| [Roadmap](docs/roadmap.md) | Known issues and what is next |

## Contributing

[CONTRIBUTING.md](CONTRIBUTING.md)

## Licence

[MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option.
