# Audit

`autosynth audit PATCH`, or `audit_patch` of the MCP server, plays a patch or a preset in short probes and lists what is likely wrong with the sound. The command exits with 0 when there is no fault, 2 when there is one, 3 when none was found but probes were left out, and 1 when the patch is refused. For a preset give its name; `autosynth presets NAME` prints it as a patch, while its file in `presets/` holds an `example` in place of `performance` and is refused.

```json
{"level": "fault", "kind": "click_end", "path": "env.release_ms", "at": ["note E2", "a repeated note"],
 "value": -38.2, "limit": -45.0, "unit": "dB against the peak", "hint": "a longer release: 5 ms or more, 20 for a low note"}
```

A `fault` is hardly ever meant. A `warning` can be: leave it when it is. `path` is the setting to look at first, `at` the probes that show it, the worst first; `value` is from the worst.

## Probes

At 48 kHz unless said:

- the example, up to 20 s of it
- one note at a time: the lowest and highest of the example, two between, and an octave beyond both ends
- for a `poly` voice, the largest chord of the example at full velocity, or four notes when it has less than four at once; none when all its notes are on one `string`
- eight quick notes on one key
- a note and 6 s after it
- when the notes share a shift in pitch, or the example stays on one key: two notes of 4 s, 5 semitones over and 4 under the middle one
- the most notes of the example that sound together, with their own velocities, or two overlapping notes for a `mono` voice: as they are, at 22.05 kHz, with each macro at 0 and at 1, and with all macros at 0 and at 1

A `string` sounds one note at a time here too: each note ends at the next one on its string, or lasts up to it when that slides. No more notes are played at once than there are strings when every note has one.

In all but the example, macros stand still and other automation holds its middle value.

The probes together get 15 s of estimated work, and the example half of that. A patch that needs more is heard in part: the example is shortened, probes that do not fit are left out, and `skipped` lists them. A probe that would hold more memory than a render may is left out in the same way. What was left out is not judged, so `pass` is then `null` and not `true`, or `false` when there is a fault in the rest, and stderr says how many were left out. `tuning` is `not_judged` when one that tells the pitch is among them. A patch whose first second or so is over the half is refused, as is one that `check` refuses for its memory. The estimate is rough: the heaviest preset measured, `settling_metal`, took 14 s for 5.7 s of it.

## Limits

| `kind` | Warning | Fault | Why there |
|---|---|---|---|
| `error` | | A probe fails | |
| `silent` | | Nothing at -70 LUFS or more | The gate of the loudness measure |
| `quiet` | Example under -32 LUFS; a note beyond the example, or a macro at an end, 20 LU under the rest | A note of the example 20 LU under the others, a repeated one 20 dB under the first | The quietest preset is at -28.7 LUFS; 20 LU down is a quarter as loud |
| `guard` | Peaks bent by 0.5 dB | By 1 dB, or 6 dB where the example does not go; over 0 dBFS with `guard` off | 1.1 dB is a peak that would have clipped: 5 % distortion on a sine. 0.5 dB is 2 % |
| `pitch` | One layer, one note, or a whole number of semitones off | The whole sound more than 15 cents off | The most in a preset that is in tune is 11 |
| `click_start` | A burst over 2 kHz in the first 3 ms, over -30 dB against the peak and 12 dB over what follows | | A strike looks the same |
| `click_end` | | A burst over 2 kHz within 8 ms of the release, over -45 dB and 6 dB over what was before, and not there when the note is held on. `path` is the `release_s` of a source when a longer one takes it away | No preset is over it; a release of 1 ms on a sine is |
| `mono` | 4 dB lost | 6 dB | Sides with nothing in common lose 3 dB. An `ensemble` chorus at full `mix` can be over it on single notes |
| `dc` | | -30 dBFS | Takes 0.3 dB of headroom; single notes of low presets measure up to -38 |
| `endless` | A voice over 30 s after its note, where it is cut; a tail that takes over 12 s to fall under -60 dBFS | An output of the voice that nothing ends; a tail over -60 dBFS that falls less than 3 dB in 2 s | |
| `dead_macro` | | Its ends differ by less than -40 dB | 1 % of the sound |
| `rate` | 4.5 dB between the energies from 20 Hz to 8 kHz at the two rates | | White noise is 3.4 dB apart, as it fills what the rate holds; a plucked string is up to 5 |

The chord at full velocity, and notes beyond the example, give warnings only, as the example does not say that the sound is meant for them. The one exception is `guard`: over 6 dB is a fault there too, as that is bent hard and not just touched. For the chord it is so only when the example plays two notes or more at once; a drum or a lead is not played in chords. A macro is named for what it makes worse than the sound at rest.

## Pitch

It takes the partials of each single note, up to the tenth, and looks for one shift that puts them on harmonics. The shift has to be the same on two thirds of the notes. It also has to follow the key: a fixed pitch is off by the same on each octave of one key, so the shift must show again on the two long notes, which are no octaves away. It must hold through them too, so that a slow vibrato is not taken for it. `tuning` says `not_tonal` when there is none, as for drums, bells, noise, slow vibrato and wide detune, and then no pitch is judged. Partials a whole number of semitones off count as an interval, so a sound a fifth off can pass. A layer that is off is missed when the filter or the drive mixes it with the rest, or when it lies within a few Hz of the rest, as a low sub does.

## Not found

- A macro that puts the sound out of tune at its end: pitch is judged with the macros where they stand.
- An echo with much feedback whose filters wear it down within 12 s.
- A pitch that is off in a sound with a slow, deep vibrato.
- The pitch of a sound that dies away within about 0.3 s: a saw 40 cents off is found with a decay of 300 ms, and with one of 250 ms only in short notes.
- A release over 6 s that is under -60 dBFS by then.

## Found where nothing is wrong

- `pitch`: FM by a ratio just beside a whole number, such as 2.02 with a `pm_depth` of 3, whose partials beat round a pitch that is off the note.
- `quiet` for a repeated note: noise of some 20 clicks a second, where a short note can hold none.
- `mono`: an `ensemble` chorus, see the table.
