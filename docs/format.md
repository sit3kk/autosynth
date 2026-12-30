# A patch

`{"instrument": ..., "performance": ...}`. The instrument is a timbre and holds no notes, tempo or key; the performance plays it. A field that is left out takes its default. An unknown field is refused.

The catalog lists every module with its ports, parameters, ranges and defaults: `autosynth modules` and `autosynth modules ID` on the command line, `list_modules` and `describe` over MCP.

A path names one setting, in an error, in `set` (MCP) and in `--set` (command line): `node.param`, `macro.Name`, `voice.field`, or a field of the performance such as `bpm` or `notes[0].degree`.

## instrument
- `voice_nodes`: the modules of one voice, `{"id", "type", "inputs", "params"}`. `id` is your own name; `type` a module of the catalog; `params` only what differs from the defaults. `inputs` maps a port to a node id, to `{"from": id, "gain_db": -6}`, or to a list of these, which is summed. No rings: feedback lives inside modules.
- `partials` of an `additive`: up to 128 of `{"ratio", "level_db", "attack_ms", "decay_s", "slow_s", "slow_db"}`; only `ratio` is needed. With `attack_ms` (0 to 10000) it rises in a straight line to `level_db` and falls from there, so high partials can come in after low ones, as in a blown note. The attack ends with a block of 32 samples, so one under 1 ms is not exact; in a mono voice a partial that is louder than the new note has it goes down in 5 ms. With `slow_s` and `slow_db`, always both, a part of it rings on: at the start the slow part is `slow_db` under the whole partial, which starts at `level_db`, and the rest falls in `decay_s`. So `"decay_s": 2, "slow_s": 9, "slow_db": -21` falls fast by some 20 dB, then slowly. 100 s is without end, as it is for `decay_s`. With over 64 partials, a slow part or `tables`, a partial above the band or under -100 dB costs nothing. Take `additive` for partials that are placed, move and fade one by one, `resonator` for a body that is struck or driven by another node, `wavetable` for drawn harmonic waves and a move between them.
- `tables` of an `additive`, in place of `partials`: up to 128 lists of partials, each for a `key` and a `velocity` (0 to 1; 1 when left out), for an instrument whose tone changes over the keyboard. A list is written in columns, which is about 40% of the size of objects: `{"key": "C4", "velocity": 0.6, "level_db": [-3, -9, -14], "ratio": [1, 2.001, 3.004], "attack_ms": [20, 35, 60], "decay_s": [6, 4, 3], "slow_s": [14, 10, 8], "slow_db": [-20, -21, -19]}`. Only `key` and `level_db` are needed; `ratio` is 1, 2, 3 and on when left out. The other columns are as long as `level_db` and in every table or in none; the number of partials may differ.
  Each note takes its own list as it starts: along the velocity within the key below and the key above, then between the two, levels in dB, attacks in ms, decays and ratios as their logarithms, partial 1 with partial 1. Beyond the ends the last list holds. So nothing sounds twice or beats, and partial `n` has to be the same one in every table; what a list lacks is at -96 dB there. `tilt_db`, `inharmonicity` and the rest work on top. When the lists carry the loudness of the velocity, set the `velocity` of the `amp` after it to 0. 90 lists of 60 partials with every column take about 110 to 170 KB; a message over MCP holds 512 KB.
- `inharmonicity` of an `additive`: the stiffness of a string, B, which puts partial n at n × sqrt((1 + B n²) / (1 + B)) times the pitch; n is its `ratio`. It is read at the start of each note, a tied one too. As the catalog says `modulate_in: octaves`, a route from `note.key` with an `amount` of 1.5 multiplies B by 2.8 for each octave up from C4: `"inharmonicity": 0.0003` is then 0.0001 at C3 and 0.007 at C7.
- `frames` of a `wavetable` or `grains`, in place of `bank`: up to 32 waves of your own for `position` to move through. A frame needs one of these, and they work together:
  - `level_db`: levels of partials 1, 2, 3 and on, -96 to 48, up to 256 of them; -96 is silent. With `partial`, a list as long, they are the levels of those partials instead, 1 to 512
  - `tilt_db`: every partial, falling by so many dB an octave, -24 to 0; -6 is a saw
  - `points`: one cycle in straight lines, up to 256 of `[place, value]`, place 0 to 1 and value -1 to 1; two points at one place are a jump, and the last joins the first of the next cycle

  Without `tilt_db` and `points` only the partials listed sound; with one of them all do, and `level_db` is added to those it lists. A saw with holes is `{"tilt_db": -6, "partial": [3, 7], "level_db": [-96, -96]}`, a square `{"points": [[0, 1], [0.5, 1], [0.5, -1], [1, -1]]}`, a hollow tone `{"partial": [1, 3, 5], "level_db": [0, -6, -14]}`. A vowel is a steep tilt with the partials near its formants raised; as partials move with the pitch, that fits the keys near one note, and a `formant` after it fits all. Levels count within a frame only: all frames are made as loud as each other, reckoned for A3; one that has most of its power in partials over 90 comes out quieter there. A partial above half the sample rate is left out, so a frame with none but high ones is silent on high notes. The frames are equally far apart, or each has a `position`, 0 to 1 and rising. Without `points` all partials start as sines, in one phase; a flat `tilt_db` then has high, narrow peaks on low notes.
- `morph` of a `wavetable`: `even` for a `position` that moves without a change of loudness or lost partials (not with a `unison`, whose copies beat); `blend` mixes the frames as they are. `even` starts all partials in one phase, so the shape of the wave and its peaks differ, and it makes up for how quiet low notes are heard, so their peaks are higher than with `blend`. A wave of your own `frames` that a `warp` bends is raised by 9.5 dB at most: the warp also sounds partials that the note has no room for. So a high note of a frame that has only high partials is quieter there. Without a warp too, `even` gets up to some 17 dB quieter around the notes where the strong partials of a frame pass half the sample rate, such as from C6 on for `{"partial": [1, 20], "level_db": [-20, 0]}`.
- `warp` of a `wavetable` with `warp_amount`, best from an `adsr` or an `lfo`: `sync` runs the wave up to 4 octaves faster and starts it again with each cycle, `squeeze` puts it in a part of the cycle and rests, `mirror` plays it there and back, `fold` drives it on by a rounded form of itself, up to 8 times its peak, folds what goes over and keeps the power of the wave. A warp changes the loudness: a full `squeeze` is much quieter, most on high notes, and `fold` louder, most on low ones. Each voice has its own warp and its copies share it.
- `pm` and `fm` of an `osc` or `wavetable`: inputs for an audio node of the voice that bends the phase, by `pm_depth` in radians, or the frequency, by `fm_depth`, for growls, metal and bells. An `osc` with a whole `ratio` keeps it in tune, noise roughens it, and an `adsr` or `lfo` on the depth moves the colour. A `wavetable` bends its frames, its warp and its copies together, almost without aliases while a `sine` does it; a saw or another bright wave leaves some on high notes, more the deeper it goes. A partial that is swept too high fades out for that time, so a deep sweep of a high note is darker and quieter, most with `sync`. It takes two to six times the time of a plain one.
- `voice_out`: the voice node whose audio is the voice.
- `voice_buses`: up to 4 more outputs of the voice, `{"sub": "sub_vca"}`: a name of your own and an audio node of `voice_nodes`. Shared nodes read the sum over the voices as `voices.sub`; `voices` is `voice_out` alone. So an effect on `voices` leaves the sub dry. Each is mono or stereo by itself. A voice sounds until all that are read are silent, so give each its envelope: if one has none, all are cut 5 ms after the note. A bus is heard only through a shared node.
- `shared_nodes`, `out`: the modules after the voices are summed (effects), which read that sum as `voices` (a bus as `voices.<name>`), and the one that is heard. Without them `out` is `voices`: the dry sound. A node that looks ahead (`limiter`) comes out late; paths beside it wait, automation and what follows it move along, and the file starts on time. A limiter that works on a bass under about 60 Hz distorts it a little: set its `lookahead_ms` to 10, or a longer `release_ms`. `multiband` turns the phase at each crossover, so a dry path beside it cancels there; blend with its `amount` instead.
  Take `room` for a place of a given size, from a booth to a hall, with its own first reflections on each side; `reverb` for a dense, slowly moving tail of a length you set. The size, the walls and the places of a `room` hold for the whole render; `predelay_ms`, `level_db` and `mix` move. The decay of a band comes from the size and its `absorb`: 0.161 × volume / (surface × -ln(1 - absorb)) seconds, at most 8; in a long or strongly absorbing room it is longer, up to several times. The rooms, delays and samples of a patch may hold 512 MB together; a higher rate and `oversample` take more, and over that it is refused.
- `voice`: `{"mode": "poly" | "mono", "polyphony": 8, "legato": false, "glide_ms": 0, "glide": "overlap" | "always" | "slide"}`. In `mono`, a note that begins while the last is held overlaps it; `legato` then keeps the envelopes running. The `fade_in_ms` of an `lfo` runs once from the first note after a silence; with `fade_from: note` every note starts it again, for a vibrato that comes in late on each.
- `modulation`: `[{"from", "to": "node.param", "amount", "via"}]`. `from` is a control node (`adsr`, `points`, `lfo`) or `note.velocity`, `note.accent`, `note.key`, `note.random`, `note.gate`. `amount` is what a source at 1 adds: octaves where the catalog says `modulate_in: octaves`, else the parameter's own unit. `via` is a second control that scales the route. Several routes on one parameter add up.
  Audio of the voice, such as an `osc` or `noise`, can be `from` where the catalog says `audio_rate`: the `cutoff_hz` of `filter`, `ladder`, `svf` and `sallen_key` in `voice_nodes`. It is read at every sample, so it adds sidebands; an `osc` that follows the note keeps them in tune with it. The source is mono, `via` is still a control, and a filter cannot move itself. A deep sweep of high notes aliases at the default `oversample` of 2; 4 lowers that. A slow source louder than ±1 can cut the ring of a very resonant filter after the last `amp`.
- `macros`: `[{"name", "help", "default", "maps": [{"to": "node.param", "min", "max", "curve"}]}]`: one knob from 0 to 1 over several parameters. `max` below `min` turns a parameter the other way; `curve` is a power. A macro sets its parameters: a value of their own is not heard.
- `tail`: `ring` (over the seam of a loop; faded at the end of a one-shot) or `cut`. `guard`: `soft` (bends peaks above -3 dBFS to stay under -1) or `off`, for a `limiter` with its ceiling over -3. `oversample`: 1, 2 or 4 for everything; `drive`, `ladder`, `svf`, `sallen_key`, `osc` with `sync_st`, `fm` or `clean`, and `wavetable` with `pm` or `fm`, oversample by themselves.

The catalog says how a parameter `moves`: `always`; `per_note`, where automation and modulation are read when a voice starts; or `fixed`, where only a macro can set it, for the whole render.

At most 24 `voice_nodes`, 16 `shared_nodes`, 8 sources on a port, 64 routes, 16 macros with 12 maps each, 1024 notes, 32 automation lanes of 512 points.

A value is made in this order: the parameter, or its macro; automation in its place; plus modulation; held to the parameter's range. A setting that is written and replaced, such as a macro that the performance automates, gives a notice that names what replaces it; so does one that needs an input that is not connected, such as `pm_depth` without `pm`.

## performance
- `bars` (of 4 beats, up to 64) or `beats` (up to 256), at most 120 s; `bpm` (40 to 300); `key` `{"root": "A", "mode": "minor"}`, needed by `degree`: a root with `#` or `b` if need be, and `major`, `minor`, `dorian`, `phrygian`, `lydian`, `mixolydian` or `locrian`; `seed`; `gain_db` (-60 to 0). `bars` makes a loop and `beats` a one-shot, unless `loop` says otherwise.
- `notes`: `[{"bar", "beat", "length_beats", "degree" and "octave" | "note", "velocity", "accent", "slide", "string", "bend"}]`. `bar` and `beat` count from 0, `beat` may be a fraction. `degree` (1 to 21) counts up the scale of the `key` from the root: 8 is the root an octave above. `octave` (-1 to 8, 3 if left out) is that of the root under `degree` 1: in A minor with `octave` 1, `degree` 1 is A1, 3 is C2 and 8 is A2. `note` is a name such as `F#2`; `C4` is middle C, `A4` is 440 Hz. `velocity` 0 to 1; `accent` 0 to 1 or true is a second control, for `note.accent`; `slide` glides into the note in `mono`, and in `poly` on a `string`.
- `string` (1 to 32, in `poly`): a string sounds one note at a time. A note on it stops the one before in 4 ms; other strings and notes without a `string` ring on. With `slide` the note is tied to the one before instead: the string is held until it and goes on at the new pitch, at once or in `voice.glide_ms`. If the voice on the string has ended, it starts as any note; `pluck` also strikes a string that has fallen 60 dB under the new note.
- `bend`: `[{"beat", "value", "curve"}]`, the pitch of this note in semitones (-24 to 24) against its own, on any source that follows the note. `beat` counts from the start of the note; the last value holds. The curves are those of `automation`.
- `macros`: `{"Brightness": 0.7}`: the position of each, in place of its default.
- `automation`: `[{"target": "macro.Brightness" | "node.param", "points": [{"beat", "value", "curve"}], "smooth_ms": 5}]`. `beat` counts from the start of the performance. `curve` is the way to the next point: `linear`, `ease_in`, `ease_out`, `smooth`, `hold`. `smooth_ms: 0` keeps a jump sharp.
- `triggers`: beats at which a `duck` with `on: triggers` dips, such as the kicks of another part.

## A plucked string
On `pluck`, with the note fields above:

- Bend: `"bend": [{"beat": 0, "value": 0}, {"beat": 0.5, "value": 2}]`. The string rings on without a new attack.
- Vibrato: an `lfo` to `bend_st`; `via` `note.accent` sets its depth for each note.
- Hammer-on and pull-off: `slide` on the same `string`, and `hammer` for how hard the finger strikes, against a pick. At 0 only the pitch moves, unless the string has died away.
- Slide: the same, with a `bend` that starts at the old pitch, such as from -2 to 0, or with `voice.glide_ms` for all of them.
- Palm mute: `mute`, from 0, open, to 1, dead. One note alone is muted by a route from `note.accent`, a passage by automation. The strings ring shorter as `mute` rises, the high partials most.
- A finger that lifts: a `mute` of 0.7 and a route from `note.gate` to it with an `amount` of -0.7, so the hand comes down when the note ends.
- Pick or finger: `hardness` and `pick`; for the noise of either, a `noise` with a short `adsr` beside the string.

## Samples
A `sampler` plays recordings. A patch only names them: whoever renders gives the folder, `--samples DIR` for `check`, `audit`, `render`, `variants` and `mcp`. An MCP client cannot set it: it is given where the server is started. A name is one file of that folder, never a path. Mono or stereo WAV of 16, 24 or 32-bit integers or 32-bit floats, 8 to 192 kHz, up to 12 million frames; 256 MB for a patch, at 4 bytes a sample.

```json
{
  "instrument": {
    "voice": {"mode": "poly", "polyphony": 8},
    "voice_nodes": [
      {"id": "keys", "type": "sampler", "params": {"zones": [
        {"sample": "C3 soft.wav", "root": "C3", "keys": ["C1", "F3"], "velocity": [0, 0.6]},
        {"sample": "C3 hard.wav", "root": "C3", "keys": ["C1", "F3"], "velocity": [0.6, 1]},
        {"sample": "C4.wav", "root": "C4", "keys": ["F#3", "C7"], "tune_cents": -4, "level_db": -2,
         "loop": {"start": 48000, "end": 96000, "crossfade": 4800}}
      ]}},
      {"id": "env", "type": "adsr", "params": {"attack_ms": 1, "sustain": 1, "release_ms": 300}},
      {"id": "vca", "type": "amp", "inputs": {"in": "keys", "gain": "env"}, "params": {"level_db": -6}}
    ],
    "voice_out": "vca"
  },
  "performance": {"bars": 1, "bpm": 100, "notes": [
    {"bar": 0, "beat": 0, "length_beats": 1, "note": "C3", "velocity": 0.5},
    {"bar": 0, "beat": 1, "length_beats": 1, "note": "E3", "velocity": 0.9},
    {"bar": 0, "beat": 2, "length_beats": 2, "note": "G4"}
  ]}
}
```

- A zone needs only `sample`. `root` is the key that plays it as it was recorded (`C4`). `keys` is the lowest and the highest key, `velocity` above the first number and up to the second; left out, every note plays it.
- A note plays one zone. When several take it, `repeat` chooses: `round` takes them in turn, counted for each key from the start of the performance, `random` goes by `note.random`. Layers that sound together are two `sampler` nodes. A note that no zone takes is silent and gives a notice.
- Drums: a zone for each key, `keys` and `root` the same, and `voice_out` the sampler itself: a hit plays to its end, at most 30 s after the note. Behind an `amp` with an `adsr` it is held and released.
- `loop` counts frames of the file, `end` is the frame after the last; `crossfade` frames before `end` fade into those before `start`. It goes on through the release, so it needs an `amp` with an `adsr`.
- Velocity only chooses the zone: for loudness, route it to the `amp`. The key chooses once, at the attack: a bend, a glide or a tied note moves the pitch of the recording that plays.
- A recording starts as it was cut, so its attack stays; a start inside it (`start_ms`) fades in over 1 ms. A loud last frame fades out over 2 ms. Loop points inside the file are not read.

## Locks
For the command line and the library; the MCP server makes no variants. `autosynth variants PATCH DIR --vary WHAT --lock WHAT` keeps what it locks: a path (`filt.cutoff_hz`, `macro.Decay`, `notes[0].degree`, `voice.glide_ms`, `bpm`), all of a node (`filt.*`), or a group:

- `notes`: the notes, the key, the length and `loop`. `rhythm`: the length, `loop`, the tempo, and where notes start, how long they are held, which slide, and their strings.
- `envelopes`: every `adsr` and `points` of `voice_nodes`. `macros`: where they stand. `automation`: all lanes.

A lock holds a setting by whatever way it would be set: its own path, a macro that maps it, automation of it or of that macro, the key for a note written as a `degree`, or a parameter used in its place (`every` for `rate_hz`). A lock on a field of `voice` holds `voice.mode` too, as most of them are heard in one mode only. Modulation is not held, as it belongs to its source: to keep the sweep that `fenv` adds to `filt.cutoff_hz`, lock `fenv.*` too. A lock on a `duck`, or on its `on`, holds `triggers` when `on` is `triggers`.

`x.*` is all of `x`: a node, `voice`, `key`, `notes`, `notes[0]` or `automation`. A lock that names nothing in the patch is refused.

`--vary macro.Decay` with a lock on something that `Decay` maps is refused, and the message names both: leaving out what was asked for by name would hide it. `macro.*`, the default, and `node.*` ask for whatever is free, so they leave such macros and parameters out. All of a macro is left out, not only its map to the locked parameter, because a macro has one position for all its maps.

## An example
```json
{
  "instrument": {
    "voice": {"mode": "mono", "legato": true, "glide_ms": 60},
    "voice_nodes": [
      {"id": "osc", "type": "osc", "params": {"wave": "saw"}},
      {"id": "env", "type": "adsr", "params": {"decay_ms": 180, "sustain": 0.3}},
      {"id": "filt", "type": "ladder", "inputs": {"in": "osc"}, "params": {"resonance": 0.4}},
      {"id": "vca", "type": "amp", "inputs": {"in": "filt", "gain": "env"}, "params": {"level_db": -9}}
    ],
    "voice_out": "vca",
    "modulation": [{"from": "env", "to": "filt.cutoff_hz", "amount": 2.5}],
    "macros": [{"name": "Brightness", "default": 0.4, "maps": [{"to": "filt.cutoff_hz", "min": 80, "max": 2000}]}]
  },
  "performance": {
    "bars": 2, "bpm": 132, "key": {"root": "F", "mode": "minor"},
    "notes": [
      {"bar": 0, "beat": 0.5, "length_beats": 0.4, "degree": 1, "octave": 1},
      {"bar": 0, "beat": 2.5, "length_beats": 0.75, "degree": 5, "octave": 1, "velocity": 0.8},
      {"bar": 1, "beat": 3, "length_beats": 1, "degree": 8, "octave": 1, "slide": true}
    ],
    "automation": [{"target": "macro.Brightness", "points": [{"beat": 0, "value": 0.2}, {"beat": 8, "value": 0.8}]}]
  }
}
```
