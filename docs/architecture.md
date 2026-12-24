# Architecture

![A JSON patch is checked, rendered through one graph of modules per note, shared effects and a guard, and comes out as a WAV file with a report and measurements. An agent or a person reads them, changes the patch and renders the next variant.](img/architecture.svg)

A patch is data. It is checked whole before any audio is made, and a wrong one is refused with the path of the field, the problem and, where there is a list or a range, what is allowed. What passes is a plan: names resolved, graphs in order, limits checked.

There are two graphs. The voice graph runs once for each note; in `mono`, a note that comes while the voice still sounds goes on in it. The voices are summed on `voices`, and on a bus for each other output. The shared graph reads these sums. Within a graph there is no fixed chain: a module feeds any port that takes its kind of signal, except a stereo source into a mono port, and rings are refused.

The library measures a sound and does not judge it. What to change next is up to whoever sent the patch.

## One preset

[`dub_stab`](../presets/dub_stab.json), every node and route of it. The cards leave out some parameters, among them the velocity that also sets the level of `vca`.

![In each voice two oscillators, a and b, run through the filters filt and body into the amp vca. The envelope fenv and the velocity of the note move the cutoff of filt; env opens vca. The voices are summed and go through the delay echo and the reverb room. Four macros set parameters: Width of a, Brightness of filt, Decay of both envelopes, Space of echo and room.](img/dub_stab.svg)

Blue is audio, green is control. A macro sets a parameter; a modulation, here in octaves, is added to it.

## Where it is in the source

| Step | File |
|---|---|
| Read the patch | `src/patch.rs` |
| Check it and make the plan | `src/compile.rs`, errors in `src/issue.rs` |
| Tell of settings that change nothing | `src/overridden.rs` |
| Define the modules: parameters, ports, cost | `src/registry.rs`, `src/modules/` |
| Turn notes into voices | `src/schedule.rs` |
| Estimate the cost, run voices, shared graph and guard | `src/render.rs` |
| Write the WAV | `src/wav.rs` |
| Measure | `src/measure.rs` |
| Change a patch, hold locks, propose variants | `src/variant.rs` |
| Command line, MCP server | `src/bin/autosynth/` |
