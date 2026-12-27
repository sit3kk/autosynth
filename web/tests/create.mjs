import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import test from "node:test";
import { effects, questions, recipe } from "../page/recipe.js";

const wasm = await readFile(new URL("../dist/autosynth.wasm", import.meta.url));
const { instance: { exports: engine } } = await WebAssembly.instantiate(wasm);

function render(patch) {
  const bytes = Buffer.from(JSON.stringify(patch));
  const at = engine.input(bytes.length);
  new Uint8Array(engine.memory.buffer, at, bytes.length).set(bytes);
  engine.render();
  return JSON.parse(Buffer.from(engine.memory.buffer, engine.text(), engine.text_len()));
}

const [plays, tone, shape] = questions.map((q) => q.options.map(([id]) => id));
const all = (on) => Object.fromEntries(effects.map(([id]) => [id, on]));

for (const part of plays) {
  test(`every ${part} that New synth can make renders without a notice, neither quiet nor clipped`, () => {
    for (const sound of tone) for (const note of shape) for (const on of [false, true]) {
      const { patch, about } = recipe({ name: "", plays: part, tone: sound, shape: note, ...all(on) });
      const what = [part, sound, note, on].join(" ");
      const answer = render(patch);
      assert.equal(answer.issues, undefined, what);
      assert.deepEqual(answer.notices, [], what);
      assert.ok(answer.loudness_lufs > -24 && answer.loudness_lufs < -7, `${what}: ${answer.loudness_lufs} LUFS`);
      assert.ok(answer.peak_dbfs < -3, `${what}: ${answer.peak_dbfs} dBFS`);
      assert.ok(about);
    }
  });
}

test("each effect of New synth can be alone, and adds its own module and knob", () => {
  const answers = { plays: "bass", tone: "bright", shape: "held" };
  const dry = recipe({ ...answers, ...all(false) }).patch.instrument;
  for (const [id] of effects) {
    const { patch } = recipe({ ...answers, [id]: true });
    assert.equal(render(patch).issues, undefined, id);
    assert.ok(patch.instrument.shared_nodes.some((n) => n.id === id));
    assert.equal(patch.instrument.macros.length, dry.macros.length + 1);
  }
});
