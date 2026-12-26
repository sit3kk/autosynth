import assert from "node:assert/strict";
import { resolveObjectURL } from "node:buffer";
import { readFile } from "node:fs/promises";
import test from "node:test";
import { pack } from "../page/link.js";
import { starter } from "../page/preset.js";

// Exercise the page's event handlers. The worker here accepts the starter
// synth and refuses unfinished JSON. builder.mjs tests the real renderer.
const wasm = await readFile(new URL("../dist/autosynth.wasm", import.meta.url));
const { instance: { exports: engine } } = await WebAssembly.instantiate(wasm);
const answer = () => JSON.parse(Buffer.from(engine.memory.buffer, engine.text(), engine.text_len()));
engine.list_modules();
const modules = answer();
engine.list_presets();
const bass = answer().find((p) => p.id === "pulse_bass");
const track = ["one", "two"].map((id) => ({
  id, gain_db: 0, patch: { performance: { beats: 4, bpm: 120, notes: [{ bar: 0, beat: 0 }] } },
}));
globalThis.fetch = async () => ({ ok: true, arrayBuffer: () => wasm, json: () => track });
globalThis.Worker = class {
  postMessage({ call, input }) {
    let answer;
    if (call === "list_presets") {
      const { patch: { instrument, performance: example } } = starter();
      answer = ["acid", "lead"].map((id) => ({ id, kind: "synth", file: { about: id, instrument, example } }));
      answer.push(bass);
    } else if (call === "list_modules") {
      answer = modules;
    } else {
      try {
        JSON.parse(new TextDecoder().decode(input));
        answer = { left: new Float32Array(1), right: new Float32Array(1), seconds: 1, loudness_lufs: null, peak_dbfs: null, notices: [] };
      } catch {
        answer = { issues: [] };
      }
    }
    this.onmessage({ data: { answer } });
  }
  terminate() {}
};
globalThis.AudioContext = class { currentTime = 0; resume() {} };
globalThis.GainNode = globalThis.DynamicsCompressorNode = class {
  gain = { cancelScheduledValues() {}, setTargetAtTime() {} };
  connect(to) { return to; }
};
const playing = new Set();
globalThis.AudioBufferSourceNode = class extends GainNode {
  constructor(context, options) { super(); Object.assign(this, options); }
  start() { playing.add(this); }
  stop() { playing.delete(this); }
};
globalThis.requestAnimationFrame = globalThis.cancelAnimationFrame = () => {};
globalThis.AudioBuffer = class { duration = 1; copyToChannel() {} };
globalThis.ResizeObserver = globalThis.IntersectionObserver = class { observe() {} };
globalThis.matchMedia = () => ({ matches: false });
globalThis.window = globalThis;
globalThis.navigator ??= {}; // Node has one from version 21.

globalThis.Option = class {
  constructor(text, value) { this.text = text; this.value = String(value); }
};

function element(tag) {
  const attrs = new Map();
  return {
    tag, children: [], style: { setProperty() {} }, dataset: {}, classList: { toggle() {}, add() {} }, value: "",
    addEventListener(type, fn) { this[type] = fn; },
    replaceChildren(...items) { this.children = items; },
    contains(el) { return this.children.includes(el); },
    querySelector(selector) {
      if (selector === "use") return element("use");
      return this.children.find((el) => el.getAttribute(selector.split("=")[0].slice(1)) === "true");
    },
    querySelectorAll(selector) {
      return this.children.flatMap((el) => [
        ...(selector.split(",").includes(el.tag) ? [el] : []),
        ...(el.querySelectorAll?.(selector) ?? []),
      ]);
    },
    append(...items) { this.children.push(...items); },
    prepend(item) { this.children.unshift(item); },
    add(item) { this.append(item); },
    setAttribute(k, v) { attrs.set(k, String(v)); },
    getAttribute(k) { return attrs.get(k); },
    removeAttribute(k) { attrs.delete(k); },
    click() { if (this.download) document.download = this; else this.onclick?.(); },
    focus() { document.activeElement = this; },
    select() {},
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
  const events = new EventTarget();
  let entry;
  const go = (hash, state = null) => {
    location.hash = hash;
    entry = { href: location.href, state };
    return onhashchange();
  };
  const prompts = [];
  Object.assign(globalThis, {
    document: { getElementById: get, createElement: element, createElementNS: (_, tag) => element(tag), querySelectorAll: () => [] },
    location: new URL(`https://example.org/synth/?test${hash}`), scrollX: 0, scrollY: 0,
    history: {
      get state() { return entry?.href === location.href ? entry.state : null; },
      replaceState(state, _, url) {
        location.href = new URL(url, location).href;
        entry = { href: location.href, state };
      },
    },
    addEventListener: events.addEventListener.bind(events), dispatchEvent: events.dispatchEvent.bind(events),
    confirm: (question) => { prompts.push(question); return accept; },
  });
  Object.defineProperty(globalThis, "localStorage", { configurable: true, get: () => store });
  await import(`../page/app.js?visit=${visit++}`);
  if (hash === "#track") assert.equal(get("track").hidden, false);
  else assert.match(get("status").textContent, /^(Rendered|There is no sound yet)/);
  const input = (id, value) => {
    get(id).value = value;
    get(id).oninput?.();
  };
  const warned = () => {
    const event = new Event("beforeunload", { cancelable: true });
    Object.defineProperty(event, "returnValue", { writable: true });
    events.dispatchEvent(event);
    return Boolean(event.defaultPrevented && event.returnValue);
  };
  return { get, input, prompts, warned, store, go };
}

test.beforeEach((t) => t.mock.timers.enable({ apis: ["setTimeout"] }));

const settled = () => new Promise(setImmediate);

// track.js installs its handlers once, on the first document.
test("leaving either view stops even pending playback, and each player stops the other", async () => {
  const { get, go } = await page();
  get("play").click();
  assert.equal(playing.size, 1);
  await go("#track");
  assert.equal(playing.size, 0);
  get("track-play").click();
  await go("#preset=acid");
  await settled();
  assert.equal(playing.size, 0);

  await go("#track");
  get("track-play").click();
  assert.equal(playing.size, track.length);
  // Invoke the other handler directly to exercise mutual exclusion separately.
  get("play").click();
  assert.equal(playing.size, 1);
  get("track-play").click();
  assert.equal(playing.size, track.length);
  await go("#preset=acid");
  assert.equal(playing.size, 0);
  get("next").click();
  get("play").click();
  await go("#track");
  await settled();
  assert.equal(playing.size, 0);
});

test("choosing a preset fills the builder immediately and exports just the waveform change", async (t) => {
  const { get, prompts, warned } = await page();
  const nodes = () => get("nodes").querySelectorAll("button");
  const waves = () => get("parameters").children[0].children[0].children;
  const pressed = (buttons) => buttons.filter((b) => b.getAttribute("aria-pressed") === "true");
  nodes().find((b) => b.value === "env").click();
  get("groups").children.find((b) => b.textContent === "Bass").click();
  get("presets").children[0].click();
  assert.equal(get("presets").children[0].getAttribute("aria-current"), "true");
  assert.equal(get("builder").inert, false);
  const { instrument, about } = bass.file;
  assert.equal(get("instrument-name").value, instrument.name);
  assert.equal(get("description").value, about);
  // The display follows the sound. The patch keeps the preset's exact order.
  assert.deepEqual(nodes().map((b) => b.value), ["a", "sub", "filt", "vca", "room", "lim", "fenv", "env", "wander"]);
  assert.deepEqual(JSON.parse(get("patch").value).instrument, instrument);
  assert.deepEqual(pressed(nodes()).map((b) => b.value), ["a"]);
  assert.deepEqual(pressed(waves()).map((b) => b.textContent), ["Pulse"]);
  assert.ok(get("edited").hidden);
  assert.equal(warned(), false);
  await settled();
  get("play").click();
  nodes().find((b) => b.value === "wander").click();
  const shape = get("parameters").children.find((row) => row.children[0].textContent === "Shape");
  assert.equal(shape.children[1].value, "smooth_random");
  nodes().find((b) => b.value === "env").click();
  const attack = get("parameters").children.find((row) => row.children[0].textContent === "Attack");
  assert.equal(Number(attack.children[1].children[1].value), 2);
  nodes()[0].click();
  waves().find((b) => b.textContent === "Triangle").click();
  assert.equal(get("edited").hidden, false);
  assert.ok(warned());
  t.mock.timers.tick(200);
  await settled();
  assert.equal(get("export").disabled, false);
  get("export").click();
  const expected = structuredClone(bass.file);
  expected.instrument.voice_nodes[0].params.wave = "triangle";
  assert.deepEqual(JSON.parse(await resolveObjectURL(document.download.href).text()), expected);
  assert.equal(warned(), false);
  assert.equal(get("edited").hidden, false);
  get("reset").click();
  assert.ok(get("edited").hidden);
  assert.deepEqual(pressed(waves()).map((b) => b.textContent), ["Pulse"]);
  get("previous").click();
  assert.equal(get("description").value, "lead");
  nodes().find((b) => b.value === "env").click();
  get("next").click();
  assert.deepEqual(pressed(nodes()).map((b) => b.value), ["a"]);
  assert.deepEqual(prompts, []);
  await settled();
});

test("the chain follows summed inputs and shared effects even in reverse file order", async () => {
  const { get, input } = await page({ hash: "#preset=pulse_bass" });
  const patch = JSON.parse(get("patch").value);
  const { voice_nodes, shared_nodes } = patch.instrument;
  voice_nodes.reverse();
  shared_nodes.reverse();
  input("patch", JSON.stringify(patch));
  await get("render").onclick();
  const buttons = get("nodes").querySelectorAll("button");
  assert.deepEqual(get("nodes").children.map((el) => el.tag === "h3" ? el.textContent : [el.value, el.dataset.step]), [
    "Voice · each note", ["sub", "1"], ["a", "1"], ["filt", "2"], ["vca", "3"],
    "Shared · all notes", ["room", "1"], ["lim", "2"],
    "Controls and other sources · voice", ["wander", undefined], ["env", undefined], ["fenv", undefined],
  ]);
  assert.deepEqual(buttons.slice(-3).map((b) => b.textContent), ["LFO", "Envelope (ADSR)", "Envelope (ADSR)"]);
  buttons[2].click();
  assert.deepEqual(buttons.filter((b) => b.getAttribute("aria-pressed") === "true").map((b) => b.value), ["filt"]);
});

test("a voice bus reaches the shared output while a modulation-only oscillator stays separate", async () => {
  const { get, input } = await page();
  const patch = starter().patch;
  const ins = patch.instrument;
  ins.voice_nodes.unshift({ id: "mod", type: "osc" }, { id: "sub", type: "osc" });
  ins.voice_buses = { low: "sub" };
  ins.modulation = [{ from: "mod", to: "filter.cutoff_hz", amount: 0.1 }];
  ins.shared_nodes = [{ id: "end", type: "limiter", inputs: { in: ["voices", { from: "voices.low", gain_db: -6 }] } }];
  ins.out = "end";
  input("patch", JSON.stringify(patch));
  await get("render").onclick();
  const buttons = get("nodes").querySelectorAll("button");
  assert.deepEqual(buttons.map((b) => b.value), ["sub", "osc", "filter", "amp", "end", "mod", "env"]);
  assert.deepEqual(buttons.map((b) => b.dataset.step), ["1", "1", "2", "3", "1", undefined, undefined]);
});

test("the main choice, explicit settings, macro targets and modulation come first", async () => {
  const { get, input } = await page({ hash: "#preset=pulse_bass" });
  const patch = JSON.parse(get("patch").value);
  patch.instrument.voice_nodes[0].params = { clean: false, tune_st: 0 };
  input("patch", JSON.stringify(patch));
  await get("render").onclick();
  const label = (row) => row.children[0].getAttribute("aria-label") ?? row.children[0].textContent;
  const rows = () => get("parameters").children;
  assert.deepEqual(rows().slice(0, -1).map(label), ["Wave", "Tuning", "Width", "Clean"]);
  const more = rows().at(-1);
  assert.equal(more.tag, "details");
  assert.equal(more.open, false);
  assert.equal(label(more), "More settings (13)");
  assert.deepEqual(more.children[1].children.map(label), [
    "Fine tune", "Ratio", "Fixed pitch", "PM depth", "Feedback", "FM depth", "Sync",
    "Phase mode", "Phase", "Unison", "Detune", "Spread", "Drift",
  ]);
  get("nodes").children.find((b) => b.value === "filt").click();
  assert.deepEqual(rows().map(label), [
    "Circuit", "Cutoff · Brightness", "Resonance", "Drive · Grit", "Bass keep", "More settings (1)",
  ]);
});

test("editing a setting under More settings keeps its place through render and saves it", async (t) => {
  const { get } = await page();
  const more = () => get("parameters").children.at(-1);
  const tune = () => more().children[1].children[0].children[1].children[1];
  assert.equal(more().children[0].textContent, "More settings (16)");
  more().open = true;
  const field = tune();
  assert.equal(field.getAttribute("aria-label"), "Tuning");
  field.focus();
  field.reportValidity = () => true;
  field.valueAsNumber = -7;
  field.onchange();
  assert.equal(get("export").disabled, true);
  t.mock.timers.tick(200);
  await settled();
  assert.equal(more().open, true);
  assert.equal(more().children[0].textContent, "More settings (16)");
  assert.equal(tune().value, -7);
  assert.equal(document.activeElement, tune());
  assert.equal(get("export").disabled, false);
  get("export").click();
  const expected = starter().patch.instrument;
  expected.voice_nodes[0].params.tune_st = -7;
  assert.deepEqual(JSON.parse(await resolveObjectURL(document.download.href).text()).instrument, expected);
  get("nodes").querySelectorAll("button")[1].click();
  get("nodes").querySelectorAll("button")[0].click();
  assert.equal(tune().value, -7);
});

test("a synth without macros points to the selected module", async () => {
  const { get, input } = await page();
  assert.ok(get("no-macros").hidden);
  const patch = starter().patch;
  delete patch.instrument.macros;
  input("patch", JSON.stringify(patch));
  await get("render").onclick();
  assert.equal(get("macros").children.length, 0);
  assert.equal(get("no-macros").hidden, false);
  get("show-modules").click();
  assert.ok(get("studio").open);
  assert.equal(document.activeElement.value, "osc");
});

test("modulation is named on plain and macro settings and the JSON note follows the module", async () => {
  const { get, input } = await page({ hash: "#preset=pulse_bass" });
  const select = (id) => get("nodes").children.find((b) => b.value === id).click();
  const note = (label) => get("parameters").children.find((row) => row.children[0].textContent === label).children.at(-1).textContent;
  assert.match(note("Width"), /Modulated by wander/);
  select("filt");
  assert.match(note("Cutoff · Brightness"), /fenv, note.velocity, wander/);
  for (const id of ["wander", "room", "vca"]) {
    select(id);
    assert.equal(get("complex").hidden, false);
  }
  select("a");
  const patch = JSON.parse(get("patch").value);
  patch.instrument.modulation[2].from = "note.random";
  input("patch", JSON.stringify(patch));
  await get("render").onclick();
  assert.match(note("Width"), /Modulated by note.random/);
  const custom = starter().patch;
  custom.instrument.voice_nodes[0] = { id: "osc", type: "wavetable", params: { frames: [{ tilt_db: -6 }] } };
  input("patch", JSON.stringify(custom));
  await get("render").onclick();
  assert.equal(get("complex").hidden, false);
  assert.match(note("Bank"), /frames.*JSON/);
});

test("track, shared patch and history entries follow the view without replacing unsaved edits", async () => {
  const { get, input, go, prompts, warned } = await page({ hash: "#track" });
  function visible(id, link, title) {
    assert.equal(get(id).hidden, false);
    assert.equal(get(id === "track" ? "synth" : "track").hidden, true);
    assert.equal(get(link).getAttribute("aria-current"), "page");
    assert.equal(get(link === "example-link" ? "synth-link" : "example-link").getAttribute("aria-current"), undefined);
    assert.equal(document.activeElement, get(id));
    assert.match(document.title, title);
  }
  visible("track", "example-link", /Example/);
  const shared = starter().patch;
  shared.instrument.name = "Shared sound";
  const hash = `#patch=${await pack(shared)}`;
  await go(hash);
  visible("synth", "synth-link", /Synth/);
  assert.equal(get("name").textContent, "Shared sound");
  const first = history.state;
  await go("#track");
  await go(get("synth-link").href);
  await go("#preset=pulse_bass");
  assert.equal(get("name").textContent, "Pulse bass");
  const latest = history.state;
  input("patch", "{unfinished");
  assert.equal(get("edited").hidden, false);
  await go("#track");
  visible("track", "example-link", /Example/);
  await go(hash, first); // Back to an older visit to Synth.
  visible("synth", "synth-link", /Synth/);
  assert.equal(location.hash, "#preset=pulse_bass");
  await go("#track");
  await go("#preset=pulse_bass", latest);
  assert.equal(get("patch").value, "{unfinished");
  assert.ok(warned());
  assert.deepEqual(prompts, []);
});

test("every replacement asks even after leaving the builder for Example", async () => {
  const { get, input, prompts } = await page();
  input("description", "mine");
  location.hash = "#track";
  await onhashchange();
  assert.ok(get("synth").hidden);
  location.hash = get("synth-link").href;
  await onhashchange();
  assert.equal(prompts.length, 0);
  get("file").files = [{ text: () => JSON.stringify(starter().patch) }];
  for (const action of [get("previous").onclick, get("next").onclick, get("presets").children[1].onclick,
    get("reset").onclick, get("new").onclick, get("file").onchange]) {
    prompts.length = 0;
    await action();
    assert.equal(prompts.length, 1);
    assert.equal(get("description").value, "mine");
  }
});

test("a file finishing in Example leaves the track address and focus alone", async () => {
  const { get, go, prompts } = await page();
  get("file").files = [{ text: () => JSON.stringify(bass.file) }];
  get("file").onchange();
  await go("#track");
  await settled();
  assert.equal(location.hash, "#track");
  assert.equal(document.activeElement, get("track"));
  await go(get("synth-link").href);
  assert.equal(get("instrument-name").value, bass.file.instrument.name);
  assert.equal(location.hash, "");
  assert.deepEqual(prompts, []);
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
