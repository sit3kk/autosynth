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
use autosynth::{presets, Live};

fn main() -> Result<(), autosynth::Rejected> {
    let patch = presets::get("acid").unwrap().patch()?;
    let mut synth = Live::prepare(&patch, 48_000, 128)?;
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
  releases and effects. Report `latency()` in frames to the host.
- `max_block` must be positive. Storage depends on the internal block,
  so even a longer buffer works. Unequal channels return false and silence.
- MIDI keys 12 through 119, velocity above zero through 1.
  `note_on_accent` adds a separate accent from 0 to 1. Invalid inputs
  return false. `note_off` releases all instances of a key.
  `all_notes_off` clears every held key. In mono, releasing the sounding
  key returns to the most recently pressed key still held, with its last
  velocity and accent. The same legato and glide rules apply as on an
  overlapping press. Slides, strings and bends have no live events yet.
- `reset()` clears voices, effects and buffered audio in place. It rewinds
  the clock and keeps the last requested knob positions. The next note
  can start immediately. Use `all_notes_off()` for a normal release.
- Before the first valid note, `process` returns silence and the instrument
  clock waits. A knob set then acts like a starting value in
  `performance.macros`, including for LFO speeds. After that first note,
  a knob move starts on the next control tick and takes about 5 ms.
  Per-note settings latch on note start. In a voice, a macro on oscillator
  spread or LFO fade also latches there. Other fixed targets are refused.
- Only built-in modules are available. Sample files, active wavetable
  warp and trigger lists need offline rendering. Beat ducking repeats at
  the patch tempo. Choose a voice count that meets the host's deadline.
- Live `room` limits the size of each transform and spreads the work on
  older input across blocks. This keeps the same latency. The different
  grouping of sums can change the last digits of the samples.
- Prepare and drop instruments away from the callback. A note event
  may finish part of a voice block. The rendering and event methods
  use only prepared storage. The library does no thread handoff.

## Measurements

```sh
cargo build --release --locked --example live
taskset -c 0 target/release/examples/live --measure > live.csv
```

`--measure` now plays 1125 consecutive blocks of 128 frames at 48 kHz
per run, long enough to cross the boundaries of large convolution stages.
The [recorded results](live.csv) and table below are from the earlier
375-block runs on one logical CPU. A block has 2666.67 µs.
Preparation is outside the measurement. The first block includes all
note starts. The one-key run holds MIDI 48, the eight-key run holds
48, 52, 55, 59, 62, 65, 69 and 72. All velocities are 0.8. Both runs
force poly mode with the requested limit and no glide, including for
instruments normally played in mono. A struck sound can decay during
the run. No knob changes or stealing in the timing run.

`cpu` and `cpu_max` give mean and worst thread CPU time per block in
microseconds on Linux x86-64. Elsewhere they are NA. `wall` and
`wall_max` include scheduling delays. `late` counts elapsed times over
the deadline. The suffix 1 or 8 gives the number of keys. A single run
on a shared cloud machine cannot certify a real-time deadline.

The last three columns compare a separate one-shot in the instrument's
own voice mode. Play C3 at velocity 0.8 from frame zero for 12000 frames
at 120 BPM. Remove score automation. Render one second both ways, shift
the live output by `latency` frames, and compare both channels up to the
offline file's final 5 ms fade. `rms` and `peak` are the root mean square
and largest absolute sample differences, full scale 1. This probe does
not measure overlapping, stolen or bent notes.

Live knobs use the same single-precision tables as offline automation.
An offline knob at rest is double precision. Moving parameters also take
different paths through some modules. Live releases use the longest
duration reachable by a knob, calculated before the actual hold time
is known. The offline scheduler can fade earlier. Notes between ticks
can split a voice block and change parameter interpolation. A live
instrument starts without the preceding round of a loop.

## Check offline output against main

Use the same compiler, platform and profile. Save the binary from a
clean build of the base revision before changing the source. For the
measurements here the base was `3300e5c`.

```sh
cargo build --release --locked
cp target/release/autosynth /tmp/as-main
# After the changes
cargo build --release --locked
set -eu
d=$(mktemp -d)
for file in presets/*/*.json; do
    id=$(basename "$file" .json)
    /tmp/as-main render "$id" "$d/base-$id.wav" >/dev/null
    target/release/autosynth render "$id" "$d/live-$id.wav" >/dev/null
    cmp "$d/base-$id.wav" "$d/live-$id.wav"
done
```

## Results on this machine

Intel Xeon Platinum 8573C, Linux x86-64, Rust 1.101.0, release profile.
The CSV is the run with no other test jobs running. For each column
the budget is 2666.67 µs. A miss in the last column includes time
when the audio thread did not run.

| Keys | Median of means (CPU µs) | Highest mean (CPU µs) | Worst block (CPU µs) | Presets over budget on average | Presets with a late block |
|---|---:|---:|---:|---:|---:|
| 1 | 241.49 | 524.80 | 66996.15 | 0 | 13 |
| 8 | 850.04 | 3835.07 | 22742.79 | 2 | 68 |

At eight voices, `prowling_bass` and `lead` exceeded the mean budget. Reduce polyphony for these two.

The [first run](live-loaded.csv) used the same command with the release tests on other cores.
In that run 11 averaged over budget at eight voices. The additional nine were `grinding_bass`, `heaving_bass`, `smouldering_bass`, `screech`, `yowling_lead`, `gulping_lead`, `unfolding_chord`, `clashing_stab`, `trembling_voices`.

Median RMS error was 3.91e-9. The highest RMS was 3.35e-5 on `kalimba`.
The largest sample difference was 0.00110635 on `rave_stab`.
All 111 offline preset WAVs matched the base revision by SHA-256.
