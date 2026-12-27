/** A plain synth with two knobs, for the tests. */
export function starter() {
  return {
    about: "A saw through a low-pass filter, with an envelope on the volume.",
    patch: {
      instrument: {
        name: "New synth",
        voice_nodes: [
          { id: "osc", type: "osc", params: { wave: "saw" } },
          { id: "filter", type: "filter", inputs: { in: "osc" } },
          { id: "env", type: "adsr", params: { attack_ms: 8, decay_ms: 240, sustain: 0.5, release_ms: 300 } },
          { id: "amp", type: "amp", inputs: { in: "filter", gain: "env" }, params: { level_db: -12 } },
        ],
        voice_out: "amp",
        macros: [
          { name: "Brightness", help: "the filter cutoff", default: 0.6, maps: [{ to: "filter.cutoff_hz", min: 120, max: 16000 }] },
          { name: "Resonance", help: "emphasis near the cutoff", default: 0.15, maps: [{ to: "filter.resonance", min: 0, max: 0.9 }] },
        ],
      },
      performance: { bars: 1, bpm: 120, notes: [{ bar: 0, beat: 0, length_beats: 2, note: "C3" }] },
    },
  };
}
