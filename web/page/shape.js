// What the page can change in any patch: tempo, pitch, and effects after its own.
const NAMES = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
const STEPS = { C: 0, D: 2, E: 4, F: 5, G: 7, A: 9, B: 11 };
const signed = (x, unit = "") => `${x > 0 ? "+" : ""}${x}${unit}`;
const percent = (x) => (x ? `${Math.round(100 * x)} %` : "Off");

// Each is a node behind `out`, in this order, and is left out at 0.
const effects = [
  {
    name: "Filter",
    help: "move left to cut highs, right to cut lows",
    min: -1,
    text: (x) => (x ? signed(Math.round(100 * x), " %") : "Off"),
    node: (x) => ({
      type: "filter",
      params: { mode: x < 0 ? "lowpass" : "highpass", cutoff_hz: Math.round(x < 0 ? 18000 * 100 ** x : 20 * 100 ** x) },
    }),
  },
  {
    name: "Drive",
    help: "clean to distorted",
    node: (x) => ({ type: "drive", params: { shape: "tube", drive_db: round(18 * x), mix: round(Math.min(1, 4 * x)) } }),
  },
  {
    name: "Echo",
    help: "repeats in time with the beat",
    node: (x) => ({ type: "delay", params: { time_beats: 0.75, feedback: round(0.25 + 0.35 * x), ping_pong: true, mix: round(0.5 * x) } }),
  },
  {
    name: "Hall",
    help: "make the room sound larger",
    node: (x) => ({ type: "reverb", params: { decay_s: round(1 + 5 * x), mix: round(0.6 * x) } }),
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
  for (const n of performance.notes ?? []) {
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

/** Lets all that read one node read another. */
function redirect(instrument, from, to) {
  const swap = (x) => {
    if (Array.isArray(x)) return x.map(swap);
    if (x?.from === from) return { ...x, from: to };
    return x === from ? to : x;
  };
  for (const n of instrument.shared_nodes) {
    for (const port of Object.keys(n.inputs ?? {})) n.inputs[port] = swap(n.inputs[port]);
  }
  instrument.out = swap(instrument.out);
}

const customized = new Set();

export function customize(nodeId) {
  if (effects.some((effect) => id(effect) === nodeId)) customized.add(nodeId);
}

// Match the complete settings, independent of JSON key order. Inverting
// the rounded filter cutoff would lose information near 20 Hz.
function slider(effect) {
  const key = ({ type, params }) => JSON.stringify([type, Object.entries(params ?? {}).sort()]);
  const values = new Map();
  for (let i = (effect.min ?? 0) * 100; i <= 100; i++) {
    if (i) values.set(key(effect.node(i / 100)), i / 100);
  }
  const name = id(effect);
  const get = ({ instrument }) => {
    const node = instrument.shared_nodes?.find((n) => n.id === name);
    if (!node) return 0;
    return customized.has(name) ? null : values.get(key(node)) ?? null;
  };
  return {
    min: 0,
    max: 1,
    step: 0.01,
    text: percent,
    ...effect,
    get,
    set: (patch, x) => {
      if (get(patch) !== null) setEffect(effect, patch, x);
    },
    reset: (patch) => {
      customized.delete(name);
      setEffect(effect, patch, effect.min < 0 ? -0.5 : 0.5);
    },
  };
}

function setEffect(effect, patch, x) {
  const { instrument } = patch;
  const nodes = (instrument.shared_nodes ??= []);
  const find = (e) => nodes.find((n) => n.id === id(e));
  const node = find(effect);
  if (node) {
    Object.assign(node, effect.node(x));
    const { in: source } = node.inputs;
    // At 0 it does nothing, and stays only for what else in the patch names it.
    if (x || typeof source !== "string" || JSON.stringify(patch).includes(`"${node.id}.`)) return;
    nodes.splice(nodes.indexOf(node), 1);
    redirect(instrument, node.id, source);
    if (!nodes.length) delete instrument.shared_nodes;
    if (!nodes.length && instrument.out === "voices") delete instrument.out;
  } else if (x) {
    const place = effects.indexOf(effect);
    const before = effects.slice(0, place).map(find).filter(Boolean).at(-1);
    const after = effects.slice(place).map(find).find(Boolean);
    const added = { id: id(effect), ...effect.node(x) };
    if (before || !after) {
      const source = before?.id ?? (instrument.out ??= "voices");
      if (before) redirect(instrument, source, added.id);
      else instrument.out = added.id;
      added.inputs = { in: source };
      nodes.splice(before ? nodes.indexOf(before) + 1 : nodes.length, 0, added);
    } else {
      added.inputs = { in: after.inputs.in };
      after.inputs.in = added.id;
      nodes.splice(nodes.indexOf(after), 0, added);
    }
  }
}

let bpm; // Of the patch as it came.
let moved;
let pitches;
function notes(performance) {
  const { key, notes } = performance ?? {};
  if (!Array.isArray(notes)) return;
  return JSON.stringify([key?.root, notes.map((n) => [n?.note, n?.degree, n?.octave])]);
}

/** Takes a patch as the one that the sliders start from. */
export function adopt(patch, reset = false) {
  if (reset) customized.clear();
  bpm = Number(patch?.performance?.bpm) || 120;
  const current = notes(patch?.performance);
  if (reset || (current && current !== pitches)) moved = 0;
  if (reset || current) pitches = current;
}

/** Where the sliders stand beside the patch, for Undo. */
export const remember = () => ({ bpm, moved, pitches, customized: [...customized] });

export function recall(state) {
  ({ bpm, moved, pitches } = state);
  customized.clear();
  for (const node of state.customized) customized.add(node);
}

/** What every patch can be given. `get` and `set` take it. */
export const shapes = [
  {
    name: "Tempo",
    help: "beats per minute",
    get min() {
      return Math.max(40, Math.round(0.6 * bpm));
    },
    get max() {
      return Math.min(300, Math.round(1.6 * bpm));
    },
    step: "any",
    digits: 1,
    text: String,
    get: (p) => p.performance.bpm ?? bpm,
    set: (p, x) => (p.performance.bpm = x),
  },
  {
    name: "Transpose notes",
    help: "semitones from loaded or edited notes · fixed oscillators keep their pitch",
    min: -12,
    max: 12,
    step: 1,
    text: (x) => signed(x),
    get: () => moved,
    set: (p, x) => {
      transpose(p.performance, x - moved);
      moved = x;
      pitches = notes(p.performance);
    },
  },
  ...effects.map(slider),
];
