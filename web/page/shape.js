// What the page can change in any patch: tempo, pitch, and effects after its own.
const NAMES = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
const STEPS = { C: 0, D: 2, E: 4, F: 5, G: 7, A: 9, B: 11 };
const signed = (x, unit = "") => `${x > 0 ? "+" : ""}${x}${unit}`;
const percent = (x) => (x ? `${Math.round(100 * x)} %` : "Off");

// Each is a node behind `out`, in this order, and is left out at 0.
const effects = [
  {
    name: "Filter",
    help: "left takes the highs away, right the lows",
    min: -1,
    text: (x) => (x ? signed(Math.round(100 * x), " %") : "Off"),
    node: (x) => ({
      type: "filter",
      params: { mode: x < 0 ? "lowpass" : "highpass", cutoff_hz: Math.round(x < 0 ? 18000 * 100 ** x : 20 * 100 ** x) },
    }),
    value: ({ mode, cutoff_hz: hz }) => Math.log(mode === "lowpass" ? hz / 18000 : hz / 20) / Math.log(100),
  },
  {
    name: "Drive",
    help: "clean to distorted",
    node: (x) => ({ type: "drive", params: { shape: "tube", drive_db: round(18 * x), mix: round(Math.min(1, 4 * x)) } }),
    value: (p) => p.drive_db / 18,
  },
  {
    name: "Echo",
    help: "repeats in time with the tempo",
    node: (x) => ({ type: "delay", params: { time_beats: 0.75, feedback: round(0.25 + 0.35 * x), ping_pong: true, mix: round(0.5 * x) } }),
    value: (p) => p.mix / 0.5,
  },
  {
    name: "Hall",
    help: "dry to large and far",
    node: (x) => ({ type: "reverb", params: { decay_s: round(1 + 5 * x), mix: round(0.6 * x) } }),
    value: (p) => p.mix / 0.6,
  },
];
const round = (x) => Math.round(1000 * x) / 1000;
const id = (effect) => `page_${effect.name.toLowerCase()}`;

function transpose(performance, by) {
  const { key } = performance;
  let carry = 0;
  if (typeof key?.root === "string") {
    const at = pitch(key.root) + by;
    carry = Math.floor(at / 12);
    key.root = NAMES[at - 12 * carry];
  }
  for (const n of performance.notes) {
    const [, name, octave] = n.note?.match(/^([A-G][#b]?)(-?\d+)$/) ?? [];
    if (name) {
      const at = pitch(name) + 12 * octave + by;
      n.note = NAMES[((at % 12) + 12) % 12] + Math.floor(at / 12);
    } else if (carry) {
      n.octave = (n.octave ?? 3) + carry;
    }
  }
}

const pitch = ([letter, sign]) => STEPS[letter] + (sign === "#" ? 1 : sign === "b" ? -1 : 0);

/** The sliders for a preset whose tempo is `bpm`. `get` and `set` take a patch. */
export function shapes(bpm) {
  let moved = 0; // How far the notes are from the preset's, in semitones.
  return [
    {
      name: "Tempo",
      help: "in beats a minute",
      min: Math.max(40, Math.round(0.6 * bpm)),
      max: Math.min(300, Math.round(1.6 * bpm)),
      step: 1,
      text: (x) => `${x}`,
      get: (p) => p.performance.bpm ?? bpm,
      set: (p, x) => (p.performance.bpm = x),
    },
    {
      name: "Pitch",
      help: "in semitones",
      min: -12,
      max: 12,
      step: 1,
      text: (x) => signed(x),
      get: () => moved,
      set: (p, x) => {
        transpose(p.performance, x - moved);
        moved = x;
      },
    },
    ...effects.map((effect) => ({
      min: 0,
      max: 1,
      step: 0.01,
      text: percent,
      ...effect,
      get: ({ instrument }) => {
        const node = instrument.shared_nodes?.find((n) => n.id === id(effect));
        return node ? round(effect.value(node.params)) : 0;
      },
      set: ({ instrument }, x) => {
        const mine = new Map(effects.map((e) => [id(e), undefined]));
        for (const n of instrument.shared_nodes ?? []) if (mine.has(n.id)) mine.set(n.id, n);
        const chain = [...mine.values()].filter(Boolean);
        const before = chain[0]?.inputs.in ?? instrument.out ?? "voices";
        mine.set(id(effect), x ? { id: id(effect), ...effect.node(x) } : undefined);
        const after = [...mine.values()].filter(Boolean);
        const own = (instrument.shared_nodes ?? []).filter((n) => !mine.has(n.id));
        after.forEach((n, i) => (n.inputs = { in: i ? after[i - 1].id : before }));
        instrument.shared_nodes = [...own, ...after];
        instrument.out = after.at(-1)?.id ?? before;
        if (!instrument.shared_nodes.length) {
          delete instrument.shared_nodes;
          delete instrument.out;
        }
      },
    })),
  ];
}
