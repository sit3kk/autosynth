# Changelog

## Unreleased

- 39 presets more, 154 in all: guitars and basses, strings, brass, organs, bells, a didgeridoo and analogue synths, in `presets/README.md`
- 34 presets reworked, such as `grand_piano`, `nylon_guitar`, `bowed_cello`, `opening_choir` and `hand_claps`. Names, macros and macro defaults stay, and eight have a macro more, so a project that uses one sounds different
- Web: the prompt that changes the current sound refuses 39 large presets, such as `harp` and `electric_piano`, because it would exceed 40 kB
- `CREDITS.md` credits authors of recordings that presets were fitted to
- `wavetable` and `grains` nodes with equal `frames` and `morph` share their waves, which takes less memory and sounds the same
- `additive`: `attack_ms` for each partial, in `partials` and `tables`, so the overtones of a blown or bowed note can come in after its pitch
- Library, breaking: `Partial` and `PartialTable` have a field `attack_ms`; `Partial::at` makes one without it
- Hosted MCP uses a one-button OAuth connection without an account. Each connection has its own check, audit and render limits. Audio links remain public until expiry.

- The optional MCP Worker serves expiring WAV and MP3 links with shared work, file, byte and download limits. It checks effect buffers before rendering and before each audit probe.
- Web: the header and browser tab use the mint play symbol shared with autodeck
- The MCP tab shows how to connect Claude or ChatGPT to autosynth and copy the server URL
- Web: the selected preset stays visible when a longer description moves keyboard focus down or a collapsed list opens as a sidebar
- Docs: follow the Acid preset from the browser to the command line and see how to save a preset or share a patch
- Web: the player and presets share the screen on desktop, Presets folds below the player on phones, and the controls and waveforms follow the autodeck.studio design
- Web: editing clears the save confirmation, New synth keeps focused fields visible and Example reports the position of the focused waveform as it plays
- Live playback skips finished polyphonic voices and reuses controls while notes and knobs stand still. Filters, drive and limiting do less work at the same settings.
- Plugin: play the factory presets and automate their macros in VST3 and CLAP hosts (prototype)
- The plugin resets in place with `Live::reset`, waits for preset changes during offline renders, applies knobs before replaying held keys and fades out voices and effects on CC120
- Plugin: install test builds for macOS arm64, Windows x64 and Linux x86-64, choose programs by name and keep playing if a program fails to load
- CI: browser UI and documentation pull requests can skip native test matrices, plugin bundles and preset audits. Every push to `main` still runs the full suite.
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
- Presets: give `prowling_bass` a plucked string over a low sine, darken `winding_blip` and let the upper tones of `tubular_bell` fade sooner
- Presets: soften the top of `harp` and adjust the articulation of `chip_lead`
- Presets: replace the noise layer in `whistle_lead` with an adjustable octave, widen its Onset range and give `screech` detuned saws and hard clipping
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
