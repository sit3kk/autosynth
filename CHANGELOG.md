# Changelog

## Unreleased

- First version: 22 modules, 17 presets, variants, measures and a command line.
- Fixed unison balance, filter resonance above 0.89, early releases, reverb predelay in stereo, chorus and wavetable levels, DC from `drive.bias`, and filters cut off while they ring. Patches that use them sound different.
- `drive` aliases far less: over 80 dB under a 7 kHz note at 24 dB, at a sample rate of 44.1 kHz or more. Hard folds of high notes get quieter, as the partials that came back as aliases are gone. It costs more.
- `ladder` saturates in every stage, has a `circuit` (`transistor` or `diode`), sings in tune up to 10 kHz and aliases far less. Hard drive no longer makes it much quieter: most sounds get louder, by up to 14 dB at 36 dB with the cutoff far above the note. It sounds different and costs more. `Grit` of `acid` and `pulse_bass` stays under the guard.
- `drive` has three new shapes, `tube`, `diode` and `tape`, and `tone_db`, which tilts the distorted part round 1 kHz.
- New filters: `svf`, which saturates and keeps its lows, and `comb`, a tuned echo that rings like a string or a tube.
- A setting that something else replaces, such as a macro that the performance automates, gives a notice; `variants` prints notices too. So does a `pm_depth` or `clean` of an `osc` without a `pm` input, and an `fm_depth` without `fm`. `check` leaves out defaults that are not heard.
- Locks of `variants` hold against macros, automation and the key too: `--lock envelopes` refuses a macro that sets a decay, and `macro.*` leaves it out. A lock that names nothing, such as `fenv.decay` for `fenv.decay_ms`, is refused. A lock on `voice.glide_ms`, or another field of `voice`, holds `voice.mode` too.
- The `edge_ms` of an `lfo` whose `rate_hz` is automated or modulated follows the rate that is played, not the node's own. Such an `lfo` with a `saw_up`, `saw_down`, `square` or `sample_hold` shape can sound different.
- `autosynth mcp`: an MCP server with tools to list, describe, check and render, and a plugin with a skill on writing patches.
- `osc` has hard sync (`sync_st`), linear FM through zero (`fm`, `fm_depth`) and `clean`, which takes the aliases out of phase modulation: at 440 Hz with a `pm_depth` of 4, from 43 to over 90 dB under the note for a saw. All are off by default and cost more.
- `reverb` is new inside: a dense tail that wavers slowly, a `character` (`hall`, `room` or `plate`), `treble` and `bass` for the decay of the highs and the lows, and `motion`. The old parameters mean what they did. Every patch that uses it sounds different, and it costs about four times as much. What comes out of the room is louder, most with long decays and small sizes: for steady noise by 3 dB at the defaults and 9 dB with a `size` of 0.2 and a `decay_s` of 12.
- `voice_buses`: up to 4 more outputs of a voice, read by shared nodes as `voices.<name>`, to keep a sub or a dry strike apart from the effects.
- `limiter`: turns peaks down before they come and holds every sample under a ceiling. Between the samples, at 48 kHz, a tone passes it by up to 0.4 dB, white noise by up to 1.2 (2 at `oversample` 1). Its delay is taken out of the file, with paths beside it and what follows it kept in step. A module of your own says how late it is with `ModuleDef::latency`.
- `lfo` has `fade_from`: with `note`, every note of a `mono` line starts `fade_in_ms` again, tied and slid ones too, so a vibrato comes in late on each. The default, `voice`, is as before. A `fade_from` that makes no difference gives a notice. A module of your own reads the start of any note from `NoteNow::starts`.
- 10 new presets: `singing_bass`, `reopening_pluck`, `heavy_pluck`, `waking_keys`, `melting_bell`, `breathing_pad`, `rotor_organ`, `sinking_chord`, `filterless_acid` and `vowel_lead`.
