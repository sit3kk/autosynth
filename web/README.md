# autosynth in the browser

[Open the synth](https://sit3kk.github.io/autosynth/) · [Play the example](https://sit3kk.github.io/autosynth/#track) · [Patch format](../docs/format.md) · [Run locally](#run-locally)

Start with a preset, change the instrument and download a WAV. The editor renders audio on your device. Your patches stay in the browser unless you share them.

<a href="https://sit3kk.github.io/autosynth/#preset=acid">
  <picture>
    <source media="(max-width: 600px)" srcset="../docs/img/synth-mobile.png">
    <img src="../docs/img/synth.png" alt="Acid in the autosynth editor with playback controls, a waveform and the Brightness, Squeal, Decay and Grit macros.">
  </picture>
</a>

## Synth

### Try a preset

1. Open [Acid](https://sit3kk.github.io/autosynth/#preset=acid) or choose a category and a sound under **Presets**. On a phone, expand **Presets** below the player.
2. Press **Play**. Acid loops by default. The arrows beside Play move between presets. Click or tap the waveform to jump to a different point.
3. In **Macros**, move **Decay** to change how quickly the filter closes. Move **Grit** to change both the filter drive and the amplifier level.
4. Choose **Download WAV** to keep the result. The measurements below the player show the duration, loudness and peak level of the render.

**Undo** reverses one edit, including a whole slider drag. **Reset to original** restores the sound you opened. You can undo that reset too.

### Build an instrument

Choose **New synth** to pick a part, a tone, a note shape and effects. **Listen** previews the choices while keeping your current sound open. **Create** opens the new instrument with macros for your choices.

| Control | What changes |
|---|---|
| **Macros** | Each slider can control several settings. Moving an **Automated** macro removes its automation. Automation on an individual setting still takes priority. |
| **Tempo, transpose and extra effects** | Transpose shifts the loaded notes relative to their original pitch or the last pitch edit in JSON. Fixed oscillators keep their pitch. Extra effects run after the instrument. |
| **Modules** | Select a module to inspect its settings, macro ranges and modulation sources. **More settings** reveals the remaining controls. |
| **Patch JSON** | Edit notes, connections, automation, modulation inputs such as `pm` and `fm`, partials and custom wave frames. |

In **Modules**, follow the numbers through **Voice** for each note, then **Shared** for the mix. The numbering restarts in each group. Modules with the same number run in parallel. Envelopes, LFOs and other control sources appear separately.

Custom wave frames replace the bank selector. Editing an extra effect in **Modules** marks its slider **Custom**. Reset replaces your custom settings with the effect’s default slider value.

### Edit a patch

Moving a control highlights the corresponding line in **Patch JSON**. When you edit the text, the editor renders after a short pause. Press Ctrl+Enter or ⌘+Enter to apply immediately.

If the patch fails, look below the editor for the error. **Play** can still preview the last successful render. **Download WAV** and **Copy link** become available again when the current patch renders successfully.

### Save and share

| Action | What you keep |
|---|---|
| **Save** | A sound in **My sounds** in this browser. Saving it again updates the same entry. Clearing browser data removes local sounds. |
| **Download WAV** | The rendered audio. |
| **Download JSON** | A reusable preset with a description, an `instrument` and an `example` phrase. Current macro positions become the instrument’s defaults. |
| **Copy** in **Patch JSON** | A patch with an `instrument` and a `performance`. Save the text as `my-sound.json` for the [command line](../README.md#from-the-browser). |
| **Copy link** | A link to the current patch. Anyone with the link can open it. |

To render the patch you copied, run `autosynth render my-sound.json my-sound.wav`. For custom wave frames such as those in Aurora, use a CLI built from the same revision as the editor.

**Rename** edits the name and description. **Delete** removes an entry from **My sounds** or **Not saved**.

**Not saved** marks a new or changed sound that you haven’t saved or downloaded as JSON. The editor asks before replacing unsaved work. A newly created sound remains under **Not saved** while you try other presets.

When local storage is available, the editor keeps a draft of the name, description and patch text, including unfinished JSON, alongside the original. When you reopen **Synth**, choose **OK** to restore the draft or **Cancel** to discard it and follow the link. Saving or discarding edits clears the draft.

### Open a file or a reply from an AI chat

Use **Open file**, drop a JSON file on the page or choose **Paste** in **Patch JSON**. The editor accepts both patches and preset files. If clipboard access is unavailable, paste into the field that appears.

To request a sound from an AI chat, choose **Prompt template**. Describe the sound, choose **Copy prompt** and send it to the chat yourself. Copy the full reply, including any surrounding text, and choose **Paste reply**.

A single valid sound opens and plays. **Undo** beside its name restores the previous sound. If the reply contains several options, choose **Listen** to preview one or **Open** to edit it. An invalid option shows its error and leaves your current sound intact.

## Example

[Play Breathtaking space](https://sit3kk.github.io/autosynth/#track) to explore the layers of a track. Press **Play** to start rendering. Playback can begin while later layers are still rendering.

- Select a layer name to mute it. Select it again to bring it back.
- Click or tap any waveform to move all layers together. With a waveform focused, use the arrow keys, Home or End.
- Switching views stops playback and preserves the mute settings.

## MCP

Open [MCP](https://sit3kk.github.io/autosynth/#mcp) to copy the server URL and follow the instructions for Claude or ChatGPT. The connector renders on the server. Anyone with an MP3 or WAV link can download the sound for up to 24 hours. Switching to MCP keeps your edits in Synth.

## Links

| URL fragment | Opens |
|---|---|
| No fragment or `#synth` | Synth, starting with Acid |
| `#preset=acid` | Acid in Synth |
| `#mine=...` | A sound saved in this browser |
| `#patch=...` | A patch encoded as compact JSON, compressed with raw DEFLATE and encoded as base64url |
| `#track` | Example |
| `#mcp` | Server URL and setup for Claude and ChatGPT |

The browser leaves the fragment out of HTTP requests. A shared patch stays out of the web server’s request logs.

## Run locally

From the repository root, build the WebAssembly module and start a local HTTP server.

```bash
rustup target add wasm32-unknown-unknown
web/build.sh
python3 -m http.server 8000 --bind 127.0.0.1 -d web/dist
```

Open [the local editor](http://127.0.0.1:8000/). Opening `index.html` directly prevents the browser from loading the modules and workers.

Any static host can serve `web/dist`. For GitHub Pages, set **Settings → Pages → Source** to **GitHub Actions**, then run the `pages` workflow manually.

## How it works

[The Rust entry point](src/lib.rs) exposes the engine to WebAssembly through `extern "C"` functions. A Web Worker renders a complete patch into a WAV file and returns measurements as JSON. Web Audio plays the result. A new render cancels the previous one. The browser and native builds can differ in the last bits of a sample because they use different math libraries.

| Source | Responsibility |
|---|---|
| [Presets](../src/presets.rs) | Preset order and categories |
| [Instrument builder](page/recipe.js) | Questions in New synth and the patch they produce |
| [Extra effects](page/shape.js) | Adds `page_...` nodes after the instrument output |
| [Editor](page/app.js) | Editor state and the list of example tracks |
| [Track data](page/track.json) | Layer names, descriptions, waveform previews, levels and patches in order of entry |
| [Track player](page/track.js) | Renders layers in parallel and mixes them through a compressor |

The editor displays stored waveform previews before rendering. A test compares each preview with the rendered sound. All layers share the same duration.

## Limits

The editor applies these limits in addition to the engine’s checks.

| Resource | Browser | Engine |
|---|---|---|
| Estimated work of a render | 10 s | 60 s |
| Working buffers, estimated | 384 MB | 512 MB for modules |
| Patch text | 1 MiB | |
| Patch text in a link | 256 KiB, nested 16 deep | |
| Render timeout | 60 s | |

Estimated work uses timings from the reference machine. Actual rendering time depends on the browser and device.

## Test

```bash
cargo test --locked --manifest-path web/Cargo.toml
web/build.sh
node --test web/tests/*.mjs
```
