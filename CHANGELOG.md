# Changelog

## Unreleased

- The memory of a `delay` is counted: `check` tells it, and a patch whose modules would hold over 512 MB is refused
- A patch with over twice the nodes, routes, buses or macros allowed is refused at once, without a look at the rest
- The presets lie in a folder for each kind, with an index in `presets/README.md`; `autosynth presets KIND`, and `kind` in `list_modules`, list one kind
- Library, breaking: `Preset` has a field `kind`, so code that builds one has to give it. New are `presets::KINDS` and `presets::of_kind`; `PRESETS` is in the order of the kinds
- `additive`: up to 128 partials; `slow_s` and `slow_db` give a partial a second, slower decay, and `inharmonicity` spreads the partials like those of a stiff string, by the key if a route says so
- `additive`: `tables` lists the partials for up to 128 keys and velocities, and a note takes what lies between them, partial by partial
- `autosynth variants` proposes other variants of a patch with an `additive` for the same seed when `inharmonicity` or `count` may vary
- Library, breaking: `Holds` and `Setting` have a variant `Tables`; new is `PartialTable`
- Library, breaking: `Partial` has the fields `slow_s` and `slow_db`; `Partial::at` makes one without them
- 41 presets more, 96 in all: basses, leads, keys, bells, guitar, harp, chords, pads, drums and effects
- Faults in 14 presets are repaired: equal notes of `sinking_chord` and `dub_stab` are now nearly equally loud, `skin_percussion` and `dub_stab` are louder, soft notes of `kalimba`, `steel_guitar` and `string_pluck` less quiet; the scales of `Box` in `kalimba`, `Knock` in `rotor_organ` and `Thick` in `lead` changed, so a saved position of these three macros sounds different now
- A route from `note.key`, `note.velocity`, `note.accent`, `note.random` or `note.gate` is counted, and rendered, as one that holds still between the changes of the note: such a patch renders faster, and `audit` leaves out fewer of its probes as too heavy
- Library: new are `Track::varies`, for a module that reads a number once a block while it holds still, and `Reach::moves`, for its cost
- 4 presets more, 100 in all: a bowed cello, a clean electric guitar and two short chords
- 2 presets more, 102 in all: `grand_piano`, a concert grand with its own overtones for every key and touch, and `gulping_lead`
- 1 preset more, 103 in all: `bouzouki`, pairs of steel strings under a hard plectrum
- 8 presets more, 111 in all, for techno and slow, dark electronic music: `heaving_bass`, `smouldering_bass`, `faded_lead`, `winding_blip`, `tunnel_pulse`, `clashing_stab`, `rising_skyline` and `looming_drone`

## 0.1.0

First release.

- 33 modules and 55 presets for sounds written as JSON patches
- A Rust library and a command line that check, audit, render, measure and vary a patch
- An MCP server with the same checks and renders, and a plugin for Claude Code
- A page that renders presets and patches in the browser
