# autosynth in a browser

A static page: choose a preset, move its macros, edit the patch, play it, download the WAV, copy a link to it. A second page, `blind.html`, is a blind test. Both read only their own files and send nothing.

```bash
rustup target add wasm32-unknown-unknown
web/build.sh
python3 -m http.server -d web/dist
```

`web/dist` can be served from any static host. The workflow `pages` puts it on GitHub Pages; it is started by hand, after Settings > Pages > Source is set to GitHub Actions. Opened as a file it does not run: a browser loads modules and workers only over http.

## How it works

`src/lib.rs` compiles the engine to WebAssembly with a few `extern "C"` functions that pass bytes: a patch in, JSON and a WAV file out. That needs no `wasm-bindgen`, so no tool beside cargo and no dependency the engine does not have. A Web Worker renders the whole sound, then Web Audio plays it; nothing is synthesized in real time. A new render ends the one before.

The samples can differ from a native build in the last bits, as `sin`, `exp` and the like come from another library.

## Links

| After the address | Opens |
|---|---|
| `#preset=acid` | A preset |
| `#patch=...` | The patch itself: compact JSON, deflated (raw), in base64url |

A browser does not send what follows the `#`, so the patch stays out of the server's logs.

## Limits

Beside the engine's own:

| | Page | Engine |
|---|---|---|
| Estimated work of a render | 10 s | 60 s |
| Working buffers, estimated | 384 MB | the modules, 512 MB |
| Text of a patch | 1 MiB | |
| Text of a patch in a link | 64 KiB, nested 16 deep | |
| Time of a render | 60 s | |

The work is estimated in seconds of the machine the costs were measured on; a browser takes longer.

## Blind test

Give two sets of audio files, paired in the order of their names, or a JSON file:

```json
{
  "question": "Which is brighter?",
  "pairs": [{"name": "bass", "one": "acid", "two": "pulse_bass"}]
}
```

`one` and `two` are each the name of a preset or a patch. The louder of a pair is turned down to the other (ITU-R BS.1770-4). The pairs come in random order, each with A and B at random. A third of them, rounded up, come twice, among the others and, with more than one pair, not twice in a row; the page does not say which. At most 16 pairs, 120 s a sound, 600 s together and 50 MB a file.

The answers stay over a reload of the tab, the sounds do not: a test that was cut off can be saved, not continued.

The saved file has the number of `comparisons` and lists for each answer the `pair`, which version was `a`, the `answer` (`A`, `B` or `none`) the version `chosen`, and whether it was a `repeat`.

## Test

```bash
cargo test --manifest-path web/Cargo.toml
```
