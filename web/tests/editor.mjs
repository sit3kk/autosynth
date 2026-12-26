import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import test from "node:test";
import { pack } from "../page/link.js";
import { starter } from "../page/preset.js";

// Exercise the page's event handlers. The worker here accepts the starter
// synth and refuses unfinished JSON. builder.mjs tests the real renderer.
const wasm = await readFile(new URL("../dist/autosynth.wasm", import.meta.url));
globalThis.fetch = async () => ({ ok: true, arrayBuffer: () => wasm, json: () => [] });
globalThis.Worker = class {
  postMessage({ call, input }) {
    let answer;
    if (call === "list_presets") {
      const { patch: { instrument, performance: example } } = starter();
      answer = ["acid", "lead"].map((id) => ({ id, kind: "synth", file: { about: id, instrument, example } }));
    } else if (call === "list_modules") {
      answer = [{ type: "osc", params: [] }];
    } else {
      try {
        JSON.parse(new TextDecoder().decode(input));
        answer = { left: [], seconds: 1, loudness_lufs: null, peak_dbfs: null, notices: [] };
      } catch {
        answer = { issues: [] };
      }
    }
    this.onmessage({ data: { answer } });
  }
};
globalThis.AudioBuffer = class { copyToChannel() {} };
globalThis.ResizeObserver = globalThis.IntersectionObserver = class { observe() {} };
globalThis.matchMedia = () => ({ matches: false });
globalThis.window = globalThis;

function element() {
  return {
    children: [], style: { setProperty() {} }, dataset: {}, classList: { toggle() {} }, value: "",
    addEventListener(type, fn) { this[type] = fn; },
    replaceChildren(...items) { this.children = items; },
    querySelector: element, querySelectorAll: () => [], getBoundingClientRect: () => ({}),
    append(...items) { this.children.push(...items); },
    setAttribute() {}, after() {}, remove() {}, click() {}, focus() {}, select() {},
  };
}

function storage() {
  const values = new Map();
  return {
    values,
    getItem: (key) => values.get(key) ?? null,
    setItem: (key, value) => values.set(key, value),
    removeItem: (key) => values.delete(key),
  };
}

let visit = 0;
async function page({ hash = "#preset=acid", store = storage(), accept = false } = {}) {
  const fields = new Map();
  const get = (id) => {
    if (!fields.has(id)) fields.set(id, element());
    return fields.get(id);
  };
  get("builder").hidden = true;
  const events = {};
  const prompts = [];
  Object.assign(globalThis, {
    document: { getElementById: get, createElement: element, querySelectorAll: () => [] },
    location: new URL(`https://example.org/synth/?test${hash}`), scrollX: 0, scrollY: 0,
    history: { replaceState: (_, __, url) => (location.href = new URL(url, location).href) },
    addEventListener: (type, fn) => (events[type] = fn),
    confirm: (question) => { prompts.push(question); return accept; },
  });
  Object.defineProperty(globalThis, "localStorage", { configurable: true, get: () => store });
  await import(`../page/app.js?visit=${visit++}`);
  assert.match(get("status").textContent, /^(Rendered|There is no sound yet)/);
  const input = (id, value) => {
    get(id).value = value;
    get(id).oninput?.();
  };
  const warned = () => {
    const event = { preventDefault() { this.prevented = true; } };
    events.beforeunload?.(event);
    return Boolean(event.prevented && event.returnValue);
  };
  return { get, input, prompts, warned, store };
}

test.beforeEach((t) => t.mock.timers.enable({ apis: ["setTimeout"] }));

test("every replacement asks even with the builder closed", async () => {
  const { get, input, prompts } = await page();
  get("build").onclick();
  input("description", "mine");
  get("build").onclick();
  assert.ok(get("builder").hidden);
  get("browser").beforetoggle({ newState: "open" });
  get("file").files = [{ text: () => JSON.stringify(starter().patch) }];
  for (const action of [get("previous").onclick, get("next").onclick, get("presets").children[1].onclick,
    get("reset").onclick, get("new").onclick, get("file").onchange]) {
    prompts.length = 0;
    await action();
    assert.equal(prompts.length, 1);
    assert.equal(get("description").value, "mine");
  }
});

test("refusing a hash change restores the address once and keeps unfinished JSON", async () => {
  const { get, input, prompts } = await page();
  input("patch", "{");
  for (const hash of ["#preset=lead", `#patch=${await pack(starter().patch)}`]) {
    prompts.length = 0;
    location.hash = hash;
    await onhashchange();
    assert.equal(location.hash, "#preset=acid");
    await onhashchange();
    assert.equal(prompts.length, 1);
    assert.equal(get("patch").value, "{");
  }
});

test("beforeunload follows edits, undo and both downloads, including a pending name", async (t) => {
  const { get, input, warned, store, prompts } = await page();
  assert.equal(warned(), false);
  input("instrument-name", "mine");
  assert.ok(warned());
  assert.equal(store.values.size, 1);
  get("instrument-name").onchange();
  get("export").onclick();
  assert.equal(warned(), false);
  assert.equal(store.values.size, 0);
  input("description", "different");
  assert.ok(warned());
  input("description", "acid");
  assert.equal(warned(), false);
  input("patch", "{");
  assert.ok(warned());
  input("patch", "{changed");
  get("save").onclick();
  t.mock.timers.tick(1000);
  assert.equal(warned(), false);
  assert.equal(store.values.size, 0);
  get("reset").onclick();
  assert.equal(prompts.length, 0);
});

test("restore is a choice even with a link, and a restored draft is still unsaved", async (t) => {
  const { input, store } = await page();
  input("instrument-name", "Draft name");
  input("description", "from yesterday");
  input("patch", "{unfinished");
  assert.equal(store.values.size, 0);
  t.mock.timers.tick(1000);
  assert.equal(store.values.size, 1);
  const restored = await page({ hash: "#preset=lead", store, accept: true });
  assert.equal(restored.prompts.length, 1);
  assert.equal(restored.get("instrument-name").value, "Draft name");
  assert.equal(restored.get("description").value, "from yesterday");
  assert.equal(restored.get("patch").value, "{unfinished");
  assert.ok(restored.warned());
  const linked = await page({ hash: "#preset=lead", store });
  assert.equal(linked.prompts.length, 1);
  assert.equal(linked.get("description").value, "lead");
  assert.equal(linked.warned(), false);
  assert.equal(store.values.size, 0);
});

test("failed open keeps the draft, confirmed navigation drops it and cancels pending writes", async (t) => {
  const { input, get, store, warned } = await page({ accept: true });
  input("description", "keep");
  t.mock.timers.tick(1000);
  get("file").files = [{ text: () => "{" }];
  get("file").onchange();
  await Promise.resolve();
  assert.ok(get("file-error").textContent);
  assert.equal(store.values.size, 1);
  input("description", "keep too");
  location.hash = "#preset=lead";
  await onhashchange();
  t.mock.timers.tick(1000);
  assert.equal(get("description").value, "lead");
  assert.equal(warned(), false);
  assert.equal(store.values.size, 0);
});

test("a malformed draft or unavailable storage cannot prevent editing and saving", async (t) => {
  const fail = () => { throw new Error("storage unavailable"); };
  for (const value of ["{", '{"text":42,"name":"","about":""}', null]) {
    const store = { getItem: value ? () => value : fail, setItem: fail, removeItem: fail };
    const { get, input, prompts, warned } = await page({ store });
    assert.equal(prompts.length, 0);
    assert.equal(get("description").value, "acid");
    input("description", "new");
    t.mock.timers.tick(1000);
    assert.ok(warned());
    get("save").onclick();
    assert.equal(warned(), false);
  }
});

test("a slider writes a draft without opening the builder and refusal restores a hashless address", async (t) => {
  const { get, prompts, store } = await page({ hash: "" });
  const before = location.href;
  const tempo = get("shape").children[0].children.find((el) => el.type === "range");
  tempo.value = "100";
  tempo.oninput();
  t.mock.timers.tick(1000);
  assert.equal(store.values.size, 1);
  location.hash = "#preset=lead";
  await onhashchange();
  assert.equal(location.href, before);
  assert.equal(prompts.length, 1);
  assert.equal(JSON.parse(get("patch").value).performance.bpm, 100);
});

test("opening a file cannot overwrite a name edited while the file was being read", async () => {
  const { get, warned, prompts } = await page();
  get("file").files = [{ text: () => JSON.stringify(starter().patch) }];
  get("file").onchange();
  get("instrument-name").value = "still typing";
  await new Promise(setImmediate);
  get("next").onclick();
  assert.equal(prompts.length, 1);
  assert.equal(get("instrument-name").value, "still typing");
  assert.ok(warned());
});

test("saving in one tab leaves a newer draft from another tab alone", async (t) => {
  const first = await page();
  const { edits } = await import("../page/draft.js");
  let about = "acid";
  const second = edits(() => ({ text: first.get("patch").value, name: "New synth", about }));
  first.input("description", "first");
  t.mock.timers.tick(1000);
  about = "second";
  second.changed();
  t.mock.timers.tick(1000);
  assert.ok(first.warned());
  first.get("save").onclick();
  const restored = await page({ store: first.store, accept: true });
  assert.equal(restored.get("description").value, "second");
  assert.ok(restored.warned());
});

test("even empty fields in a restored draft are unsaved", async () => {
  const { input, warned, store } = await page();
  input("instrument-name", "");
  input("description", "");
  input("patch", "");
  assert.ok(warned());
  const restored = await page({ store, accept: true });
  assert.equal(restored.get("patch").value, "");
  assert.ok(restored.warned());
});
