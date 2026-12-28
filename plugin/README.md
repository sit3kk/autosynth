# AutoSynth for VST3 and CLAP (prototype)

AutoSynth has no window of its own. Use the host’s parameter list to
choose a factory program and adjust its macros and output. This stereo
instrument uses the library’s [live input](../docs/live.md) and includes
115 factory instruments. The host supplies the keyboard and audio device.
There is no patch editor, file picker or standalone player.

## Install a test build

Open the CI run for the commit you want, download the artifact for your
system and extract it. The download needs a GitHub sign-in and is kept for
90 days. Keep the licence files and `NOTICES.txt`. Quit the
host before replacing a plugin. Copy the entire bundle for each format
your host uses, including everything inside it.

### macOS on Apple silicon only

Use `AutoSynth-macos-arm64.tar.gz` with a native arm64 host. Intel Macs
and hosts running under Rosetta are unsupported. In Finder, use **Go >
Go to Folder** to reach the folders below. Create them if needed.

| Bundle | Copy into |
|---|---|
| `AutoSynth.vst3` | `~/Library/Audio/Plug-Ins/VST3/` |
| `AutoSynth.clap` | `~/Library/Audio/Plug-Ins/CLAP/` |

The bundles are signed ad hoc and have no Apple notarisation. If macOS
blocks a downloaded build, verify its source first. Only for a build you
trust, run the line for each bundle you installed in Terminal. These
commands remove quarantine from those two bundles only.

```sh
xattr -dr com.apple.quarantine "$HOME/Library/Audio/Plug-Ins/VST3/AutoSynth.vst3"
xattr -dr com.apple.quarantine "$HOME/Library/Audio/Plug-Ins/CLAP/AutoSynth.clap"
```

In FL Studio, install the VST3 and start FL Studio in native mode. Open
**Options > File settings > Manage plugins**, enable **Verify plugins**
and click **Find installed plugins**. For an update, enable **Rescan
previously verified plugins** before scanning. Look for AutoSynth in the
generator list and add it to the Channel Rack. See the [FL Studio scan
guide](https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/basics_externalplugins.htm).
Logic Pro and GarageBand require Audio Units (AU). This build has no AU.

### Windows x64

Extract `AutoSynth-windows-x64.zip`. Copy the `AutoSynth.vst3` folder to
`C:\Program Files\Common Files\VST3\` and `AutoSynth.clap` to
`C:\Program Files\Common Files\CLAP\`. Rescan in the host.

### Linux x86-64

Extract `AutoSynth-linux-x86_64.tar.gz`. Copy the `AutoSynth.vst3` folder
to `~/.vst3/` and `AutoSynth.clap` to `~/.clap/`. Rescan in the host.
[plugframe 0.3.9](https://github.com/emulette/plugframe/blob/v0.3.9/README.md#formats)
supports Ubuntu 26.04 and newer. Other distributions may work if their
glibc is recent enough.

## Build

In this directory with Rust 1.99 or later and Python 3 for the notices:

```sh
cargo install --locked cargo-plugframe --version 0.3.9
cargo plugframe bundle --release --locked
python3 notices.py
```

Look in `target/bundles/` under this directory, or `$CARGO_TARGET_DIR/bundles/`
if set. Follow the install steps above for the bundles in that directory.

## Play

1. Put AutoSynth on an instrument track. Enable input monitoring and play
   MIDI 48, or draw a note in a clip. Start at 48 kHz and 256 frames.
2. Open the host's parameter view. Choose a factory program to start with
   its knob defaults. Changing only **Preset** keeps the current knob
   offsets. Both keep **Output**, a linear gain from 0 to 1, initially 0.8.
3. Automate the numbered knobs. The six slots follow the patch's macro
   order. Zero is the preset setting, −1 and +1 reach the two ends of the
   knob. A slot labelled **Unused** does nothing. Some hosts cache names.
   Macros take their starting values before the first note, including
   after a reset or a program change that replays held notes. Later moves
   and Output changes take about 5 ms. Some targets latch at note start.
4. Save and reopen the project. Check the program, macros and output.
   The project stores these settings by index. The number and order of
   a patch’s macros are part of the saved state too. Changing them can
   redirect saved automation. Playing notes and effect tails are not saved.

All MIDI channels share one keyboard. Keys 12 through 119, velocity,
and sustain (CC64) are supported. Releasing a key releases all its
instances. Mono programs return to the last key still held. CC123
releases all keys and lets effects ring out. CC120 clears voices and
effects at the event and fades the last output frame to silence. A new
note can start at the same event offset. MIDI program change, channel
pressure and polyphonic key pressure are ignored.

Beat-based delays, ducking, LFOs and point envelopes follow the last
valid tempo the host supplies (40 to 300 BPM). Before that, including
after a host reset, they use the patch tempo. The beat clock starts at
the first note. It follows speed changes without aligning to the host's
bar position or jumping on seeks. Delay times move over 10 ms, which
can change the pitch of an echo. Millisecond delay times stay fixed.

Pitch bend spans two semitones each way. The modulation wheel (CC1)
moves the first macro from its current automated position towards its
maximum. It has no effect on a program without macros. Lowering the
wheel restores the automated value. The wheels are shared across
channels, survive program changes and clear on a host reset. Send
each wheel and its return on the same channel, since repeated values
on another channel may be filtered. Per-note tuning is unsupported. They do
not overwrite saved knobs. A sound that samples pitch or a macro at
note start may respond only on the next press.

## Bring a web sound into the plugin

In Synth, open a JSON file or edit a sound, then choose **Download
VST3 preset** beside **Download JSON**. In a VST3 host with preset
file support, load this `.vstpreset` into AutoSynth. Older builds
cannot open it. This file is for VST3 only. Both plugin formats
understand JSON in their component state.

The plugin copies the JSON into its saved state. Keep a separate
JSON export for editing. **Source** switches between the imported
sound and the factory bank. With no import, both play the bank.
Choosing a full factory program clears the import. The **Preset**
parameter changes which factory sound will play when **Source** is
**Factory**. Changing **Preset** leaves the JSON and source intact.
A web sound uses the host's notes and automation. Its example phrase
does not play. Keep the macro order stable in later edits.

Use at most 1 MiB of UTF-8 JSON, six macros, no external samples or
trigger lists and at most one limiter. The plugin checks memory at
192 kHz before accepting an import and always plays imported sounds
with the soft output guard, even when the file turns it off.
The file must contain `instrument` with `performance`, or a downloaded
preset with `instrument`, `example` and optional `about`. A file the
plugin cannot prepare is refused before replacing the current sound.

## Timing and limits

- The plugin reports one latency for the bank at a given rate, including
  the internal block and limiter lookahead. At 48 kHz it is 544 frames
  (11.33 ms), plus the host's own buffering. At integer rates from 22,050
  to 192,000 Hz it runs the engine directly. Other rates from 1,000 to
  1,536,000 Hz use a windowed sinc converter, at extra CPU cost.
- Activation prepares the selected instrument. Transport resets clear
  that instrument in place, ready for the next note even after repeated
  resets. Until the first valid note, the instrument clock waits.
- A worker builds replacements and drops retired instruments. During
  realtime playback the previous instrument keeps playing while the next
  loads. Short notes can finish on the previous instrument. When the host
  marks a block offline, the plugin waits for the selected program before
  processing that block. Hosts that export without marking blocks offline
  may keep the previous program for a moment. The incoming program
  retriggers held keys and fades in over 5 ms after its latency.
- The worker sleeps between requests. If loading fails, the current
  instrument keeps playing and receiving notes and releases. Select a
  different program and try again. If the worker stopped, reactivate the
  plugin. After a release the engine keeps running through silence so
  effect tails and beat-synced modulation stay in time.
- The [engine measurements](../docs/live.md#measurements) exclude host overhead
  and overlapping instruments during changes. Try a larger buffer for
  intermittent dropouts. For sustained overload, play fewer voices or
  freeze the track.

## Check

```sh
cargo fmt --check
cargo clippy --all-targets --locked -- -D warnings
CARGO_PROFILE_RELEASE_OVERFLOW_CHECKS=true cargo test --release --locked
cargo plugframe bundle --release --locked
validator "$PWD/target/bundles/AutoSynth.vst3"
clap-validator validate --jobs 2 "$PWD/target/bundles/AutoSynth.clap"
```

The last two commands need the Steinberg SDK validator and clap-validator
on the path. On a new host, also try sustain through a program change,
mute with Output, start and stop transport, then save and reopen the
session and compare a bounce. Keep the order in `src/bank.rs` stable when
adding presets. Sessions store the program index.

## Licences

This crate is MIT OR Apache-2.0. It has its own lockfile and Rust minimum.
[plugframe 0.3.9](https://github.com/emulette/plugframe/tree/v0.3.9)
and the [Rust VST3 bindings](https://github.com/coupler-rs/vst3-rs)
are MIT OR Apache-2.0. The [VST 3 interfaces](Steinberg-MIT.txt)
and [CLAP](CLAP-MIT.txt) carry MIT notices. The notices script collects
these and the dependency licences, including ISC for libloading and the
Unicode data licence. Retain the copyright and permission notices when
copying the binaries.
