# autosynth in a browser

A static page: choose a preset, move its macros, change the tempo, transpose notes and add effects, edit the patch, play it, download the WAV, copy a link to it. It reads only its own files and sends nothing.

```bash
rustup target add wasm32-unknown-unknown
web/build.sh
python3 -m http.server -d web/dist
```

`web/dist` can be served from any static host. The workflow `pages` puts it on GitHub Pages; it is started by hand, after Settings > Pages > Source is set to GitHub Actions. Opened as a file it does not run: a browser loads modules and workers only over http.

Use **Download VST3 preset** next to **Download JSON** to load the
current sound in a compatible [AutoSynth instrument](../plugin/README.md#bring-a-web-sound-into-the-plugin).
The host supplies the notes. Keep the JSON for further editing.

## Synth

1. Choose a kind and a preset, make one with **New synth**, or use **Open file** for a local file.
2. Press **Play**, beside the waveform, and check **Loop** to hear changes as they render. Loop leaves the patch alone. The arrows on both sides of **Play** open the previous and the next preset.
3. Under **Change the sound**, try the instrument's main knobs (macros). Shared knobs list the settings they change. Moving an **Automated** knob removes its automation. Automation on a setting itself takes priority over the knob. If there are no macros, the page points to **Modules**. Under **Tempo, transpose and extra effects**, **Transpose notes** is relative to the loaded notes or the last pitch edit in JSON. It leaves fixed oscillators alone.
4. Open **Modules** for every setting. **Voice** runs for each note, then **Shared** works on the combined sound. The numbers follow the audio inputs, starting over for the shared part. Parallel sources share a number. Envelopes, LFOs and other sources outside the sound path appear separately. The first module on the path is selected when you load an instrument.
5. **The same sound as JSON**, at the bottom, is the patch that plays. A control above changes it and lights the line. Edit it for connections, notes, automation, modulation (including `pm` and `fm`) and lists such as partials and wave frames: once it is whole, it renders when you stop typing, or at once with Ctrl or ⌘ + Enter, and what is wrong with it is said below. Until then, Play previews the last successful render, if any. **Download WAV** and **Copy link** wait for the current version.

Select a module to see its main choice (such as the waveform), settings written in the patch and those moved by a knob, modulation or automation. A setting mapped to a macro shows the knob and its range. A modulated setting names what moves it. When a module has its own frames, they replace the bank selector. **More settings** counts the remaining controls. Open it to edit them. A control stays in its group as you adjust it, even after a render.

Extra effects follow the instrument. Editing one in **Modules** marks its slider **Custom**. Use its reset button to replace those settings with the simple effect.

**New synth** asks what the sound plays, how it sounds, what each note does and which effects it has. **Listen** plays the choices and leaves the open sound alone; **Create** opens them in Synth, with knobs for what was chosen. The questions and the patch they make are in `page/recipe.js`.

**Paste**, next to **Copy** above the JSON, opens the preset or patch on the clipboard in place of the current sound, and **Undo** next to its name goes back. Where the browser does not let the page read the clipboard, a field to paste into appears. Pasting anywhere on the page outside a field, or into the JSON, does the same, and a file can be dropped on the page. The text around the sound, as in the answer of an AI chat, does not matter. If there are several sounds, the page checks each and lists them to hear and open; one that does not work shows why and leaves the current sound alone. **Prompt template** opens a form that writes the request for the chat and copies it.

**Undo** takes back one change at a time, a whole drag as one. **Reset to original** goes back to the sound as you opened it, and Undo takes that back too. Change the name and description under **Rename**. Its length, loudness and peak stand beside them.

**Save** keeps the sound in this browser, under **My sounds**; saving it again replaces it. **Rename** opens its name and description, and **Delete** removes a sound that you saved or that is under **Not saved**. Clearing the data of the browser removes them all, so use **Download JSON** for a file to keep, which **Open file** or **Paste** opens again: one like those in `presets/`, with a description, the instrument and an example phrase. Knob positions become the instrument's defaults. The command line takes a patch instead: copy the text of the JSON into a file. A shared link carries the patch alone.

**Not saved** means that neither **Save** nor **Download JSON** holds the sound as it is: it has changes, or it is new from **New synth**, a file or a chat. The page asks before replacing it. A new sound stays in the list under **Not saved** while you try others. Your browser may also warn you when you leave. If local storage is available, the page keeps a draft of the name, description and text, including unfinished JSON, along with the original. When you next open **Synth**, choose **OK** to restore the draft or **Cancel** to discard it and follow the link. Saving or discarding edits clears the draft.

## How it works

`src/lib.rs` compiles the engine to WebAssembly with a few `extern "C"` functions that pass bytes: a patch in, JSON and a WAV file out. That needs no `wasm-bindgen`, so no tool beside cargo and no dependency the engine does not have. A Web Worker renders the whole sound, then Web Audio plays it; nothing is synthesized in real time. A new render ends the one before.

The samples can differ from a native build in the last bits, as `sin`, `exp` and the like come from another library.

The presets come in the order of `src/presets.rs` of the engine, by kind. The effects of `page/shape.js` are nodes named `page_...` behind the `out` of the patch.

## Example

Below **Breathtaking space** are the sounds it is made of, each with a description and its waveform. Press Play: that starts rendering them, and a bar counts them. Choose a place on any waveform to move all of them together. With the keyboard, focus a waveform and use the arrow keys, Home or End.

The name of a sound is its switch: click it to turn the sound off, and again to turn it on. The waveform of a sound that is off is dim. Switching views stops playback and keeps the switches.

Each entry in `tracks` in `page/app.js` gives a name, a description, the length, the drawing of the whole and a JSON file. In `page/track.json`, each layer has a name, a description, a drawing, a level and a patch. The page shows the drawings before anything renders; a test compares them with the rendered sounds and prints the ones to put there. The patches have the same length and are listed in order of entry. Workers render the layers in parallel. Playback can start while later layers are still rendering. Web Audio mixes them through a compressor.

## Links

| After the address | Opens |
|---|---|
| No fragment or `#synth` | Synth, starting with Acid |
| `#preset=acid` | The preset in Synth |
| `#mine=...` | A sound saved in this browser |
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
