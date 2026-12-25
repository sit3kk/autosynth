# Changelog

## Unreleased

- The memory of a `delay` is counted: `check` tells it, and a patch whose modules would hold over 512 MB is refused
- A patch with over twice the nodes, routes, buses or macros allowed is refused at once, without a look at the rest
- The presets lie in a folder for each kind, with an index in `presets/README.md`; `autosynth presets KIND`, and `kind` in `list_modules`, list one kind
- Library, breaking: `Preset` has a field `kind`, so code that builds one has to give it. New are `presets::KINDS` and `presets::of_kind`; `PRESETS` is in the order of the kinds
- 24 presets more, 79 in all: basses, leads, a harp, a harpsichord, a vibraphone, bells, pads, drums and effects

## 0.1.0

First release.

- 33 modules and 55 presets for sounds written as JSON patches
- A Rust library and a command line that check, audit, render, measure and vary a patch
- An MCP server with the same checks and renders, and a plugin for Claude Code
- A page that renders presets and patches in the browser
