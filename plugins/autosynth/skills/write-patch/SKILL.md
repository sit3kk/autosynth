---
name: write-patch
description: Write and adjust patches for autosynth, a synthesizer controlled by JSON patches, and render them to WAV files. Use when asked to make or change a synthesizer sound, such as a bass, pad, stab, lead, pluck or percussion, with autosynth.
---

# Write a patch

A patch is JSON: an `instrument` (a graph of modules) and a `performance` (notes, tempo, key). The server's tools are named below; the command in brackets does the same.

1. **List.** `list_modules` (`autosynth modules`, `autosynth presets`); with `kind` only the presets of that kind (`autosynth presets bass`). Read `describe` with `format` once (`autosynth format`), then `describe` each module you use (`autosynth modules ladder`): parameter names, ranges and units are there, do not guess them.
2. **Write.** Start from the closest preset or from a patch below, and change that. Give only what differs from the defaults.
3. **Check.** `check_patch` (`autosynth check patch.json`) until `issues` is empty. Each issue has the path of the field, the problem and what is allowed. Read `notices` too: they are not errors, but often mean the patch does not do what you meant.
4. **Render.** `render_patch` with a new file name each time (`autosynth render patch.json out.wav`). To try a setting, pass `set` instead of sending the patch again with an edit: `{"macro.Brightness": 0.7, "vca.level_db": -12}`.
5. **Read the measurements**, compare them with the last render, change one or two things, and go back to 3.
6. **Audit** when it is nearly done: `audit_patch` (`autosynth audit patch.json`). Repair each `fault` with its `path` and `hint`; keep a `warning` that is meant.

## Waves of your own

For a growl, a vowel or a hollow lead that no `bank` has, give a `wavetable` its own `frames`, 2 to 5 that differ clearly, and move `position` with an `lfo`, an `adsr` or the automation:

```json
"frames": [
  {"tilt_db": -6},
  {"tilt_db": -9, "partial": [2, 3, 7, 8, 9], "level_db": [-20, 6, 14, 16, 12]},
  {"points": [[0, 1], [0.3, 1], [0.3, -1], [1, -1]]}
]
```

`tilt_db` is every partial at a slope, -6 a saw; `level_db` raises or lowers single ones, and alone it is all that sounds; `points` draw a cycle. Loudness is made equal, so the levels set the colour only.

For more bite, bend it: an `osc` with a `sine` and a whole `ratio` in the `pm` of the `wavetable`, `pm_depth` 1 to 4, and an `lfo` or `adsr` on that depth. The same `lfo` on `position` and `pm_depth` makes one growl of both.

## Read the measurements

| Figure | What to do with it |
|---|---|
| `report.peak_before_guard_dbfs` | Over -3 the guard bends the peaks: lower `level_db` of the `amp` or `gain_db` |
| `measures.loudness_lufs` | Compare two renders at equal loudness, or the louder one seems better |
| `measures.bands_db` | Where the energy is: a bass lives in `sub` and `low`; a pad with much there covers a bass |
| `measures.brightness_hz`, `brightness_over_time_hz` | Whether the filter, and what moves it, does what you meant |
| `measures.level_over_time_db` | Envelope and tail; `null` is silence |
| `measures.stereo.mono_loss_db` | What is lost in mono; keep a bass near 0 |

They are figures, not a verdict: you cannot hear the sound, so say what you measured and let the user listen.

## Common mistakes

These pass the check; the first two give a notice:

- A parameter that a macro maps gets a value of its own. The macro wins; set `macro.Name`, or change the map's `min` and `max`.
- A macro that the performance automates is set. The automation wins; change its points, or take the lane out.
- The `adsr` is not connected. It shapes the level only through the `gain` input of an `amp`: `"inputs": {"in": "filt", "gain": "env"}`.
- `shared_nodes` without `out`: the effects are not heard. `out` names the last one.
- An effect on `voices` that should leave the sub or the strike dry. Give that part an output of its own, `"voice_buses": {"sub": "sub_vca"}`, take it out of `voice_out`, and add `voices.sub` after the effect: `"inputs": {"in": ["room", "voices.sub"]}` of a shared `amp`.
- A bus without an envelope. It ends every voice 5 ms after its note, the other outputs too; put an `amp` with an `adsr` before it.
- `bar` or `beat` counted from 1. Both start at 0, so the phrase comes late, and is refused only when it runs past the end.
- Chords at a `level_db` that suits one note. Voices add up; start near -18 for chords and -9 for a mono line.

These are refused:

- `amount` of a route in Hz. For a parameter with `modulate_in: octaves` it is octaves, -12 to 12.
- `slide` in `poly` without a `string`. A slid note goes on in the voice of the last note on its string.
- `degree` without `key` in the performance, or `degree` and `note` together. `note` is a name such as `F#2`, not a number.
- An effect of scope `shared` among `voice_nodes`, or a shared node that reads a voice node. The first effect reads `voices`, or a bus as `voices.<name>`.
- An `osc` or `noise` as the source of a `modulation`, except on a parameter with `audio_rate: true` (the `cutoff_hz` of a filter in `voice_nodes`). Elsewhere use `lfo`, `adsr`, `points` or `note.*`.

## Complete patches

- [Acid bass](patches/acid_bass.json): mono, glide by `slide`, an envelope and accents on a `ladder`
- [Pad](patches/pad.json): slow chords, unison, a filter that an `lfo` moves, reverb
- [Techno stab](patches/techno_stab.json): a short minor seventh chord, a filter sweep, an echo
