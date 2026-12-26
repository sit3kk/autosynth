# Changelog

## Unreleased

- The memory of a `delay` is counted: `check` tells it, and a patch whose modules would hold over 512 MB is refused
- A patch with over twice the nodes, routes, buses or macros allowed is refused at once, without a look at the rest
- The presets lie in a folder for each kind, with an index in `presets/README.md`; `autosynth presets KIND`, and `kind` in `list_modules`, list one kind
- Library, breaking: `Preset` has a field `kind`, so code that builds one has to give it. New are `presets::KINDS` and `presets::of_kind`; `PRESETS` is in the order of the kinds
- 41 presets more, 96 in all: basses, leads, keys, bells, guitar, harp, chords, pads, drums and effects
- Faults in 14 presets are repaired: equal notes of `sinking_chord` and `dub_stab` are now nearly equally loud, `skin_percussion` and `dub_stab` are louder, soft notes of `kalimba`, `steel_guitar` and `string_pluck` less quiet; the scales of `Box` in `kalimba`, `Knock` in `rotor_organ` and `Thick` in `lead` changed, so a saved position of these three macros sounds different now
- `pluck` has `evenness`: at 1 equal notes come out nearly equally loud, with the average loudness and tone of before; at 0, the default, every patch sounds as it did
- `variants` with a `vary` that covers a whole `pluck`, such as `string.*`, varies `evenness` too, so the same seed gives other values than in 0.1.0; name the parameters to leave it out
- Library: `ModuleDef` has a field `strike`, what every note costs beside the samples

## 0.1.0

First release.

- 33 modules and 55 presets for sounds written as JSON patches
- A Rust library and a command line that check, audit, render, measure and vary a patch
- An MCP server with the same checks and renders, and a plugin for Claude Code
- A page that renders presets and patches in the browser
