# AutoSynth

An offline modular synthesiser driven by data. An instrument is a JSON graph of
modules; a performance is its notes, tempo and movement. The library checks a
patch, says what is wrong and where, renders it to samples, varies it and
measures what came out. The same patch, build and settings give the same samples.

It knows nothing of any application: no storage, no network, no user interface,
no server, no opinion about music. It opens no file and runs no code that a patch
names. It has no real-time guarantee: it renders ahead of time.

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

## What is where

| Module | What |
| --- | --- |
| [`registry`] | the module types: one definition gives description, checks, defaults, cost and code |
| [`patch`] | the data of an instrument and a performance, and the limits |
| [`Plan`] | a checked patch in a fixed order; `normalized`, `cost`, `render`, also of a part |
| [`variant`] | changes by path, locks, and a seeded search for sounds that differ |
| [`measure`] | loudness (BS.1770), bands, brightness, stereo, and a sound against another |
| [`presets`] | the instruments that come with it, each a JSON file of `presets/` |

The form of a patch is in [FORMAT.md](FORMAT.md), which is also [`FORMAT`] and `autosynth format`.

## On the command line

```text
cargo run --release -- modules
cargo run --release -- render acid acid.wav --set macro.Brightness=0.8
cargo run --release -- variants pulse_bass out --vary 'macro.*' --lock notes
cargo run --release -- bench
cargo test
```

## A new module

Write a [`registry::Module`] and a [`registry::ModuleDef`], and `register` it. The
catalog, the checks, automation, modulation, variants and the cost estimate follow
from the definition; `tests/custom_module.rs` does it from outside the crate. A new
instrument needs no code at all.

## What to rely on

- **Time.** A loop is exactly its length in frames, rounded once; notes and
  automation are placed from the start, so nothing drifts. Tails ring over the seam.
- **A part is the whole.** `Options::window` renders beats of the full schedule, with
  the state that led there, not a shortened piece.
- **Limits.** Nodes, voices, notes, points, length, memory and work are bounded, and a
  patch over them is refused before anything big is allocated. The time is an estimate.
- **Randomness** is by seed and node id, not by order or thread.
- **Same samples** are promised for the same build on the same machine. Sines and
  powers come from the platform, so another platform can differ in the last bits.

## Dependencies and licences

| Crate | Licence | For |
| --- | --- | --- |
| `serde`, `serde_derive` | MIT OR Apache-2.0 | patches as data |
| `serde_json` | MIT OR Apache-2.0 | their JSON |
| `serde_path_to_error` | MIT OR Apache-2.0 | the path of a wrong field |

They bring `itoa`, `zmij`, `proc-macro2`, `quote`, `syn` (MIT OR Apache-2.0 or MIT),
`memchr` (Unlicense OR MIT) and `unicode-ident` (MIT OR Apache-2.0, AND Unicode-3.0
for its tables, which is a build-time crate). None is copyleft.

The signal code was written for this crate from published methods; no third-party
code, wavetable, sample, impulse response or preset is in it. Waves are computed.
AutoSynth is MIT OR Apache-2.0, at your choice.
