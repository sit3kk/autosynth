# autosynth in a browser

A static page: choose a preset, move its macros, change the tempo, transpose notes and add effects, edit the patch, play it, download the WAV, copy a link to it. It reads only its own files and sends nothing.

```bash
rustup target add wasm32-unknown-unknown
web/build.sh
python3 -m http.server -d web/dist
```

`web/dist` can be served from any static host. The workflow `pages` puts it on GitHub Pages; it is started by hand, after Settings > Pages > Source is set to GitHub Actions. Opened as a file it does not run: a browser loads modules and workers only over http.

## Synth

1. Choose a kind and a preset, start with **New synth**, or use **Open file** for a local file.
2. Press **Play** and check **Loop playback** to hear changes as they render. Loop playback leaves the patch alone. **Previous** and **Next** load the whole preset.
3. Under **Change the sound**, try the instrument's main knobs (macros). Shared knobs list the settings they change. Moving an **Automated** knob removes its automation. Automation on a setting itself takes priority over the knob. If there are no macros, the page points to **Modules**. Under **Tempo, transpose and extra effects**, **Transpose notes** is relative to the loaded notes or the last pitch edit in JSON. It leaves fixed oscillators alone.
4. Look at **Modules** to follow the sound. **Voice** runs for each note, then **Shared** works on the combined sound. The numbers follow the audio inputs, starting over for the shared part. Parallel sources share a number. Envelopes, LFOs and other sources outside the sound path appear separately. The first module on the path is selected when you load an instrument.
5. Use **Edit as JSON** for connections, notes, automation, modulation and lists such as partials. Press **Apply JSON** after a text edit, then **Play**. Until the new version is ready, Play previews the last successful render, if any. **Download WAV** and **Copy link** wait for the current version.

Select a module to see its main choice (such as the waveform), settings written in the patch and those moved by a knob, modulation or automation. A setting mapped to a macro shows the knob and its range. A modulated setting names what moves it. **More settings** counts the remaining controls. Open it to edit them. A control stays in its group as you adjust it, even after a render.

Extra effects follow the instrument. Editing one in **Modules** marks its slider **Custom**. Use its reset button to replace those settings with the simple effect.

**Play**, **Loop playback**, render status and **Save preset** stay beside the name as you scroll. Open **Audio details** for loudness and peak.

Change the name and description under **Preset name and description**. **Modified** means the instrument differs from the one you opened, even after a download. **Revert to original** brings the original back.

**Save preset** downloads a file like those in `presets/`, with a description, the instrument and an example phrase. Knob positions become the instrument's defaults. Only **Save preset** marks edits as saved. **Download patch JSON** exports the editor text for the command line, even if unfinished. It omits the description. **Open file** reads either file locally and renders it before replacing the current instrument. A shared link carries the patch alone.

The page asks before replacing unsaved edits. Your browser may also warn you when you leave. If local storage is available, the page keeps a draft of the name, description and patch text, including unfinished JSON, along with the original for reverting. Older drafts revert to the recovered snapshot. When you first open **Synth**, choose **OK** to restore the draft or **Cancel** to discard it and follow the link. Saving or discarding edits clears the draft.

## How it works

`src/lib.rs` compiles the engine to WebAssembly with a few `extern "C"` functions that pass bytes: a patch in, JSON and a WAV file out. That needs no `wasm-bindgen`, so no tool beside cargo and no dependency the engine does not have. A Web Worker renders the whole sound, then Web Audio plays it; nothing is synthesized in real time. A new render ends the one before.

The samples can differ from a native build in the last bits, as `sin`, `exp` and the like come from another library.

The presets come in the order of `src/presets.rs` of the engine, by kind. The effects of `page/shape.js` are nodes named `page_...` behind the `out` of the patch.

## Examples

Play **Breathtaking space**, or open **13 sounds** to see what it is made of. The waveform of the whole shows at once; either action starts rendering the sounds, and a bar counts them. Choose a place on any waveform to move all of them together. With the keyboard, focus a waveform and use the arrow keys, Home or End.

The play button of a sound plays it by itself, from where it enters unless the playhead is already within its notes. The large button goes back to the whole. **Mute** turns a sound off and **Solo** keeps just those you solo; bright waveforms are in the mix. Clear the last solo to bring back your mute choices.

Expand a sound by its name to see its modules in Synth order and its note count. **Open in Synth** opens the patch like a shared link. The page asks before replacing unsaved edits. **Back** returns to the same mix. Switching views stops playback.

Each entry in `tracks` in `page/app.js` gives a name, a description, the length, the number of sounds, the drawing of the whole and a JSON file, so the page lists examples before it loads the files. A test compares the drawing with the rendered sounds. In `page/track.json`, each layer has a name, a description, a level and a patch. The patches have the same length and are listed in order of entry. Workers render the layers in parallel. Playback can start while later layers are still rendering. Web Audio mixes them through a compressor.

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
