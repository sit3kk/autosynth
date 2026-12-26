# autosynth in a browser

A static page: choose a preset, move its macros, shape it with tempo, pitch and four effects, edit the patch, play it, download the WAV, copy a link to it. It reads only its own files and sends nothing.

```bash
rustup target add wasm32-unknown-unknown
web/build.sh
python3 -m http.server -d web/dist
```

`web/dist` can be served from any static host. The workflow `pages` puts it on GitHub Pages; it is started by hand, after Settings > Pages > Source is set to GitHub Actions. Opened as a file it does not run: a browser loads modules and workers only over http.

## How it works

`src/lib.rs` compiles the engine to WebAssembly with a few `extern "C"` functions that pass bytes: a patch in, JSON and a WAV file out. That needs no `wasm-bindgen`, so no tool beside cargo and no dependency the engine does not have. A Web Worker renders the whole sound, then Web Audio plays it; nothing is synthesized in real time. A new render ends the one before.

The samples can differ from a native build in the last bits, as `sin`, `exp` and the like come from another library.

The presets come in the order of `src/presets.rs` of the engine, by kind. The effects of `page/shape.js` are nodes named `page_...` behind the `out` of the patch.

## The track

`page/track.json` holds the layers of the track at the foot of the page: a name, a level and a patch each, all of one length and in the order in which they come in. Up to four workers render them, once the section is seen. It can play as soon as the layers of the next 10 s are there; the others join in when they are rendered. Web Audio plays them together through a compressor.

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
| Text of a patch in a link | 256 KiB, nested 16 deep | |
| Time of a render | 60 s | |

The work is estimated in seconds of the machine the costs were measured on; a browser takes longer.

## Test

```bash
cargo test --manifest-path web/Cargo.toml
```
