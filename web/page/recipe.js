// What New synth asks, and the patch that the answers make.
// The first answer to a question is the default.
export const questions = [
  { id: "plays", title: "What does it play?", options: [
    ["bass", "Bass line", "low, one note at a time"],
    ["melody", "Melody", "higher, one note at a time"],
    ["chords", "Chords", "three notes together"],
  ] },
  { id: "tone", title: "How does it sound?", options: [
    ["bright", "Bright", "a saw wave"],
    ["thick", "Thick", "five saws, slightly apart"],
    ["hollow", "Hollow", "a square wave"],
    ["soft", "Soft", "a triangle wave"],
  ] },
  { id: "shape", title: "What does each note do?", options: [
    ["held", "Holds", "steady until it ends"],
    ["pluck", "Fades", "a hit that dies away"],
    ["swell", "Swells", "comes in slowly"],
  ] },
];

export const effects = [
  ["grit", "Distortion"],
  ["chorus", "Chorus"],
  ["echo", "Echo"],
  ["space", "Reverb"],
];

const waves = {
  bright: { wave: "saw" },
  thick: { wave: "saw", unison: 5 },
  hollow: { wave: "pulse" },
  soft: { wave: "triangle" },
};

const envelopes = {
  held: { attack_ms: 5, decay_ms: 250, sustain: 0.7 },
  pluck: { attack_ms: 2, sustain: 0, release_ms: 200 },
  swell: { decay_ms: 500, sustain: 0.8, release_ms: 900 },
};

// What dies away is quieter, and a square wave is louder.
const trim = { pluck: 7, hollow: -4 };

// Beats and degrees of the scale. A swell needs time, so its notes are long.
const phrases = {
  bass: { octave: 1, level_db: -8, short: [[0, 1], [1, 1], [1.5, 8], [2.5, 5], [3, 7], [4, 1], [5, 1], [5.5, 8], [6.5, 4], [7, 5]], long: [[0, 1], [4, 6]] },
  melody: { octave: 4, level_db: -8, short: [[0, 1], [1, 3], [1.5, 5], [2.5, 7], [3, 5], [4, 6], [5, 5], [5.5, 3], [6.5, 2], [7, 3]], long: [[0, 5], [4, 3]] },
  chords: { octave: 3, level_db: -14, short: [[0, 1], [1.5, 1], [3, 1], [4, 6], [5.5, 6], [7, 6]], long: [[0, 1], [4, 6]] },
};

function performance(plays, shape) {
  const { octave, short, long } = phrases[plays];
  const steps = shape === "swell" ? long : short;
  const notes = steps.flatMap(([at, degree], i) => {
    const length_beats = ((steps[i + 1]?.[0] ?? 8) - at) * 0.9;
    return (plays === "chords" ? [0, 2, 4] : [0]).map((up) =>
      ({ bar: Math.floor(at / 4), beat: at % 4, length_beats, degree: degree + up, octave }));
  });
  return { bars: 2, bpm: 110, key: { root: "A", mode: "minor" }, notes };
}

const knob = (name, help, value, ...maps) =>
  ({ name, help, default: value, maps: maps.map(([to, min, max]) => ({ to, min, max })) });

function description({ plays, tone, shape, ...on }) {
  const answer = (id, value) => questions.find((q) => q.id === id).options.find(([option]) => option === value);
  const extra = effects.filter(([id]) => on[id]).map(([, text]) => text.toLowerCase());
  return `${answer("plays", plays)[1]} on ${answer("tone", tone)[2]}; each note ${answer("shape", shape)[1].toLowerCase()}` +
    (extra.length ? `. With ${extra.join(", ")}` : "");
}

/** The sound that the answers describe, as the page opens it. Each answer that can be more or less gets a knob. */
export function recipe(answers) {
  const { name, plays, tone, shape, ...on } = answers;
  const macros = [
    knob("Brightness", "dark to open", 0.55, ["filter.cutoff_hz", 200, 9000]),
    knob("Resonance", "a peak where the filter closes", 0.2, ["filter.resonance", 0, 0.8]),
    {
      held: knob("Release", "how long a note rings on", 0.3, ["env.release_ms", 40, 1500]),
      pluck: knob("Decay", "a tick to a long tail", 0.4, ["env.decay_ms", 80, 1500]),
      swell: knob("Attack", "how slowly a note comes in", 0.4, ["env.attack_ms", 100, 1800]),
    }[shape],
  ];
  if (tone === "thick") macros.push(knob("Detune", "how far apart the saws are", 0.35, ["osc.detune_cents", 0, 40]));
  if (tone === "hollow") macros.push(knob("Width", "a square to a thin pulse", 0, ["osc.width", 0.5, 0.1]));
  const shared_nodes = [];
  let last = "voices";
  const add = (id, type, params) => {
    shared_nodes.push({ id, type, inputs: { in: last }, params });
    last = id;
  };
  if (on.grit) {
    add("grit", "drive", { shape: "tanh" });
    add("level", "filter", { mode: "highpass", cutoff_hz: 25 }); // Drive can push a wave to one side.
    macros.push(knob("Distortion", "clean to distorted", 0.4, ["grit.drive_db", 0, 30]));
  }
  if (on.chorus) {
    add("chorus", "chorus", { character: "pair" });
    macros.push(knob("Chorus", "dry to shimmering", 0.5, ["chorus.mix", 0, 0.8]));
  }
  if (on.echo) {
    add("echo", "delay", { time_beats: 0.75, ping_pong: true });
    macros.push(knob("Echo", "none to many", 0.4, ["echo.mix", 0, 0.5], ["echo.feedback", 0.1, 0.7]));
  }
  if (on.space) {
    add("space", "reverb", { decay_s: 2 });
    macros.push(knob("Reverb", "dry to a hall", 0.4, ["space.mix", 0, 0.6]));
  }
  add("limit", "limiter", { ceiling_db: -4 });
  return {
    about: description({ plays, tone, shape, ...on }),
    patch: {
      instrument: {
        name: name?.trim() || "New synth",
        ...(plays === "chords" ? {} : { voice: { mode: "mono" } }),
        voice_nodes: [
          { id: "osc", type: "osc", params: waves[tone] },
          { id: "filter", type: "filter", inputs: { in: "osc" }, params: { key_track: 0.4 } },
          { id: "env", type: "adsr", params: envelopes[shape] },
          { id: "amp", type: "amp", inputs: { in: "filter", gain: "env" }, params: { level_db: phrases[plays].level_db + (trim[shape] ?? 0) + (trim[tone] ?? 0) } },
        ],
        voice_out: "amp",
        shared_nodes,
        out: last,
        ...(shape === "pluck" ? { modulation: [{ from: "env", to: "filter.cutoff_hz", amount: 2 }] } : {}),
        macros,
      },
      performance: performance(plays, shape),
    },
  };
}
