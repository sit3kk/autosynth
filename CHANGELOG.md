# Changelog

## Unreleased

- Plugin: edit modules, open JSON and adjust live controls in the instrument window on Apple silicon Macs
- Web and plugin: download a VST3 preset from Synth and keep its JSON in the host project
- Plugin: follow host BPM for beat delays, ducking, LFOs and point envelopes without retriggering notes
- Plugin: bend pitch by two semitones either way and use the modulation wheel to raise the first macro
- Live playback skips finished polyphonic voices and reuses controls while notes and knobs stand still. Filters, drive and limiting do less work at the same settings.
- Plugin: play the factory presets and automate their macros in VST3 and CLAP hosts (prototype)
- The plugin resets in place with `Live::reset`, waits for preset changes during offline renders, applies knobs before replaying held keys and fades out voices and effects on CC120
- Plugin: install test builds for macOS arm64, Windows x64 and Linux x86-64, choose programs by name and keep playing if a program fails to load
- Library: `Live` plays notes and macros into stereo buffers with prepared voices, custom waves, mono key priority and bounded room transforms (prototype)
- Live input keeps the attack and release of short mono retriggers, fades stolen voices from their current level and refuses modules that cannot restart
- Web: **New synth** asks what it plays, how it sounds, what each note does and which effects to add, lets you listen, and opens the result with a knob for each
- Web: Synth protects drafts, custom effects and numbers in progress, labels the last playable render, and keeps playback and status beside the name
- Web: Save keeps sounds in the browser under My sounds, Undo takes back a change at a time, and Play is beside the waveform
- Web: the JSON of the sound is always on the page, below the sliders and modules. The controls change it, and what you type or paste there changes the sound. **Copy** takes it all
- Web: use Prompt template to copy a sound request into any AI chat, then **Paste** opens and plays the reply
- Web: try the main knobs first, follow the sound through the modules and open More settings for the remaining controls
- Web: choose and edit presets in Synth and see what modulates each setting. In Example, play a track and turn any of its sounds off
- Web: on a touch screen the sound that was touched last no longer looks chosen as well
- Web: build a preset from a simple synth or another patch, edit module settings and macro ranges, open and save JSON files
- Web: the page has an icon
- Web: a sound that an iPhone left standing still starts again, or stops so that the next press plays it
- The preset builder warns before losing unsaved changes and offers to restore a local draft when the page opens
- `wavetable` and `grains`: `frames` gives them up to 32 waves of a patch's own, in place of a `bank`: by the levels of their partials, a tilt, points of a drawn cycle, or these together. They are band-limited and as loud as each other, as the banks are
- `wavetable`: inputs `pm` and `fm` with `pm_depth` and `fm_depth`, as on `osc`, for a bank or own frames, with `warp` and `unison`, and almost without aliases while a sine does it
- 4 presets more, 115 in all, on waves of their own: `gnashing_bass` and `babbling_bass`, whose waves are bent through `pm`, `hollow_lead` and `aurora`, a pad
- Library, breaking: `Holds` and `Setting` have a variant `Frames`; new are `Bank` and `patch::Frame`

## 0.2.0

- The memory of a `delay` is counted: `check` tells it, and a patch whose modules would hold over 512 MB is refused
- A patch with over twice the nodes, routes, buses or macros allowed is refused at once, without a look at the rest
- The presets lie in a folder for each kind, with an index in `presets/README.md`; `autosynth presets KIND`, and `kind` in `list_modules`, list one kind
- Library, breaking: `Preset` has a field `kind`, so code that builds one has to give it. New are `presets::KINDS` and `presets::of_kind`; `PRESETS` is in the order of the kinds
- `additive`: up to 128 partials; `slow_s` and `slow_db` give a partial a second, slower decay, and `inharmonicity` spreads the partials like those of a stiff string, by the key if a route says so
- `additive`: `tables` lists the partials for up to 128 keys and velocities, and a note takes what lies between them, partial by partial
- `autosynth variants` proposes other variants of a patch with an `additive` for the same seed when `inharmonicity` or `count` may vary
- Library, breaking: `Holds` and `Setting` have a variant `Tables`; new is `PartialTable`
- Library, breaking: `Partial` has the fields `slow_s` and `slow_db`; `Partial::at` makes one without them
- 56 presets more, 111 in all: basses, leads, keys, bells, guitars, strings, chords, pads, drums and effects. Among them are `grand_piano`, a concert grand with its own overtones for every key and touch, `bowed_cello`, `clean_guitar`, `bouzouki` and eight sounds for techno and slow, dark electronic music
- Faults in 14 presets are repaired: equal notes of `sinking_chord` and `dub_stab` are now nearly equally loud, `skin_percussion` and `dub_stab` are louder, soft notes of `kalimba`, `steel_guitar` and `string_pluck` less quiet; `acid`, `pulse_bass`, `waking_keys` and `melting_bell` end in a limiter, and `churning_bass` has a higher low cut on its upper layer. The scales of `Box` in `kalimba`, `Knock` in `rotor_organ`, `Thick` in `lead`, `Beads` in `shaker` and `Grit` in `acid` and `pulse_bass` changed, so a saved position of these macros sounds different now
- A route from `note.key`, `note.velocity`, `note.accent`, `note.random` or `note.gate` is counted, and rendered, as one that holds still between the changes of the note: such a patch renders faster, and `audit` leaves out fewer of its probes as too heavy
- Library: new are `Track::varies`, for a module that reads a number once a block while it holds still, and `Reach::moves`, for its cost

## 0.1.0

First release.

- 33 modules and 55 presets for sounds written as JSON patches
- A Rust library and a command line that check, audit, render, measure and vary a patch
- An MCP server with the same checks and renders, and a plugin for Claude Code
- A page that renders presets and patches in the browser
