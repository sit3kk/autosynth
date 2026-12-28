# Live input (prototype)

A host calls `Live::prepare` off the audio thread, then owns the instrument
and calls it from one audio thread. The [VST3 and CLAP instrument](../plugin/README.md)
is a separate crate. Its host supplies MIDI and the sound device.

## Try a preset

From the checkout, give the example a preset id or a JSON file and a new
WAV path. It plays two keys, turns the first knob and lets both keys go.
It writes three seconds, including the initial latency.

```sh
cargo build --release --locked --example live
target/release/examples/live acid /tmp/acid.wav
cp presets/bass/acid.json /tmp/mine.json
# Edit /tmp/mine.json and run this again after each change.
target/release/examples/live /tmp/mine.json /tmp/mine.wav
```

A preset file has `instrument` and `example`. A [patch](format.md) has
`instrument` and `performance`. Either works in the example. For a first
change try another wave on the oscillator, or change the range of
`Brightness` under `instrument.macros`. A value in `performance.macros`
(or `example.macros`) takes the place of the default.

## In a host

```rust
use autosynth::{presets, Live, Registry};

fn main() -> Result<(), autosynth::Rejected> {
    let patch = presets::get("acid").unwrap().patch()?;
    let mut synth = Live::prepare(&Registry::standard(), &patch, 48_000)?;
    let _latency = synth.latency();
    let (mut left, mut right) = ([0.0; 128], [0.0; 128]);

    // One callback with a note 19 frames in.
    synth.process(&mut left[..19], &mut right[..19]);
    synth.note_on(48, 0.8);
    synth.process(&mut left[19..], &mut right[19..]);

    // Later callbacks can turn a knob and release that key.
    synth.set_macro("Brightness", 0.9);
    synth.process(&mut left, &mut right);
    synth.note_off(48);
    Ok(())
}
```

- Live events replace the phrase, its automation and looping. The patch
  supplies the tempo, gain, seed and starting knob positions. Each call
  affects the next input frame. Keep calling `process` during silence for
  releases and effects. In poly mode, when one envelope gates the only
  voice output, its release can stop the work of that voice early. This
  preserves stealing order and leaves clocks and effects running.
  Report `latency()` in frames to the host.
- `set_tempo` accepts 40 to 300 BPM. It preserves beat phase and takes
  effect at the next internal block boundary. The clock starts on the
  first note. Reset rewinds it and retains the requested tempo. Global
  controls already computed for interpolation finish their current tick.
  Beat delays reserve room for the slowest tempo during preparation.
- Host buffers can change length on every call, down to one frame.
  Unequal channels return false and silence without advancing time.
- MIDI keys 12 through 119, velocity above zero through 1.
  `note_on_accent` adds a separate accent from 0 to 1. Invalid inputs
  return false. `note_off` releases all instances of a key.
  A note released in its first frame lasts at least one
  internal sample. When voices run out, the oldest release gives way
  first, then the oldest held note. Only the outgoing voice fades.
  `all_notes_off` clears every held key. In mono, releasing the sounding
  key returns to the most recently pressed key still held, with its last
  velocity and accent. The same legato and glide rules apply as on an
  overlapping press. Slides and strings have no live events yet.
- `set_pitch_bend` takes a value from −1 to 1 for two semitones down
  to two up. It changes continuous pitch on all voices, including
  glides and releases. Note-off still uses the original key. A reset
  centres the wheel.
- `reset()` clears voices, effects and buffered audio in place. It rewinds
  the clock and keeps the last requested knob positions. The next note
  can start immediately. Use `all_notes_off()` for a normal release.
- Before the first valid note, `process` returns silence and the instrument
  clock waits. A knob set then acts like a starting value in
  `performance.macros`, including for LFO speeds. After that first note,
  a knob move starts on the next control tick and takes about 5 ms.
  Per-note settings latch on note start. In a voice, a macro on oscillator
  spread or LFO fade also latches there. Other fixed targets are refused.
- A wavetable can use its own frames, a moving position, even morphing,
  PM and FM together and any of the four warps. Preparation reserves
  two cycles and space to redraw them, including the lower octaves for
  PM and FM. Moving a warp can cost a transform every internal block.
  The [wavetable limits](known-issues.md) also apply live.
- Sample files and trigger lists need offline rendering. Beat ducking
  repeats at the current tempo. Choose a voice count that meets the
  host's deadline.
- Live `room` limits the size of each transform and spreads the work on
  older input across blocks. This keeps the same latency. The different
  grouping of sums can change the last digits of the samples.
- Prepare and drop instruments away from the callback. A note event
  may finish part of a voice block. The rendering and event methods
  use only prepared storage. In a custom registry, voice, shared and global
  modules must support `restart`. Keep allocation, locks and I/O out of
  all callbacks.
- On x86 with SSE and on AArch64, events and processing flush tiny
  floating-point results to zero and restore the host's control register.
  WebAssembly and other targets get no protection against denormals.

## Measurements

For a room, run `target/release/examples/live --room grand_piano` after
the build below. The CSV gives elapsed time per block and marks where a
16384-sample partition would end. Thread CPU time is zero outside Linux
x86-64.

```sh
cargo build --release --locked --example live
taskset -c 4 target/release/examples/live --measure 5 > live.csv
```

On Linux x86-64, choose an available CPU. Each run plays 1125 blocks
of 128 frames at 48 kHz, forcing one and eight voices per preset. Compare
the CPU time with elapsed time, which includes waits. The budget is
2667 µs. `always` counts block indices over the CPU budget in every run.
For a separate C3, `rms` and `peak` compare both channels with the offline
render after removing latency and excluding its final 5 ms fade.
