# Audit

`autosynth audit PATCH`, or `audit_patch` of the MCP server, plays a patch or a preset in short probes and lists what is likely wrong with the sound. The command fails when there is a fault.

```json
{"level": "fault", "kind": "click_end", "path": "env.release_ms", "at": ["note E2", "a repeated note"],
 "value": -38.2, "limit": -45.0, "unit": "dB against the peak", "hint": "a longer release: 5 ms or more, 20 for a low note"}
```

A `fault` is hardly ever meant. A `warning` can be: leave it when it is. `path` is the setting to look at first, `at` the probes that show it, the worst first; `value` is from the worst.

## Probes

At 48 kHz unless said:

- the example, up to 20 s of it
- one note at a time: the lowest and highest of the example, two between, and an octave beyond both ends
- for a `poly` voice, the largest chord of the example at full velocity, or four notes when it has less than four at once
- eight quick notes on one key
- a note and 6 s after it
- the most notes of the example that sound together, with their own velocities, or two overlapping notes for a `mono` voice: as they are, at 22.05 kHz, with each macro at 0 and at 1, and with all macros at 0 and at 1

In all but the example, macros stand still and other automation holds its middle value.

## Limits

| `kind` | Warning | Fault | Why there |
|---|---|---|---|
| `error` | | A probe fails | |
| `silent` | | Nothing at -70 LUFS or more | The gate of the loudness measure |
| `quiet` | Example under -32 LUFS; a note beyond the example, or a macro at an end, 20 LU under the rest | A note of the example 20 LU under the others, a repeated one 20 dB under the first | The quietest preset is at -28.7 LUFS; 20 LU down is a quarter as loud |
| `guard` | Peaks bent by 0.5 dB | By 1 dB; over 0 dBFS with `guard` off | 1.1 dB is a peak that would have clipped: 5 % distortion on a sine. 0.5 dB is 2 % |
| `pitch` | One layer, one note, or a whole number of semitones off | The whole sound more than 15 cents off | The most in a preset that is in tune is 11 |
| `click_start` | A burst over 2 kHz in the first 3 ms, over -30 dB against the peak and 12 dB over what follows | | A strike looks the same |
| `click_end` | | A burst over 2 kHz within 8 ms of the release, over -45 dB and 6 dB over what was before | No preset is over it; a release of 1 ms on a sine is |
| `mono` | 4 dB lost | 6 dB | Sides with nothing in common lose 3 dB |
| `dc` | | -30 dBFS | Takes 0.3 dB of headroom; single notes of low presets measure up to -38 |
| `endless` | A voice over 30 s after its note, where it is cut | An output of the voice that nothing ends; a tail over -60 dBFS that falls less than 3 dB in 2 s | |
| `dead_macro` | | Its ends differ by less than -40 dB | 1 % of the sound |
| `rate` | | 2 dB between the rates, under 8 kHz | Presets but one stay within 1.7 dB |

The chord at full velocity, and notes beyond the example, give warnings only. A macro is named for what it makes worse than the sound at rest.

## Pitch

It takes the partials of each single note, up to the tenth, and looks for one shift that puts them on harmonics. The shift has to be the same on two thirds of the notes. `tuning` says `not_tonal` when there is none, as for drums, bells, noise and wide detune, and then no pitch is judged. Partials a whole number of semitones off count as an interval, so a sound a fifth off can pass. A layer that is off is missed when the filter or the drive mixes it with the rest, or when it lies within a few Hz of the rest, as a low sub does.
