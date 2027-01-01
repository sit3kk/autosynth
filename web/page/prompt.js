// Pick extra tools for each role. The example's own modules always come first.
const extras = new Map([
  ["bass", "ladder drive eq duck"],
  ["lead", "ladder formant delay reverb"],
  ["keys", "additive chorus drive room"],
  ["plucked", "pluck resonator body room"],
  ["chords", "svf chorus delay reverb"],
  ["pads", "wavetable chorus width reverb"],
  ["drums", "points resonator drive eq room"],
  ["textures", "grains comb phaser delay reverb"],
]);

/** How every prompt starts, which tells it from a reply. */
export const opening = "Design a sound for autosynth using only this message.";

export const fields = {
  sound: "Sound",
  role: "Role",
  change: "Movement over time",
  context: "Tempo, key and note range",
  avoid: "Avoid",
  knobs: "Knobs",
};

const nodes = ({ voice_nodes, shared_nodes = [] }) => [...voice_nodes, ...shared_nodes];

function example(presets, role) {
  // A large example would leave no room for the wish and the catalog.
  const choices = presets.filter(({ kind, patch }) =>
    (!role || kind === role) && nodes(patch.instrument).every((n) => n.type !== "sampler") &&
    bytes(JSON.stringify(patch)) < 12000);
  const { about, patch: { instrument, performance } } = choices.find(({ patch: { instrument } }) =>
    instrument.shared_nodes?.some((n) => n.id === instrument.out && n.type === "limiter")) ?? choices[0];
  return { about, instrument, example: performance };
}

function range(p) {
  if (p.options) return p.options.map((x) => JSON.stringify(x)).join("|");
  if (p.min !== undefined) return [p.min + ".." + p.max, p.unit, p.whole && "integer"].filter(Boolean).join(" ");
  if (typeof p.default === "boolean") return "true|false";
  return "list " + JSON.stringify(p[p.id]);
}

function describe(m) {
  const inputs = m.inputs.map((i) => i.id + " " + i.signal + (i.required ? " required" : ""));
  return [
    `\n${m.type} [${m.scope}] -> ${m.output}: ${m.summary}`,
    `  inputs: ${inputs.join(", ") || "none"}`,
    ...m.params.map((p) => `  ${p.id}: ${range(p)}; default ${JSON.stringify(p.default)}; ${p.moves}` +
      (p.modulate_in ? `; modulate_in: ${p.modulate_in}` : "") + (p.audio_rate ? "; audio_rate" : "")),
  ].join("\n");
}

const bytes = (s) => new TextEncoder().encode(s).length;
const limit = 40000;

export function prompt(wish, current, presets, catalog, format) {
  const file = current ?? example(presets, wish.role);
  const lines = Object.entries(fields).filter(([id]) => wish[id]?.trim())
    .map(([id, label]) => (current && id === "sound" ? "What to change" : label) + ": " + wish[id].trim().replace(/\s+/g, " "));
  const start = `${opening} No internet, files or tools are needed.

# My wish
${current ? "Change the current sound below." : "Design from scratch. Use the preset below as a format example."}
${lines.join("\n")}

# Return
- Choose any details I left out and say what you chose.
- Give me 3 clearly different ${current ? "versions of the current sound" : "sound designs"}, each a complete file in its own \`\`\`json block. Use strict JSON without comments or omissions. After each block explain the difference in one sentence.
- Follow the preset shape below: "about" (a short description), "instrument" with a distinct name, and "example" with a short playable phrase. The format guide calls this last object performance. Use "example" as its key here. Start bar and beat at 0.
- Use only the modules, inputs, parameters and ranges in the catalog below, even if the guide mentions others. No recordings. Include useful knobs as instrument.macros. Omit mapped parameters from params.
- Keep each file light, as the page refuses heavy ones: at most 10 s of example at its bpm, instrument.oversample at 1 unless distortion needs 2, unison up to 4, polyphony up to 8 and releases under 4 s.
- Say the files are unverified. Do not claim you checked, heard or measured them or that they sound good.

# Level
Connect the adsr to the amp's gain input, e.g. "inputs":{"in":"filt","gain":"env"}. Before pan, a voice amp multiplies by 10^(level_db/20) × gain input × (1 - velocity + velocity × note.velocity), where velocity is the amp parameter. Voices sum. Start amp.params.level_db near -9 for a mono line or -18 for chords. Avoid stacking cuts on sources, envelopes and output.
Put a limiter last in shared_nodes and set out to its id. Leave headroom with ceiling_db at -4. The limiter is to catch single peaks, not to hold every note down: when it would, use less gain. To lift a quiet signal raise the limiter's params.gain_db (before limiting), or the amp's level_db. Leave example.gain_db at 0 (default). It comes after the limiter and can only turn the result down.
For example, to boost a quiet sum by 6 dB before limiting, use this final node with "out":"lim". Replace "voices" with the last effect's id when there are effects.
{"id":"lim","type":"limiter","inputs":{"in":"voices"},"params":{"gain_db":6,"ceiling_db":-4}}

# ${current ? "Current sound" : "Example preset"}
\`\`\`json
${JSON.stringify(file)}
\`\`\`

# Catalog
[voice] means voice_nodes, [shared] means shared_nodes, [both] means either. Inputs without "required" are optional. Omitted settings take their defaults. Unknown fields are refused.
`;
  // Only the instrument and performance guide applies to browser presets.
  const guide = format.match(/^## instrument$[\s\S]*?(?=^## Samples$)/m);
  if (!guide) throw new Error("The patch format is unavailable.");
  let end = "\n\n# Format\n" + guide[0].trim();
  const required = new Set([...nodes(file.instrument).map((n) => n.type), "amp", "adsr", "limiter"]);
  let text = start;
  for (const type of required) {
    if (!catalog.has(type) || type === "sampler") throw new Error("Choose a sound with listed modules and no recordings.");
    text += describe(catalog.get(type)) + "\n";
  }
  // For a large instrument leave out the sections on unrelated synthesis techniques.
  if (bytes(text + end) >= limit) {
    if (!required.has("pluck")) end = end.split("## A plucked string")[0];
    if (!required.has("wavetable") && !required.has("grains")) {
      end = end.replace(/^- `frames`[\s\S]*?(?=^- `voice_out`)/m, "");
    }
    if (!required.has("additive")) {
      end = end.replace(/^- `partials`[\s\S]*?(?=^- `(?:frames|voice_out)`)/m, "");
    } else if (!nodes(file.instrument).some((n) => n.params?.tables)) {
      end = end.replace(/^- `tables`[\s\S]*?(?=^- `inharmonicity`)/m, "");
    }
  }
  const room = limit - bytes(end);
  if (bytes(text) >= room) throw new Error("This prompt would exceed 40 kB. Shorten the wish or use a smaller instrument.");
  const more = "osc noise filter lfo " + (extras.get(wish.role) ?? "ladder drive delay reverb");
  for (const type of more.split(" ")) {
    if (required.has(type) || !catalog.has(type)) continue;
    const next = text + describe(catalog.get(type)) + "\n";
    if (bytes(next) < room) text = next;
  }
  return text + end;
}
