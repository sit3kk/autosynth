# Architecture

A [patch](format.md) describes an instrument and a performance. The engine validates both, builds an execution plan and renders the notes into stereo samples. The browser, command line and MCP server use the same Rust engine.

<img src="img/engine.svg" alt="A patch, with its instrument and performance, is checked, a wrong field is named, and it becomes a plan with the modules in working order. The voice graph runs for each note: here an osc, a filter and an amp, with an lfo on the pitch, an adsr on the cutoff and an adsr on the gain. All voices are summed, or a bus of them. The shared graph runs once on the sums: here a delay, a reverb and a limiter. The sound is a WAV file with measurements and notices." width="100%">

Follow the **blue audio path** from oscillator to filter to amplifier in each voice. The voices mix before passing through delay, reverb and a limiter. The **green modulation paths** control pitch, filter cutoff and gain.

## From patch to plan

Before rendering, the compiler resolves node names, checks ports and limits, and orders the modules. If a check fails, the error identifies the field, explains the problem and gives the allowed range or options where applicable.

## Voices and shared effects

The **voice graph** runs for each note. In `mono` mode, a new note reuses the active voice. In `poly` mode, a note marked `slide` can reuse the voice on the same `string`.

The **shared graph** receives the sum of all voices at `voices`. Each additional voice output has its own bus. For example, a patch can route the main sound through a delay and keep the sub-bass dry.

Within each graph, connect outputs to compatible inputs. The compiler rejects cycles and stereo sources connected to mono ports. When a shared module such as `limiter` uses lookahead, the renderer delays parallel paths to keep them aligned and compensates for that latency in the output file.

## Measurements and audit

A render reports measurements for the performance you supplied. [Audit](audit.md) also plays short probes and flags results outside its thresholds. It leaves the patch unchanged.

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
