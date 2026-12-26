# autosynth in a browser

A static page: choose a preset, move its macros, shape it with tempo, pitch and four effects, edit the patch, play it, download the WAV, copy a link to it. It reads only its own files and sends nothing.

```bash
rustup target add wasm32-unknown-unknown
web/build.sh
python3 -m http.server -d web/dist
```

`web/dist` can be served from any static host. The workflow `pages` puts it on GitHub Pages; it is started by hand, after Settings > Pages > Source is set to GitHub Actions. Opened as a file it does not run: a browser loads modules and workers only over http.

## Synth

1. Choose a kind and a preset, start with **New synth**, or use **Open JSON** for a local file.
2. Press **Play** and turn on **Loop** to hear each change after it renders. **Previous** and **Next** load the whole preset.
3. Under **Change the sound**, try the instrument's main knobs (macros). One knob can change several settings. Moving it by hand takes over any automatic changes to that knob. If there are no macros, the page points to **Modules**. Open **Tempo, pitch and effects** for controls that work on any instrument.
4. Look at **Modules** to follow the sound. **Voice** runs for each note, then **Shared** works on the combined sound. The numbers follow the audio inputs, starting over for the shared part. Parallel sources share a number. Envelopes, LFOs and other sources outside the sound path appear separately. The first module on the path is selected when you load an instrument.
5. Use **Edit as JSON** for connections, notes, automation, modulation and lists such as partials. Press **Render** after a text edit.

Select a module to see its main choice (such as the waveform), settings written in the patch and those moved by a knob, modulation or automation. A setting mapped to a macro shows the knob and its range. A modulated setting names what moves it. **More settings** counts the remaining controls. Open it to edit them. A control stays in its group as you adjust it, even after a render.

**Save preset** stays beside the name as you scroll. Change the name and description under **Preset name and description**. **Edited** means the instrument differs from the one you opened, even after a download. **Start over** brings the original back.

**Save preset** downloads a file like those in `presets/`, with a description, the instrument and an example phrase. Knob positions become the instrument's defaults. **JSON** under the text editor gives a patch for the command line. Either download marks the current edits as saved. **Open JSON** reads either file locally and renders it before replacing the current instrument. A shared link carries the patch alone.

The page asks before replacing unsaved edits. Your browser may also warn you when you leave. If local storage is available, the page keeps a draft of the name, description and patch text, including unfinished JSON. When you first open **Synth**, choose **OK** to restore the draft or **Cancel** to discard it and follow the link. Saving or discarding edits clears the draft.

## How it works

`src/lib.rs` compiles the engine to WebAssembly with a few `extern "C"` functions that pass bytes: a patch in, JSON and a WAV file out. That needs no `wasm-bindgen`, so no tool beside cargo and no dependency the engine does not have. A Web Worker renders the whole sound, then Web Audio plays it; nothing is synthesized in real time. A new render ends the one before.

The samples can differ from a native build in the last bits, as `sin`, `exp` and the like come from another library.

The presets come in the order of `src/presets.rs` of the engine, by kind. The effects of `page/shape.js` are nodes named `page_...` behind the `out` of the patch.

## Examples

Play **Breathtaking space** or expand it to see its layers. Either action starts rendering. Choose a place on any waveform to move all the layers together. With the keyboard, focus a waveform and use the arrow keys, Home or End.

A filled dot and a bright waveform show which layers are in the mix. **Mute** turns a layer off. **Solo** plays just the layers you solo. Clear the last solo to bring back your mute choices.

Expand a layer by its name to see its modules in Synth order and its note count. **Open in Synth** opens the patch like a shared link. The page asks before replacing unsaved edits. **Back** returns to the same mix. Switching views stops playback.

Each entry in `tracks` in `page/app.js` gives a name, length and JSON file. The length lets the page list examples before it loads the files. In `page/track.json`, each layer has a name, level and patch. The patches have the same length and are listed in order of entry. Workers render the layers in parallel. Playback can start while later layers are still rendering. Web Audio mixes them through a compressor.

## Links

| After the address | Opens |
|---|---|
| No fragment or `#synth` | Synth, starting with Acid |
| `#preset=acid` | The preset in Synth |
| `#patch=...` | The patch in Synth, encoded as compact JSON, deflated (raw), in base64url |
| `#track` | Examples |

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
