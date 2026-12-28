import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import test from "node:test";
import { runInNewContext } from "node:vm";

// Run the embedded controls with a host that can switch projects during
// an edit. The inspector and native parameter bridge have separate tests.
const source = await readFile(new URL("../../plugin/editor/controls.js", import.meta.url), "utf8");

async function editor() {
  const elements = new Map();
  const element = (tag, textContent, props) => ({
    ...props, textContent, children: [],
    append(...items) { this.children.push(...items); },
    add(item) { this.append(item); },
    replaceChildren() { this.children = []; },
    querySelectorAll() { return this.children.map((row) => row.children[2]); },
    matches: () => false,
    classList: { toggle() {} },
    style: { setProperty() {} },
  });
  const $ = (id) => {
    if (!elements.has(id)) elements.set(id, element());
    return elements.get(id);
  };
  const host = { key: "0:0", edits: [] };
  const patch = {
    instrument: { name: "Acid", macros: [{ name: "Brightness" }] },
    example: { automation: [{ target: "foo.x" }] },
  };
  const postMessage = async (command) => {
    if (command === "modules") return "[]";
    if (command === "programs") return "Acid\nFilterless acid";
    if (command === "state") return host.key + " 0 0 0 0 0 0 0.8";
    if (command === "read " + host.key) return JSON.stringify(patch);
    host.edits.push(command);
    return "";
  };
  const listeners = {};
  const window = {
    webkit: { messageHandlers: { synth: { postMessage } } },
    addEventListener(name, fn) { listeners[name] = fn; },
  };
  let poll;
  await runInNewContext(source, {
    window, document: window, $, element,
    Option: class { constructor(label, value) { this.value = value; } },
    builder: () => (p) => { host.inspected = p; },
    setTimeout: (callback) => { poll = callback; },
  });
  await new Promise(setImmediate);
  return { $, host, listeners, poll, slider: $("macros").querySelectorAll()[0] };
}

test("a new instance shows Acid and edits live settings without losing example automation", async () => {
  const { $, host } = await editor();
  assert.equal($("program").value, "0");
  assert.equal($("program").children.at(-1).disabled, true);
  assert.equal(host.inspected.performance.automation, undefined);
  $("instrument-name").onchange({ target: { value: "Edited" } });
  assert.equal(JSON.parse($("patch").value).performance.automation[0].target, "foo.x");
});

test("host changes protect a draft and disable stale sliders even on the same factory index", async () => {
  const { $, host, slider, poll } = await editor();
  $("patch").value = "draft";
  $("patch").oninput();
  host.key = "0:116";
  await poll();
  assert.equal($("patch").value, "draft");
  assert.ok(slider.disabled && $("apply").disabled);
  await $("revert").onclick();
  assert.equal($("program").value, "0");
  assert.equal($("program").children.at(-1).disabled, false);
  assert.equal($("macros").querySelectorAll()[0].disabled, false);
  host.key = "116:116";
  await poll();
  assert.equal($("program").value, "custom");
});

test("a cancelled drag ends once and a keyboard edit does not start a drag", async () => {
  const { slider, listeners, host } = await editor();
  slider.onpointerdown();
  slider.valueAsNumber = .5;
  slider.oninput();
  listeners.pointercancel();
  listeners.blur();
  slider.valueAsNumber = .25;
  slider.oninput();
  assert.deepEqual(host.edits, ["begin 0:0 1", "set 0:0 1 0.5", "end", "set 0:0 1 0.25"]);
});
