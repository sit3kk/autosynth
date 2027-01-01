import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import test from "node:test";
import { fields, prompt } from "../page/prompt.js";
import { open, pack } from "../page/link.js";
import { presetFile, unpack } from "../page/preset.js";
import { starter } from "./fixtures/starter.js";

const wasm = await readFile(new URL("../dist/autosynth.wasm", import.meta.url));
const { instance } = await WebAssembly.instantiate(wasm);
const engine = instance.exports;
const answer = () => JSON.parse(Buffer.from(engine.memory.buffer, engine.text(), engine.text_len()));

function render(patch) {
  const bytes = Buffer.from(JSON.stringify(patch));
  const at = engine.input(bytes.length);
  new Uint8Array(engine.memory.buffer, at, bytes.length).set(bytes);
  engine.render();
  assert.equal(answer().issues, undefined);
  return new Uint8Array(engine.memory.buffer, engine.sound(), engine.sound_len()).slice();
}

test("a saved knob position becomes the default and plays the same", () => {
  const { patch, about } = starter();
  const original = render(patch);
  patch.performance.macros = { Brightness: 0.21 };
  const changed = render(patch);
  assert.notDeepEqual(original, changed);
  const preset = presetFile(patch, about);
  assert.equal(preset.instrument.macros[0].default, 0.21);
  assert.equal(preset.example.macros, undefined);
  assert.equal(patch.instrument.macros[0].default, 0.6);
  assert.deepEqual(render(unpack(JSON.stringify(preset)).patch), changed);
});

test("every preset opens and its modules have controls in the web catalogue", () => {
  engine.list_modules();
  const modules = new Map(answer().map((m) => [m.type, m.params]));
  engine.list_presets();
  for (const { file } of answer()) {
    const { patch } = unpack(JSON.stringify(file));
    assert.deepEqual(unpack(JSON.stringify(patch)).patch, patch);
    const { voice_nodes, shared_nodes = [] } = patch.instrument;
    for (const node of [...voice_nodes, ...shared_nodes]) {
      const params = modules.get(node.type);
      assert.ok(params);
      for (const key of Object.keys(node.params ?? {})) assert.ok(params.some((p) => p.id === key));
    }
  }
  assert.throws(() => unpack('{"instrument":{}}'));
});

test("every example layer survives a shared link and renders in Synth, and the drawings are theirs", async () => {
  const layers = JSON.parse(await readFile(new URL("../page/track.json", import.meta.url)));
  // The highest level in each of 200 parts, from 0 to z; `most` is z.
  const drawing = (samples, most) => {
    const parts = new Float32Array(200);
    samples.forEach((x, i) => {
      const k = Math.floor((i * parts.length) / samples.length);
      parts[k] = Math.max(parts[k], Math.abs(x));
    });
    most ??= Math.max(...parts);
    return Array.from(parts, (x) => Math.round(35 * Math.min(1, x / most)).toString(36)).join("");
  };
  const compare = (shape, real, where) => {
    const near = shape?.length === real.length && [...shape].every((c, i) => Math.abs(parseInt(c, 36) - parseInt(real[i], 36)) <= 1);
    if (!near) stale.push(`${where}: "shape": "${real}"`);
  };
  const stale = [];
  let sum;
  for (const { name, patch, gain_db, shape } of layers) {
    const linked = await open(await pack(patch));
    assert.deepEqual(linked, patch);
    const wav = render(linked);
    assert.ok(wav.length > 58);
    const samples = new Float32Array(wav.slice(58).buffer).map((x) => x * 10 ** (gain_db / 20));
    compare(shape, drawing(samples, 0.5), `page/track.json, ${name}`);
    sum ??= new Float32Array(samples.length);
    samples.forEach((x, i) => (sum[i] += x));
  }
  const page = await readFile(new URL("../page/app.js", import.meta.url), "utf8");
  compare(page.match(/shape: "([^"]*)"/)[1], drawing(sum), "page/app.js");
  assert.deepEqual(stale, [], "The drawings are not those of the sounds; put these there");
});

const format = await readFile(new URL("../dist/format.md", import.meta.url), "utf8");
engine.list_modules();
const catalog = new Map(answer().map((m) => [m.type, m]));
engine.list_presets();
const presets = answer().map(({ id, kind, file }) => ({ id, kind, file, ...unpack(JSON.stringify(file)) }));

function checkPrompt(text) {
  assert.ok(Buffer.byteLength(text) < 40000);
  const file = JSON.parse(text.match(/^```json\n(.*)\n```/m)[1]);
  const { voice_nodes, shared_nodes = [] } = file.instrument;
  const listed = new Set();
  for (const section of text.split("# Catalog\n")[1].split("# Format\n")[0].trim().split("\n\n").slice(1)) {
    const [head, ports, ...params] = section.split("\n");
    const type = head.split(" ")[0];
    const m = catalog.get(type);
    assert.ok(m, type);
    assert.ok(!listed.has(type));
    listed.add(type);
    assert.ok(head.includes(`[${m.scope}]`));
    for (const i of m.inputs) assert.ok(ports.includes(i.id + " " + i.signal + (i.required ? " required" : "")));
    assert.deepEqual(params.map((p) => p.trim().split(":")[0]), m.params.map((p) => p.id));
    for (const [i, p] of m.params.entries()) {
      const line = params[i];
      assert.ok(line.includes(`default ${JSON.stringify(p.default)}; ${p.moves}`));
      if (p.min !== undefined) assert.ok(line.includes(`${p.min}..${p.max}`));
      for (const option of p.options ?? []) assert.ok(line.includes(JSON.stringify(option)));
      if (Array.isArray(p.default)) assert.ok(line.includes(JSON.stringify(p[p.id])));
    }
  }
  for (const n of [...voice_nodes, ...shared_nodes]) assert.ok(listed.has(n.type), n.type);
  assert.ok(listed.has("limiter") && !listed.has("sampler"));
  assert.match(text, /## instrument[\s\S]*## performance/);
  assert.doesNotMatch(text, /https?:|autosynth modules|## Samples|## Locks/);
  return file;
}

test("every role gives a playable preset, its real catalog and the engine's format within 40 kB", async () => {
  assert.equal(format, await readFile(new URL("../../docs/format.md", import.meta.url), "utf8"));
  const wish = Object.fromEntries(Object.keys(fields).map((id) => [id, "音".repeat(id === "sound" ? 600 : 160)]));
  for (const role of new Set(presets.map((p) => p.kind))) {
    const text = prompt({ ...wish, role }, null, presets, catalog, format);
    const file = checkPrompt(text);
    const original = presets.find((p) => p.kind === role && p.file.instrument.name === file.instrument.name);
    assert.deepEqual(file, original.file);
    assert.ok(render(original.patch).length > 58);
  }
});

test("current sounds keep even unusual modules and never get silently truncated", () => {
  for (const { id, about, patch } of presets) {
    const file = presetFile(patch, about);
    const make = () => prompt({
      role: "bass", sound: "gentle but clear, like a plucked string",
      change: "open the filter over two bars", context: "132 BPM, F minor, F1–F2",
      avoid: "reverb", knobs: "Brightness, Grit, Decay, Movement",
    }, file, presets, catalog, format);
    let text;
    try {
      text = make();
    } catch (e) {
      // Whole or not at all: only a large sound is refused, with the reason.
      assert.match(e.message, /40 kB/, id);
      assert.ok(Buffer.byteLength(JSON.stringify(file)) > 22000, id);
      continue;
    }
    assert.deepEqual(checkPrompt(text), file, id);
  }
});

test("the prompt gives the file shape, level controls in signal order and omits blank wishes", () => {
  const text = prompt({ role: "bass", sound: "  ", avoid: "\t" }, null, presets, catalog, format);
  assert.match(text, /Role: bass/);
  assert.match(text, /Keep each file light.*oversample at 1/);
  assert.doesNotMatch(text, /^(Sound|Avoid|Knobs):/m);
  assert.match(text, /3 clearly different.*complete file.*```json/);
  assert.match(text, /"about".*"instrument".*"example"/);
  assert.match(text, /amp.params.level_db[\s\S]*limiter last[\s\S]*ceiling_db at -4[\s\S]*params.gain_db[\s\S]*example.gain_db at 0/);
  assert.match(text, /unverified/);
  assert.match(text, /Choose any details I left out and say/);
});

test("the limiter example lifts a quiet input before limiting and example.gain_db follows it", () => {
  const text = prompt({}, null, presets, catalog, format);
  const limiter = JSON.parse(text.match(/^\{"id":"lim","type":"limiter".*\}$/m)[0]);
  const { patch } = starter();
  const { instrument, performance } = patch;
  instrument.shared_nodes = [limiter];
  instrument.out = limiter.id;
  const amp = instrument.voice_nodes.find((n) => n.type === "amp");
  function measure(level, gain, output = 0) {
    amp.params.level_db = level;
    limiter.params.gain_db = gain;
    performance.gain_db = output;
    render(patch);
    return answer();
  }
  const boost = limiter.params.gain_db;
  const quiet = measure(-18, 0);
  const raised = measure(-18, boost);
  assert.ok(boost > 0 && Math.abs(raised.loudness_lufs - quiet.loudness_lufs - boost) < 0.1);
  const limited = measure(-9, 24);
  const lowered = measure(-9, 24, -6);
  assert.ok(Math.abs(limited.peak_dbfs - limiter.params.ceiling_db) < 0.5);
  assert.ok(Math.abs(limited.peak_dbfs - lowered.peak_dbfs - 6) < 0.1);
});

test("editing a wavetable keeps its frames and both modulation inputs", () => {
  const { patch } = starter();
  const table = {
    id: "osc", type: "wavetable", inputs: { pm: "phase", fm: "pitch" },
    params: {
      frames: [
        { position: 0, level_db: [0, -6] },
        { position: 0.4, tilt_db: -6, partial: [3], level_db: [-96] },
        { position: 1, points: [[0, 0], [0.25, 1], [0.75, -1]] },
      ],
      pm_depth: 1, fm_depth: 0.3, position: 0.2, morph: "even",
    },
  };
  patch.instrument.voice_nodes.splice(0, 1, table,
    { id: "phase", type: "osc", params: { ratio: 2 } },
    { id: "pitch", type: "osc", params: { ratio: 3 } });
  patch.performance.notes[0].length_beats = 0.25;
  const opened = unpack(JSON.stringify(patch)).patch;
  const original = render(opened);
  opened.instrument.voice_nodes[0].params.position = 0.7;
  const changed = render(opened);
  assert.notDeepEqual(original, changed);
  const saved = presetFile(opened, "Waves");
  const restored = unpack(JSON.stringify(saved));
  table.params.position = 0.7;
  assert.deepEqual(restored, { patch, about: "Waves" });
  assert.deepEqual(render(restored.patch), changed);
});
