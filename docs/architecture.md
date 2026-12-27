# Architecture

<img src="img/engine.svg" alt="A patch, with its instrument and performance, is checked, a wrong field is named, and it becomes a plan with the modules in working order. The voice graph runs for each note: here an osc, a filter and an amp, with an lfo on the pitch, an adsr on the cutoff and an adsr on the gain. All voices are summed, or a bus of them. The shared graph runs once on the sums: here a delay, a reverb and a limiter. The sound is a WAV file with measurements and notices." width="100%">

The modules in the picture are an example; a patch picks and wires its own. Blue is audio, green is modulation.

A patch is data. It is checked whole before any audio is made, and a wrong one is refused with the path of the field, the problem and, where there is a list or a range, what is allowed. What passes is a plan: names resolved, graphs in order, limits checked.

There are two graphs. The voice graph runs once for each note; in `mono`, a note that comes while the voice still sounds goes on in it, and in `poly` so does a `slide` on the same `string`. The voices are summed on `voices`, and on a bus for each other output. The shared graph reads these sums. Within a graph there is no fixed chain: a module feeds any port that takes its kind of signal, except a stereo source into a mono port, and rings are refused.

A shared module that looks ahead, such as `limiter`, comes out late. Paths beside it wait, what follows it moves along, and the file starts on time.

A render comes with measures, not with a verdict. `audit` is the one part that judges: it renders a patch in short probes and lists what passes [its limits](audit.md). It changes nothing; what to change next is up to whoever sent the patch.

## Live input

The [live prototype](live.md) keeps the same graphs between calls. It
prepares a voice and a fading voice per slot, the shared effects and
short circular tables for controls. A note can split the work of the
voices. The shared graph always gets a full block. While the host takes
one block, the next fills. Lookahead and the centre of the output filter
add to that delay. A stolen voice fades over 4 ms. If its slot is stolen
again during that fade, the oldest contribution falls from its last
sample to zero.

## Where it is in the source

| Step | File |
|---|---|
| Read the patch | `src/patch.rs` |
| Check it and make the plan | `src/compile.rs`, errors in `src/issue.rs` |
| Give notices for settings that change nothing | `src/overridden.rs` |
| Define the modules: parameters, ports, cost | `src/registry.rs`, `src/modules/` |
| Read recordings, by name from a folder | `src/sample.rs` |
| Draw the waves that a patch lists | `src/bank.rs` |
| Convolve with a long response | `src/convolve.rs` |
| Turn notes into voices | `src/schedule.rs` |
| Estimate the cost, run voices, shared graph and guard, make up for latency | `src/render.rs` |
| Play live events through the graphs | `src/render/live.rs` |
| Write the WAV | `src/wav.rs` |
| Measure | `src/measure.rs` |
| Find what is likely wrong with a sound | `src/audit.rs` |
| Change a patch, hold locks, propose variants | `src/variant.rs` |
| Command line, MCP server | `src/bin/autosynth/` |
