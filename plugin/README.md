# AutoSynth for VST3 and CLAP (prototype)

A stereo instrument over the library's [live input](../docs/live.md). The
DAW supplies the keyboard, audio device and generic parameter view. The
plugin contains the 115 factory instruments. It has no patch editor, file
picker or standalone player.

## Build

In this directory with Rust 1.99 or later and Python 3 for the notices:

```sh
cargo install --locked cargo-plugframe --version 0.3.9
cargo plugframe bundle --release --locked
python3 notices.py
```

Look in `target/bundles/` under this directory, or `$CARGO_TARGET_DIR/bundles/`
if set. Keep `NOTICES.txt` with the binaries. On Linux, copy the entire
`AutoSynth.vst3` directory to `~/.vst3/` or the file `AutoSynth.clap` to
`~/.clap/`. Use the host's scan paths on other systems. Rescan plugins.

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
   The project stores these settings. It does not store a recording,
   playing notes or effect tails.

All MIDI channels share one keyboard. Keys 12 through 119, velocity,
and sustain (CC64) are supported. Releasing a key releases all its
instances. Mono programs return to the last key still held. CC123
releases all keys and lets effects ring out. CC120 clears voices and
effects at the event and fades the last output frame to silence. A new
note can start at the same event offset. There is no pitch bend, channel
expression or tempo sync. Beat effects follow the preset tempo.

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
  processing that block. The incoming program retriggers held keys and
  fades in over 5 ms after its latency.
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
