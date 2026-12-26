import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import test from "node:test";
import { open, pack } from "../page/link.js";
import { presetFile, starter, unpack } from "../page/preset.js";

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

test("every example layer survives a shared link and renders in Synth", async () => {
  const layers = JSON.parse(await readFile(new URL("../page/track.json", import.meta.url)));
  for (const { patch } of layers) {
    const linked = await open(await pack(patch));
    assert.deepEqual(linked, patch);
    assert.ok(render(linked).length > 58);
  }
});
