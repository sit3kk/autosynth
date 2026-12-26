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
- A wavetable can use its own frames, a moving position, even morphing,
  PM and FM together and any of the four warps. Preparation reserves
  two cycles and space to redraw them, including the lower octaves for
  PM and FM. Moving a warp can cost a transform every internal block.
  The [wavetable limits](known-issues.md) also apply live.
- Sample files and trigger lists need offline rendering. Beat ducking
  repeats at the patch tempo. Choose a voice count that meets the
  host's deadline.
- Live `room` limits the size of each transform and spreads the work on
  older input across blocks. This keeps the same latency. The different
  grouping of sums can change the last digits of the samples.
- Prepare and drop instruments away from the callback. A note event
  may finish part of a voice block. The rendering and event methods
  use only prepared storage. The library does no thread handoff.

## Measurements

```sh
cargo build --release --locked --example live
taskset -c 4 target/release/examples/live --measure 5 > live.csv
```

`--measure` plays 1125 consecutive blocks of 128 frames at 48 kHz per
run, long enough to cross the boundaries of large convolution stages. The
argument is an odd number of runs, by default one. Each run starts fresh.
The [recorded results](live.csv) and the tables below are from earlier
runs of 375 blocks on one logical CPU, with 115 presets and before the work
on older input was spread across blocks. A block has 2666.67 µs.
Preparation is outside the measurement. The first block includes all
note starts. The one-key run holds MIDI 48, the eight-key run holds
48, 52, 55, 59, 62, 65, 69 and 72. All velocities are 0.8. Both runs
force poly mode with the requested limit and no glide, including for
instruments normally played in mono. A struck sound can decay during
the run. No knob changes or stealing in the timing run.

Each row pools the five runs (1875 blocks per voice count). Times are
in microseconds. The suffix 1 or 8 gives the number of keys.

| Column | Meaning |
|---|---|
| `cpu`, `cpu_max` | Mean and longest thread CPU time on Linux x86-64, NA elsewhere |
| `wall`, `wall_max` | Mean and longest elapsed time, including waits |
| `late`, `cpu_late` | Blocks past the deadline and how many of those also exceeded it on the thread clock |
| `cpu_at_wall_max` | CPU time of the longest elapsed block |
| `median_max`, `median_block` | Highest median CPU time across the runs at the same block index, and that index from zero |
| `always` | Number of block indices where CPU time exceeded the deadline in every run |

Subtract `cpu_late` from `late` to count misses where CPU time alone fit.
The two maxima can occur at different indices. Compare `wall_max` with
`cpu_at_wall_max` to see the gap on the same callback. The gap includes
descheduling and measurement overhead. A virtual CPU can also be taken
away by the host. The thread clock cannot separate all such stalls from
DSP work. Repeated misses at one index help locate expensive steps.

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
instrument starts without the preceding round of a loop. Long rooms
use smaller FFTs live, which changes rounding in their tails.

## Check offline output against main

Use the same compiler, platform and profile. Save the binary from a
clean build of the base revision before changing the source. For the
measurements here the base was `be9d7f8`.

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

Intel Xeon Platinum 8573C, Linux x86-64 guest, Rust 1.101.0, release
profile. Five runs on CPU 4 with no other test jobs running. Each row
covers 115 presets and 215625 callbacks. Times are in microseconds.

| Keys | Median of CPU means | Highest CPU mean | Worst CPU | Worst elapsed | Presets late | Late blocks | Of these, over on CPU |
|---|---:|---:|---:|---:|---:|---:|---:|
| 1 | 249.31 | 586.79 | 88836.11 | 88850.75 | 67 | 296 | 281 |
| 8 | 892.44 | 4578.02 | 121873.96 | 196528.51 | 109 | 12021 | 11831 |

With one key, no index was over budget in all five runs.
At eight voices, 190 late blocks fit on the thread clock.
18 presets went over on the median at some block index.
The following exceeded the mean budget or ran over at the same index
in all five runs. Those 525 indices account for 2625 callbacks.
Try fewer voices on these instruments.

| Preset | Mean CPU (µs) | Worst median CPU (µs) | Indices over in all five |
|---|---:|---:|---:|
| `prowling_bass` | 4578.02 | 7828.20 | 375 |
| `gnashing_bass` | 3543.54 | 5727.67 | 24 |
| `lead` | 3175.17 | 4755.30 | 60 |
| `babbling_bass` | 3170.81 | 4515.10 | 24 |
| `smouldering_bass` | 2949.05 | 4148.85 | 6 |
| `heaving_bass` | 2916.98 | 5535.65 | 4 |
| `unfolding_chord` | 1970.65 | 3525.14 | 32 |

Another 11 exceeded the budget at the same index in at least three runs.
These were `grinding_bass`, `screech`, `rave_stab`, `bouzouki`,
`pulse_horns`, `breathing_pad`, `settling_metal`, `gulping_lead`,
`yowling_lead`, `clashing_stab`, `warm_brass_pad`.

On `deep_kick` the longest elapsed block at eight voices took
196528.51 µs, including 1909.59 µs of thread CPU time.
Across the whole command, including setup and comparison renders,
Linux recorded 64.93 s of steal time in 349.99 s (18.6%).
To measure this, subtract the eighth counter of `grep '^cpu4 ' /proc/stat`
before the run from the same counter afterwards and divide by
`getconf CLK_TCK`. This total cannot be assigned to individual blocks.

The earlier single run at `e2b548f` found 68 of 111 late at eight voices.
Of these, 67 also had a CPU maximum over budget. That run did not pair
the maxima or record repeatability. Only `tambourine` was late with all
CPU times under budget. Five runs give five times as many chances to
miss. Of the original 111, 105 missed at least once here.

In a [second five-run sample of the original bank](https://github.com/sit3kk/autosynth/blob/b20aac1/docs/live.csv)
with the same DSP, 104 of 111 missed. Only `prowling_bass` and `lead`
exceeded the mean budget in both samples. `unfolding_chord` had
repeatable peaks in both. `smouldering_bass` and `heaving_bass` crossed
the mean budget in the latest sample alone.
The [older loaded run](live-loaded.csv) used the
single-run format with tests on other cores.

### A periodic peak in long rooms

This separate probe used the 111-preset bank at `b20aac1`. The four
additional presets in `be9d7f8` made no changes to the room code.

```sh
for id in opening_choir grand_piano upright_bass clang clean_guitar; do
    taskset -c 4 target/release/examples/live --room "$id" > "$id.csv"
done
```

Retrigger C3 every 16384 internal samples. Take the median CPU time
of the 24 calls marked `boundary=true`. For long responses these used to
include a 32768-point FFT. With the live partition limit of 2048 samples
the largest FFT has 4096 points. For the old partition sizes use
`Convolver::new` in place of `Convolver::live` in `room.rs` and rebuild.

| Preset | Former boundary (µs) | Same calls now (µs) |
|---|---:|---:|
| `opening_choir` | 2772 | 809 |
| `grand_piano` | 2556 | 940 |
| `upright_bass` | 1544 | 289 |
| `clang` | 2089 | 597 |
| `clean_guitar` | 653 | 733 |

Smaller transforms run more often. For `opening_choir`, the other
2048-sample boundaries went from 529 to 827 µs. The mean over the
whole probe stayed at 501 µs. Offline rendering keeps its partition sizes.

### Render comparison

Median RMS error was 4.08e-09. The highest RMS was 3.35e-05 on `kalimba`.
The largest sample difference was 0.001106346 on `rave_stab`.
All 115 offline preset WAVs matched the base revision by SHA-256.
