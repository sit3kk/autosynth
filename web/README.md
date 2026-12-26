# autosynth in a browser

A static page: choose a preset, move its macros, shape it with tempo, pitch and four effects, edit the patch, play it, download the WAV, copy a link to it. It reads only its own files and sends nothing.

```bash
rustup target add wasm32-unknown-unknown
web/build.sh
python3 -m http.server -d web/dist
```

`web/dist` can be served from any static host. The workflow `pages` puts it on GitHub Pages; it is started by hand, after Settings > Pages > Source is set to GitHub Actions. Opened as a file it does not run: a browser loads modules and workers only over http.

## Synth

Choose a kind and a preset, or start with **New synth**. The builder opens on the first voice module. **Previous** and **Next** also load the whole preset. Play the phrase on loop to hear each change after it renders.

Pick a voice or shared module to change its settings. A setting mapped to a macro shows the knob and its range. A knob can move several settings at once. Moving it by hand takes over any automation of the knob. A modulated setting names what moves it. Use **Edit as JSON** for the wiring, notes, automation, modulation and lists such as partials. Press **Render** after a text edit.

**Edited** beside the name means the instrument differs from the one you opened, even after a download. **Start over** brings the original back.

**Save preset** downloads a file like those in `presets/`, with a description, the instrument and an example phrase. Knob positions become the instrument's defaults. **JSON** under the text editor gives a patch for the command line. Either download marks the current edits as saved. **Open JSON** reads either file locally and renders it before replacing the current instrument. A shared link carries the patch alone.

The page asks before replacing unsaved edits. Your browser may also warn you when you leave. If local storage is available, the page keeps a draft of the name, description and patch text, including unfinished JSON. When you first open **Synth**, choose **OK** to restore the draft or **Cancel** to discard it and follow the link. Saving or discarding edits clears the draft.

## How it works

`src/lib.rs` compiles the engine to WebAssembly with a few `extern "C"` functions that pass bytes: a patch in, JSON and a WAV file out. That needs no `wasm-bindgen`, so no tool beside cargo and no dependency the engine does not have. A Web Worker renders the whole sound, then Web Audio plays it; nothing is synthesized in real time. A new render ends the one before.

The samples can differ from a native build in the last bits, as `sin`, `exp` and the like come from another library.

The presets come in the order of `src/presets.rs` of the engine, by kind. The effects of `page/shape.js` are nodes named `page_...` behind the `out` of the patch.

## Example

Choose **Example** in the header to play the agent's track and read **How it went**. Switching views, including with Back and Forward, stops playback and keeps your instrument and any unfinished edits.

`page/track.json` holds the layers of the track, each with a name, a level and a patch, all of one length and in the order in which they come in. Up to four workers render them once the player is visible. It can play as soon as the layers of the next 10 s are there. The others join in when they are rendered. Web Audio plays them together through a compressor.

## Links

| After the address | Opens |
|---|---|
| No fragment or `#synth` | Synth, starting with Acid |
| `#preset=acid` | The preset in Synth |
| `#patch=...` | The patch in Synth, encoded as compact JSON, deflated (raw), in base64url |
| `#track` | Example |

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
cargo test --locked --manifest-path web/Cargo.toml
web/build.sh
node --test web/tests/*.mjs
```
