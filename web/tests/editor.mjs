import assert from "node:assert/strict";
import { resolveObjectURL } from "node:buffer";
import { readFile } from "node:fs/promises";
import test from "node:test";
import { open, pack } from "../page/link.js";
import { effects, questions } from "../page/recipe.js";
import { starter } from "./fixtures/starter.js";

// Exercise the page's event handlers. The worker here accepts the starter
// synth and refuses unfinished JSON. builder.mjs tests the real renderer.
const wasm = await readFile(new URL("../dist/autosynth.wasm", import.meta.url));
const { instance: { exports: engine } } = await WebAssembly.instantiate(wasm);
const answer = () => JSON.parse(Buffer.from(engine.memory.buffer, engine.text(), engine.text_len()));
engine.list_modules();
const modules = answer();
engine.list_presets();
const answerList = answer();
const preset = (id) => answerList.find((p) => p.id === id);
const bass = preset("pulse_bass");
const format = await readFile(new URL("../dist/format.md", import.meta.url), "utf8");
const track = ["one", "two"].map((id) => ({
  shape: "0z",
  id, name: id, gain_db: 0, patch: { instrument: starter().patch.instrument, performance: { beats: 4, bpm: 120, notes: [{ bar: 0, beat: 0 }] } },
}));
let renders = 0;
const requests = [];
globalThis.fetch = async (url) => {
  requests.push(url);
  if (url === "format.md") return { ok: true, text: () => format };
  return { ok: true, arrayBuffer: () => wasm, json: () => track };
};
globalThis.Worker = class {
  postMessage({ call, input, checkOnly }) {
    let answer;
    if (call === "list_presets") {
      const { patch: { instrument, performance: example } } = starter();
      answer = ["acid", "lead"].map((id) => ({ id, kind: "synth", file: { about: id, instrument, example } }));
      answer.push(bass);
    } else if (call === "list_modules") {
      answer = modules;
    } else if (checkOnly) {
      const at = engine.input(input.length);
      new Uint8Array(engine.memory.buffer, at, input.length).set(input);
      engine.render();
      answer = JSON.parse(Buffer.from(engine.memory.buffer, engine.text(), engine.text_len()));
    } else {
      try {
        renders++;
        const patch = JSON.parse(new TextDecoder().decode(input));
        if (!patch?.instrument || !patch.performance) throw new Error("Missing instrument or performance");
        answer = { left: new Float32Array(1), right: new Float32Array(1), seconds: 1, loudness_lufs: null, peak_dbfs: null, notices: [] };
      } catch {
        answer = { issues: [] };
      }
    }
    this.onmessage({ data: { answer } });
  }
  terminate() {}
};
let woken = 0;
globalThis.AudioContext = class {
  currentTime = 0;
  resume() { woken++; }
  suspend() {}
  close() {}
};
globalThis.GainNode = globalThis.DynamicsCompressorNode = class {
  constructor(context, options) {
    this.gain = {
      value: options?.gain,
      cancelScheduledValues() {},
      setTargetAtTime(value) { this.value = value; },
      setValueAtTime(value) { this.value = value; return this; },
      linearRampToValueAtTime(value) { this.value = value; },
    };
  }
  connect(to) { this.output = to; return to; }
};
const playing = new Set();
globalThis.AudioBufferSourceNode = class extends GainNode {
  constructor(context, options) { super(); Object.assign(this, options); }
  start() { playing.add(this); }
  stop() { playing.delete(this); }
};
globalThis.requestAnimationFrame = globalThis.cancelAnimationFrame = () => {};
globalThis.AudioBuffer = class { duration = 100; copyToChannel() {} };
globalThis.ResizeObserver = class { observe() {} };
globalThis.matchMedia = () => ({ matches: false });
globalThis.window = globalThis;

globalThis.Option = class {
  constructor(text, value) { this.text = text; this.value = String(value); }
};

function element(tag) {
  const attrs = new Map();
  const classes = new Set();
  return {
    tag, children: [], style: { setProperty(k, v) { this[k] = v; } }, dataset: {},
    classList: {
      add(key) { classes.add(key); },
      remove(key) { classes.delete(key); },
      contains(key) { return classes.has(key); },
      toggle(key, on) { if (on) classes.add(key); else classes.delete(key); },
    }, value: "",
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
    scrollIntoView() { this.scrolled = true; },
    select() {},
    showModal() { this.open = true; },
    close() { this.open = false; this.onclose(); },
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
  playing.clear(); // What an earlier page left on.
  const fields = new Map();
  const get = (id) => {
    if (!fields.has(id)) {
      const field = fields.get("wish")?.querySelectorAll("input,select").find((el) => el.id === id);
      fields.set(id, field ?? element());
    }
    return fields.get(id);
  };
  const events = new EventTarget();
  get.events = events;
  let entry;
  const stack = [];
  const go = (hash, state = null) => {
    location.hash = hash;
    entry = { href: location.href, state };
    return onhashchange();
  };
  const prompts = [];
  Object.assign(globalThis, {
    document: {
      hidden: false, addEventListener: events.addEventListener.bind(events),
      getElementById: get, querySelector: () => null, createElement: element, createElementNS: (_, tag) => element(tag),
      querySelectorAll: (selector) => selector === ".slider" ? [...get("macros").children, ...get("shape").children] : [],
    },
    location: new URL(`https://example.org/synth/?test${hash}`), scrollX: 0, scrollY: 0,
    history: {
      get state() { return entry?.href === location.href ? entry.state : null; },
      pushState(state, title, url) {
        stack.push({ hash: location.hash, state: this.state });
        this.replaceState(state, title, url);
      },
      back() {
        const { hash, state } = stack.pop();
        return go(hash, state);
      },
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
  else if (hash === "#mcp") assert.equal(get("mcp").hidden, false);
  else if (get("refusal").children.length) {
    assert.equal(get("status").textContent, "Error");
    assert.ok(get("play").disabled);
  } else assert.equal(get("status").textContent, "Ready");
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
  /** Pastes into the JSON. Says whether the page took the text as a sound. */
  const paste = (text) => {
    let taken = false;
    get("patch").onpaste({ clipboardData: { getData: () => text }, preventDefault() { taken = true; } });
    return taken;
  };
  return { get, input, paste, prompts, warned, store, go };
}

test.beforeEach((t) => t.mock.timers.enable({ apis: ["setTimeout"] }));

const settled = () => new Promise(setImmediate);

const trackPlay = (get) => example(get).play;

const APPLY = { key: "Enter", ctrlKey: true, preventDefault() {} };

test("leaving either view stops even pending playback, and each player stops the other", async () => {
  const { get, go } = await page();
  get("play").click();
  assert.equal(playing.size, 1);
  await go("#track");
  assert.equal(playing.size, 0);
  trackPlay(get).click();
  await go("#preset=acid");
  await settled();
  assert.equal(playing.size, 0);

  await go("#track");
  trackPlay(get).click();
  assert.equal(playing.size, track.length);
  // Invoke the other handler directly to exercise mutual exclusion separately.
  get("play").click();
  assert.equal(playing.size, 1);
  trackPlay(get).click();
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
  assert.ok(get("edited").hidden); // The download holds it.
  get("reset").click();
  await settled();
  assert.ok(get("edited").hidden);
  assert.ok(get("reset").disabled);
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
  await get("patch").onkeydown(APPLY);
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
  await get("patch").onkeydown(APPLY);
  const buttons = get("nodes").querySelectorAll("button");
  assert.deepEqual(buttons.map((b) => b.value), ["sub", "osc", "filter", "amp", "end", "mod", "env"]);
  assert.deepEqual(buttons.map((b) => b.dataset.step), ["1", "1", "2", "3", "1", undefined, undefined]);
});

test("the main choice, explicit settings, macro targets and modulation come first", async () => {
  const { get, input } = await page({ hash: "#preset=pulse_bass" });
  const patch = JSON.parse(get("patch").value);
  patch.instrument.voice_nodes[0].params = { clean: false, tune_st: 0 };
  input("patch", JSON.stringify(patch));
  await get("patch").onkeydown(APPLY);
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
  await get("patch").onkeydown(APPLY);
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
  await get("patch").onkeydown(APPLY);
  assert.match(note("Width"), /Modulated by note.random/);
  const custom = starter().patch;
  custom.instrument.voice_nodes[0] = { id: "osc", type: "wavetable", params: { frames: [{ tilt_db: -6 }] } };
  input("patch", JSON.stringify(custom));
  await get("patch").onkeydown(APPLY);
  assert.equal(get("complex").hidden, false);
  assert.ok(!get("parameters").children.some((row) => row.children[0]?.textContent === "Bank")); // The frames replace it.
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

test("MCP opens without rendering and stops both players without dropping a draft", async () => {
  const before = renders;
  const { get, go, input, prompts } = await page({ hash: "#mcp" });
  assert.equal(renders, before);
  assert.equal(document.activeElement, get("mcp"));
  assert.equal(document.title, "MCP · autosynth");
  assert.equal(get("mcp-link").getAttribute("aria-current"), "page");
  assert.ok(get("synth").hidden && get("track").hidden);
  await go("#preset=pulse_bass");
  assert.ok(get("mcp").hidden);
  assert.equal(get("mcp-link").getAttribute("aria-current"), undefined);
  get("play").click();
  assert.equal(playing.size, 1);
  input("description", "my variation");
  await go("#mcp");
  assert.equal(playing.size, 0);
  assert.equal(get("synth-link").getAttribute("aria-current"), undefined);
  await go("#track");
  assert.ok(get("mcp").hidden);
  trackPlay(get).click();
  await settled();
  assert.equal(playing.size, track.length);
  await go("#mcp");
  assert.equal(playing.size, 0);
  assert.equal(get("example-link").getAttribute("aria-current"), undefined);
  await go(get("synth-link").href);
  assert.equal(location.hash, "#preset=pulse_bass");
  assert.equal(get("description").value, "my variation");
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
    get("create-open").onclick, get("file").onchange]) {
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

test("beforeunload follows edits, undo and the download, including a pending name", async (t) => {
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
  t.mock.timers.tick(1000);
  assert.ok(warned());
  assert.equal(store.values.size, 1);
  input("patch", JSON.stringify(starter().patch));
  await get("patch").onkeydown(APPLY);
  get("export").onclick();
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
  assert.equal(get("file-error").children[0].textContent, "Could not open this file");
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
    get("export").onclick();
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
  first.get("export").onclick();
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

function example(get) {
  return controls(get("examples").children[0]);
}

function controls(row) {
  const [bar, wave, progress, error, layers] = row.children;
  const [status, count, meter] = progress.children;
  const [play, words, time] = bar.children;
  const [title, about] = words.children;
  return { row, play, title, about, time, progress, count, meter, status, error, layers, canvas: wave.children[0], seek: wave.children[2] };
}

function layer(row) {
  const [lamp, about, wave] = row.children;
  const [canvas, head, seek] = wave.children;
  return { row, lamp, about, canvas, head, seek };
}

/** Renders the sounds without leaving them playing. */
async function render({ play }) {
  play.click();
  await settled();
  play.click();
  assert.equal(playing.size, 0);
}

test("Example shows the sounds at once and renders nothing until Play, even after visiting Synth", async () => {
  const { get, go } = await page();
  const before = renders;
  requests.length = 0;
  await go("#track");
  await settled();
  assert.equal(document.title, "Example · autosynth");
  assert.equal(get("examples").children.length, 1);
  const { play, title, about, time, progress, status, error, layers, seek } = example(get);
  assert.ok(about.textContent);
  assert.equal(seek.getAttribute("aria-label"), "Position in Breathtaking space");
  assert.equal(title.textContent, "Breathtaking space");
  const [{ patch: { performance: { beats, bpm } } }] = JSON.parse(await readFile(new URL("../page/track.json", import.meta.url)));
  const seconds = beats * 60 / bpm;
  assert.equal(time.textContent, Math.floor(seconds / 60) + ":" + String(Math.floor(seconds % 60)).padStart(2, "0"));
  assert.equal(play.getAttribute("aria-label"), "Play Breathtaking space");
  assert.equal(status.getAttribute("role"), "status");
  assert.equal(error.getAttribute("role"), "alert");
  assert.equal(layers.children.length, track.length);
  assert.ok(!layers.hidden);
  assert.ok(progress.hidden);
  assert.equal(status.textContent, "");
  assert.equal(renders, before);
  play.click();
  assert.equal(play.getAttribute("aria-label"), "Pause Breathtaking space");
  assert.equal(status.textContent, "Rendering the sounds in your browser");
  await settled();
  assert.equal(status.textContent, "");
  assert.equal(error.textContent, "");
  assert.equal(playing.size, track.length);
  play.click();
  assert.equal(playing.size, 0);
  await go("#preset=acid");
  await go("#track");
  await settled();
  assert.equal(renders - before, track.length);
  assert.deepEqual(requests, ["track.json"]);
});

test("every real sound has a switch, a description and a drawing, and nothing to unfold", async (t) => {
  const all = JSON.parse(await readFile(new URL("../page/track.json", import.meta.url)));
  t.mock.method(globalThis, "fetch", async () => ({ ok: true, json: () => all }));
  const { get } = await page({ hash: "#track" });
  await settled();
  const { play, layers } = example(get);
  const before = renders;
  assert.equal(layers.children.length, all.length);
  for (const [i, row] of layers.children.entries()) {
    const { name, about, shape } = all[i];
    const { lamp, about: words, canvas, head, seek } = layer(row);
    assert.equal(row.children.length, 3);
    assert.equal(lamp.textContent, name);
    assert.equal(lamp.getAttribute("role"), "switch");
    assert.equal(String(lamp.getAttribute("aria-checked")), "true");
    assert.ok(about);
    assert.match(shape, /^[0-9a-z]{200}$/);
    assert.equal(words.textContent, about);
    assert.equal(canvas.tag, "canvas");
    assert.equal(head.children[0].className, "playhead");
    assert.equal(seek.getAttribute("role"), "slider");
    assert.equal(seek.tabIndex, 0);
  }
  assert.equal(renders, before);
  play.click();
  await settled();
  assert.equal(renders - before, all.length);
  assert.equal(playing.size, all.length);
  play.click();
});

test("a switch turns its sound off and on in the mix, which stays through a seek, a pause and a visit to Synth", async () => {
  const { get, go } = await page({ hash: "#track" });
  const { row, play, layers } = example(get);
  await settled();
  await render({ play });
  const [a, b] = layers.children.map(layer);
  const mix = (...on) => {
    if (playing.size) assert.deepEqual([...playing].map((s) => s.output.gain.value), on.map(Number));
    assert.deepEqual([a, b].map((l) => !l.row.classList.contains("quiet")), on);
    assert.deepEqual([a, b].map((l) => String(l.lamp.getAttribute("aria-checked"))), on.map(String));
  };
  a.lamp.click();
  assert.equal(playing.size, 0);
  mix(false, true);
  play.click();
  assert.equal(playing.size, 2);
  mix(false, true);
  b.lamp.click();
  mix(false, false);
  a.lamp.click();
  mix(true, false);
  let prevented = false;
  b.seek.onkeydown({ key: "ArrowRight", preventDefault() { prevented = true; } });
  assert.ok(prevented);
  assert.equal(b.seek.getAttribute("aria-valuenow"), "5");
  assert.ok(row.classList.contains("positioned"));
  assert.equal(row.style["--at"], "5%");
  a.seek.onfocus();
  assert.equal(a.seek.getAttribute("aria-valuenow"), "5");
  mix(true, false);
  await go("#preset=acid");
  assert.equal(playing.size, 0);
  await go("#track");
  play.click();
  assert.equal(playing.size, 2);
  mix(true, false);
  b.lamp.click();
  mix(true, true);
  play.click();
  assert.equal(playing.size, 0);
});

test("the focused waveform follows playback of the example, both for the mix and for a layer", async (t) => {
  const { get } = await page({ hash: "#track" });
  const context = new AudioContext();
  t.mock.method(globalThis, "AudioContext", function () { return context; });
  let frame;
  t.mock.method(globalThis, "requestAnimationFrame", (fn) => { frame = fn; });
  const { play, seek, layers } = example(get);
  play.click();
  await settled();
  const lane = layer(layers.children[0]).seek;
  seek.focus();
  seek.onfocus();
  context.currentTime = 1.05;
  frame();
  assert.equal(seek.getAttribute("aria-valuetext"), "1.0 s");
  assert.equal(lane.getAttribute("aria-valuenow"), "0");
  lane.focus();
  lane.onfocus();
  context.currentTime = 2.05;
  frame();
  assert.equal(lane.getAttribute("aria-valuetext"), "2.0 s");
  assert.equal(seek.getAttribute("aria-valuetext"), "1.0 s");
  play.click();
});

test("switching off the sound that is waited for starts the rest", async (t) => {
  const { get } = await page({ hash: "#track" });
  const answers = [];
  t.mock.method(Worker.prototype, "postMessage", function ({ input }) {
    const { instrument } = JSON.parse(new TextDecoder().decode(input));
    answers.push([instrument, () => this.onmessage({ data: { answer: { left: new Float32Array(1), right: new Float32Array(1) } } })]);
  });
  const { play, layers } = example(get);
  play.click();
  await settled();
  const first = JSON.stringify(track[0].patch.instrument);
  const done = answers.findIndex(([i]) => JSON.stringify(i) === first);
  answers.splice(done, 1)[0][1]();
  await settled();
  assert.equal(playing.size, 0);
  layer(layers.children[1]).lamp.click();
  assert.equal(playing.size, 1);
  while (answers.length) {
    answers.shift()[1]();
    await settled();
  }
  assert.equal(playing.size, 2);
  play.click();
});

test("while an example renders, a bar counts its sounds and the pressed button shows that it waits", async (t) => {
  const { get } = await page({ hash: "#track" });
  const answers = [];
  t.mock.method(Worker.prototype, "postMessage", function () {
    answers.push(() => this.onmessage({ data: { answer: { left: new Float32Array(1), right: new Float32Array(1) } } }));
  });
  const { play, progress, count, meter, status, layers } = example(get);
  assert.ok(progress.hidden);
  play.click();
  assert.equal(progress.hidden, false);
  assert.equal(status.textContent, "Rendering the sounds in your browser");
  assert.ok(play.classList.contains("busy"));
  await settled();
  assert.deepEqual([meter.value, meter.max, count.textContent], [0, 2, "0 of 2"]);
  const waiting = () => layers.children.map((l) => l.classList.contains("waiting"));
  assert.deepEqual(waiting(), [true, true]);
  while (!meter.value) {
    answers.shift()();
    await settled();
  }
  assert.equal(count.textContent, "1 of 2");
  assert.ok(waiting().includes(false) && waiting().includes(true));
  assert.ok(play.classList.contains("busy"));
  while (answers.length) {
    answers.shift()();
    await settled();
  }
  assert.ok(progress.hidden);
  assert.deepEqual(waiting(), [false, false]);
  assert.equal(play.classList.contains("busy"), false);
  assert.equal(playing.size, 2);
  play.click();
});

test("an example that does not load says so, and opening the view or Play tries again", async (t) => {
  const fail = t.mock.method(globalThis, "fetch", async () => ({ ok: false, status: 404 }));
  const { get, go } = await page({ hash: "#track" });
  await settled();
  const { play, progress, status, error, layers } = example(get);
  assert.match(error.textContent, /track.json: 404/);
  play.click();
  await settled();
  assert.match(error.textContent, /track.json: 404/);
  assert.equal(status.textContent, "");
  assert.ok(progress.hidden);
  assert.match(play.getAttribute("aria-label"), /^Play /);
  assert.equal(playing.size, 0);
  fail.mock.restore();
  await go("#preset=acid");
  await go("#track");
  await settled();
  assert.equal(error.textContent, "");
  assert.equal(layers.children.length, track.length);
  play.click();
  await settled();
  assert.equal(playing.size, track.length);
  play.click();
});

test("two rows load separately and playing one cancels the other, even while pending", async () => {
  const { get } = await page({ hash: "#track" });
  const { examples } = await import("../page/track.js");
  const list = element("ul");
  const entry = { name: "Twice", about: "", seconds: 2, shape: "0z", file: "track.json" };
  const { show } = examples(list, [entry, entry], new Map(modules.map((m) => [m.type, m])));
  const [first, second] = list.children.map(controls);
  assert.equal(first.layers.children.length, 0);
  show();
  await settled();
  for (const { layers } of [first, second]) assert.equal(layers.children.length, track.length);
  second.play.click();
  first.play.click();
  await settled();
  assert.equal(playing.size, track.length);
  assert.match(second.play.getAttribute("aria-label"), /^Play /);
  assert.match(first.play.getAttribute("aria-label"), /^Pause /);
  second.play.click();
  assert.equal(playing.size, track.length);
  assert.match(first.play.getAttribute("aria-label"), /^Play /);
  second.play.click();
  assert.equal(playing.size, 0);
});

test("the arrows for the presets stand around Play, named for a screen reader", async () => {
  const html = await readFile(new URL("../page/index.html", import.meta.url), "utf8");
  const transport = html.split('<div class="transport">')[1].split("</div>")[0];
  assert.deepEqual([...transport.matchAll(/<button id="(\w+)"[^>]*aria-label="([^"]+)"/g)].map((m) => m.slice(1)),
    [["previous", "Previous preset"], ["play", "Play"], ["next", "Next preset"]]);
  assert.match(transport, /#i-previous[^]*#i-next/);
});

test("Example keeps the track address, strict policy and narrow layout with full-width waveforms", async () => {
  const html = await readFile(new URL("../page/index.html", import.meta.url), "utf8");
  assert.match(html, /href="#track">Example<\/a>/);
  assert.match(html, /<h2 id="track-title">Example<\/h2>/);
  assert.doesNotMatch(html, /Written by an agent|How it went|track-status|track-time/);
  assert.match(html, /content="default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; connect-src 'self'; worker-src 'self'; img-src 'self' data:; base-uri 'none'; form-action 'none'"/);
  const css = await readFile(new URL("../page/style.css", import.meta.url), "utf8");
  const narrow = css.split("@media (max-width: 40rem)").at(-1).split("@media")[0];
  assert.match(narrow, /\.layer \{[^}]*minmax\(0, 1fr\)/);
  assert.match(narrow, /\.layer \.wave \{[^}]*grid-column: 1 \/ -1/);
  assert.match(css, /\.layer \.wave \{[^}]*height: 2\.5rem/);
  assert.match(css, /button, \.loop \{[^}]*min-height: 2\.5rem/);
});

function clipboard(t) {
  const prior = Object.getOwnPropertyDescriptor(globalThis, "navigator");
  const clipboard = { writeText: async (text) => { clipboard.text = text; } };
  Object.defineProperty(globalThis, "navigator", { configurable: true, value: { clipboard } });
  t.after(() => {
    if (prior) Object.defineProperty(globalThis, "navigator", prior);
    else delete globalThis.navigator;
  });
  return clipboard;
}

test("MCP copies the displayed server URL and leaves it selectable without clipboard access", async (t) => {
  const html = await readFile(new URL("../page/index.html", import.meta.url), "utf8");
  assert.match(html, /id="mcp-link" href="#mcp">MCP<\/a>/);
  const { get, go } = await page({ hash: "#mcp" });
  const url = html.match(/<code id="mcp-url">([^<]+)<\/code>/)[1];
  assert.equal(url, "https://autosynth.autodeck.studio/mcp");
  get("mcp-url").textContent = url;
  const clip = clipboard(t);
  await get("copy-mcp").onclick();
  assert.equal(clip.text, url);
  assert.equal(get("mcp-copied").textContent, "Copied");
  await go("#synth");
  await go("#mcp");
  assert.equal(get("mcp-copied").textContent, "");
  clip.writeText = undefined;
  await get("copy-mcp").onclick();
  assert.match(get("mcp-copied").textContent, /copy.*manually/i);
  assert.equal(get("mcp-url").textContent, url);
});

test("the optional ChatGPT setup shows the public client ID and its exact redirect URL", async () => {
  const html = await readFile(new URL("../page/index.html", import.meta.url), "utf8");
  const guide = html.split("<h3>ChatGPT</h3>")[1].split("</section>")[0];
  assert.match(guide, /<details>\s*<summary>[^<]*CIMD/);
  assert.match(guide, /<code>autosynth-chatgpt<\/code>/);
  assert.match(guide, /client secret blank/);
  assert.match(guide, /<code>https:\/\/chatgpt\.com\/connector_platform_oauth_redirect<\/code>/);
});

test("Prompt template copies plain text and the live sound, then points to Paste reply", async (t) => {
  const { get, input } = await page();
  const clip = clipboard(t);
  const markup = '</textarea><img src=x onerror="bad()">';
  input("instrument-name", "Edited synth");
  input("description", "my sound");
  const patch = JSON.parse(get("patch").value);
  patch.performance.macros = { Brightness: 0.23 };
  input("patch", JSON.stringify(patch));
  requests.length = 0;
  await get("ask").onclick();
  assert.ok(get("agent").open);
  assert.ok(!get("preview").open);
  assert.deepEqual(get("role").children.map((o) => o.value), ["", "synth", "bass"]);
  assert.doesNotMatch(get("prompt").value, /^Role:|^Sound:|Edited synth/m);
  get("role").value = "bass";
  const fields = { "description-wish": markup, change: "gets darker",
    context: "110 BPM, F minor, F1–F2", avoid: "echoes", knobs: "Glow, Rust" };
  for (const [k, v] of Object.entries(fields)) input(k, v);
  get("wish").oninput();
  await get("copy-prompt").onclick();
  assert.equal(clip.text, get("prompt").value);
  assert.ok(get("agent").open);
  assert.match(get("prompt-status").textContent, /^Copied\..*Paste reply\.$/);
  assert.match(clip.text, /^Role: bass$/m);
  assert.ok(clip.text.includes(JSON.stringify(bass.file)));
  for (const value of Object.values(fields)) assert.ok(clip.text.includes(": " + value + "\n"));
  assert.equal(get("prompt").children.length, 0);
  await get("ask").onclick();
  assert.equal(get("description-wish").value, markup);
  assert.equal(get("start-current").textContent, "Change “Edited synth”");
  assert.ok(!get("role-field").hidden);
  get("starting-point").value = "current";
  get("wish").oninput();
  assert.ok(get("role-field").hidden);
  assert.equal(get("wish-label").textContent, "What should change?");
  assert.doesNotMatch(get("prompt").value, /^Role:|^Sound:|Design from scratch|different sound designs/m);
  assert.ok(get("prompt").value.includes("What to change: " + markup));
  await get("copy-prompt").onclick();
  const { about, instrument, example } = JSON.parse(clip.text.match(/^```json\n(.*)/m)[1]);
  assert.equal(about, "my sound");
  assert.equal(instrument.name, "Edited synth");
  assert.equal(instrument.macros[0].default, 0.23);
  assert.deepEqual(example.notes, patch.performance.notes);
  assert.deepEqual(requests, ["format.md"]);
  clip.writeText = () => { throw new Error("blocked"); };
  await get("ask").onclick();
  await get("copy-prompt").onclick();
  assert.ok(get("agent").open);
  assert.ok(get("preview").open);
  assert.equal(document.activeElement, get("prompt"));
  get("close-agent").click();
  assert.equal(document.activeElement, get("ask"));
  input("patch", "{");
  await get("ask").onclick();
  assert.ok(get("copy-prompt").disabled);
  assert.equal(get("prompt").value, "");
});

const fence = (text) => "```json\n" + text + "\n```";

test("three files with prose are checked independently, named safely and opened only after consent", async () => {
  for (const accept of [false, true]) {
    const { get, input, paste, prompts, warned } = await page({ accept });
    input("description", "unsaved");
    const names = ["<img src=x>", "Two", "Three"];
    const files = names.map((name) => {
      const { instrument, performance } = starter().patch;
      instrument.name = name;
      return fence(JSON.stringify({ about: "from chat", instrument, example: performance }));
    });
    paste("Here you go\n" + files.join("\nDifferent envelopes.\n") + "\nUnverified.");
    await settled();
    const rows = get("results").children;
    assert.deepEqual(rows.map((r) => r.children[0].textContent), names);
    assert.deepEqual(rows.map((r) => r.children.slice(1, 3).map((b) => b.textContent)), names.map(() => ["Listen", "Open"]));
    assert.equal(get("checking").textContent, "3 of 3 sounds work.");
    assert.ok(get("paster").open);
    assert.deepEqual(prompts, []);
    assert.ok(warned());
    await rows[1].children[2].onclick();
    assert.deepEqual(prompts, ["Discard changes to this sound?"]);
    assert.ok(warned()); // Neither the edit nor the sound from the chat is saved.
    assert.equal(get("description").value, accept ? "from chat" : "unsaved");
    if (accept) {
      assert.equal(get("name").textContent, "Two");
      assert.equal(document.activeElement, get("play"));
      assert.equal(get("results").children.length, 0); // They belonged to the sound before.
    }
  }
});

test("Listen plays one pasted sound at a time and leaves the editor alone", async (t) => {
  const { get, paste } = await page();
  const before = get("patch").value;
  get("play").click();
  const text = JSON.stringify(starter().patch);
  paste(fence(text) + "\n" + fence(text));
  await settled();
  const [a, b] = get("results").children.map((r) => r.children[1]);
  const texts = () => [a, b].map((x) => x.textContent);
  assert.equal(playing.size, 1);
  await a.onclick();
  assert.deepEqual(texts(), ["Stop", "Listen"]);
  assert.equal(a.getAttribute("aria-label"), "Stop New synth");
  assert.equal(playing.size, 1);
  assert.equal(get("play").getAttribute("aria-label"), "Play");
  await b.onclick();
  assert.deepEqual(texts(), ["Listen", "Stop"]);
  assert.equal(playing.size, 1);
  await b.onclick();
  assert.deepEqual(texts(), ["Listen", "Listen"]);
  assert.equal(playing.size, 0);
  await a.onclick();
  [...playing][0].onended();
  assert.deepEqual(texts(), ["Listen", "Listen"]);
  playing.clear();
  // A press before the sound is there takes the wish back.
  const pending = a.onclick();
  await a.onclick();
  await pending;
  assert.equal(playing.size, 0);
  await a.onclick();
  get("play").click();
  assert.deepEqual(texts(), ["Listen", "Listen"]);
  assert.equal(playing.size, 1);
  get("play").click();
  assert.equal(playing.size, 0);
  assert.equal(get("patch").value, before);
});

test("syntax and engine errors stay beside their file and copy back with the path and reason", async (t) => {
  const clip = clipboard(t);
  const { get, paste } = await page();
  const wrong = starter().patch;
  wrong.instrument.voice_nodes[0].params.wave = "<script>bad()</script>";
  const valid = JSON.stringify(starter().patch);
  paste([fence("{"), fence(JSON.stringify(wrong)), fence(valid)].join("\nNotes\n").replaceAll("\n", "\r\n"));
  await settled();
  const [syntax, engineError, good] = get("results").children;
  assert.equal(syntax.children[0].textContent, "File 1");
  assert.equal(syntax.children[2].textContent, "Copy the error for the agent");
  const message = engineError.children[1].textContent;
  assert.match(message, /^instrument\.voice_nodes\[0\]\.params\.wave:/);
  assert.match(message, /<script>bad\(\)<\/script>/);
  assert.match(message, /saw/);
  await engineError.children[2].onclick();
  assert.ok(clip.text.includes(message));
  assert.equal(good.children[2].textContent, "Open");
  assert.equal(get("checking").textContent, "1 of 3 sounds work.");
  paste(JSON.stringify(wrong));
  paste(valid);
  await settled();
  assert.equal(get("results").children.length, 0);
  assert.equal(get("name").textContent, "New synth");
});

test("pasted JSON observes Open file limits on raw UTF-8 bytes, depth and formatted size", async () => {
  const { get, paste } = await page();
  paste('"instrument"' + "音".repeat(350000));
  assert.match(get("checking").textContent, /1 MiB/);
  assert.equal(get("results").children.length, 0);
  paste(JSON.stringify({ instrument: JSON.parse("[".repeat(18) + "]".repeat(18)), performance: {} }));
  assert.match(get("results").children[0].children[1].textContent, /nested too deep/);
  const large = JSON.stringify({ instrument: {}, performance: { notes: Array(130000).fill({}) } });
  assert.ok(Buffer.byteLength(large) < 1 << 20);
  paste(large);
  assert.match(get("results").children[0].children[1].textContent, /formatted patch exceeds 1 MiB/);
});

test("the keyboard dialog starts folded and fits the narrow layout at 375 px", async () => {
  const html = await readFile(new URL("../page/index.html", import.meta.url), "utf8");
  const css = await readFile(new URL("../page/style.css", import.meta.url), "utf8");
  assert.match(html, /id="import".*Open file<\/button>/);
  assert.match(html, /<section id="sound"[\s\S]*id="macros"[\s\S]*<details id="studio">[\s\S]*<section id="json"[\s\S]*<textarea id="patch"/);
  assert.equal(html.match(/>Prompt template<\/button>/g).length, 1); // Beside New synth.
  assert.match(html, /<dialog id="agent" aria-labelledby="agent-title">/);
  assert.match(html, /<textarea id="description-wish"[^>]* autofocus>/);
  assert.match(html, /<details id="preview">\s*<summary>Full prompt<\/summary>/);
  const ids = [...html.matchAll(/ id="([^"]+)"/g)].map(([, id]) => id);
  assert.equal(new Set(ids).size, ids.length);
  assert.match(html, /<textarea id="prompt"[^>]+readonly/);
  assert.match(css, /\ndialog \{[^}]*width: min\(42rem, 95vw\)[^}]*overflow-wrap: anywhere/);
  const narrow = css.split("@media (max-width: 40rem)")[1];
  assert.match(narrow, /#wish \{ grid-template-columns: minmax\(0, 1fr\)/);
  assert.match(narrow, /#browser h2 \{ width: 100%/);
  assert.match(css, /\.row \{ display: flex; flex-wrap: wrap/);
});

test("only JSON files become results even with other fenced prose and an unfinished block", async () => {
  const { get, paste } = await page();
  const valid = JSON.stringify(starter().patch);
  paste("```text\nDesign notes\n```\n```JSON\n{\n" + fence(valid) + "\n```\n" + valid + "\n```");
  await settled();
  assert.deepEqual(get("results").children.map((row) => row.children[0].textContent), ["File 1", "New synth", "New synth"]);
});

const slider = (get, name) => [...get("macros").children, ...get("shape").children].find((row) => row.children[0].textContent === name);
const range = (row) => row.querySelectorAll("input")[0];
const setting = (get, name) => get("parameters").querySelectorAll("div").find((row) => row.children[0]?.textContent === name);
function commit(field, value) {
  field.reportValidity = () => true;
  field.value = String(value);
  field.valueAsNumber = value;
  field.oninput?.();
  field.onchange();
}

async function apply(editor, patch) {
  editor.input("patch", JSON.stringify(patch));
  await editor.get("patch").onkeydown(APPLY);
}

function examplePatch(id) {
  const { instrument, example } = preset(id).file;
  return structuredClone({ instrument, performance: example });
}

test("a sound download protects an unsaved description on Next and reload", async () => {
  const { get, input, store, warned, prompts } = await page();
  await get("create-open").onclick();
  input("description", "mine");
  get("wav").click(); // It holds no description.
  get("next").click();
  assert.equal(prompts.length, 1);
  assert.ok(warned());
  const restored = await page({ store, accept: true });
  assert.equal(restored.get("description").value, "mine");
});

test("editing Echo feedback in Modules protects it until explicit reset", async (t) => {
  const { get } = await page();
  const echo = slider(get, "Echo");
  commit(range(echo), 0.5);
  t.mock.timers.tick(200);
  await settled();
  get("nodes").children.find((b) => b.value === "page_echo").click();
  commit(setting(get, "Feedback").querySelectorAll("input")[1], 0.1);
  t.mock.timers.tick(200);
  await settled();
  const params = () => JSON.parse(get("patch").value).instrument.shared_nodes[0].params;
  if (!range(echo).disabled) commit(range(echo), 0.6);
  assert.equal(params().feedback, 0.1);
  assert.equal(echo.children[1].textContent, "Custom");
  assert.ok(range(echo).disabled);
  echo.querySelectorAll("button")[0].click();
  t.mock.timers.tick(200);
  await settled();
  assert.equal(range(echo).disabled, false);
  commit(range(echo), 0.6);
  assert.equal(params().feedback, 0.46);
});

test("extra effects distinguish custom settings from Off and simple values", async () => {
  const editor = await page();
  const { get } = editor;
  for (const [name, type, params] of [
    ["Filter", "filter", { mode: "lowpass", cutoff_hz: 18000 }],
    ["Drive", "drive", { shape: "tube", drive_db: 9, mix: 1, bias: 0.1 }],
    ["Hall", "reverb", { decay_s: 2, mix: 0.3 }],
  ]) {
    const patch = starter().patch;
    const id = "page_" + name.toLowerCase();
    patch.instrument.shared_nodes = [{ id, type, params, inputs: { in: "voices" } }];
    patch.instrument.out = id;
    await apply(editor, patch);
    assert.equal(slider(get, name).children[1].textContent, "Custom");
    assert.ok(range(slider(get, name)).disabled);
  }
});

test("unfinished JSON freezes graphical controls and labels playback of the last render", async () => {
  const editor = await page();
  const { get, input } = editor;
  await apply(editor, examplePatch("acid"));
  const squeal = range(slider(get, "Squeal"));
  input("patch", "{");
  await get("patch").onkeydown(APPLY);
  assert.ok(squeal.disabled);
  for (const row of document.querySelectorAll(".slider")) assert.ok(range(row).disabled);
  assert.ok(get("builder").inert);
  assert.match(get("play").getAttribute("aria-label"), /last/i);
  assert.equal(get("last").hidden, false);
  assert.equal(get("play").disabled, false);
  get("play").click();
  assert.match(get("play").getAttribute("aria-label"), /Pause.*last/i);
  get("play").click();
  assert.ok(get("wav").disabled && get("link").disabled);
  await apply(editor, examplePatch("acid"));
  assert.equal(range(slider(get, "Squeal")).disabled, false);
  assert.equal(get("play").getAttribute("aria-label"), "Play");
  assert.ok(get("last").hidden);
});

test("WAV and link require the current render even if JSON parses", async () => {
  const { input, get } = await page();
  const blocked = () => [get("wav").disabled, get("link").disabled];
  input("patch", "{}");
  assert.deepEqual(blocked(), [true, true]);
  await get("patch").onkeydown(APPLY);
  assert.deepEqual(blocked(), [true, true]);
  input("patch", JSON.stringify(starter().patch));
  const pending = get("patch").onkeydown(APPLY);
  input("patch", "{");
  await pending;
  assert.deepEqual(blocked(), [true, true]);
  input("patch", JSON.stringify(starter().patch));
  await get("patch").onkeydown(APPLY);
  assert.deepEqual(blocked(), [false, false]);
  commit(range(slider(get, "Tempo")), 110);
  assert.deepEqual(blocked(), [true, true]);
});

test("draft recovery keeps the loaded original and its title for revert", async () => {
  const first = await page({ hash: "#preset=pulse_bass" });
  const original = first.get("patch").value;
  first.input("description", "edited");
  assert.ok(first.warned());
  const { get } = await page({ store: first.store, accept: true });
  assert.equal(get("presets").querySelector("[aria-current=true]").textContent, "Pulse bass");
  get("reset").click();
  await settled();
  assert.equal(get("patch").value, original);
  assert.equal(get("description").value, bass.file.about);
});

test("legacy drafts revert to the recovered snapshot, even unfinished text", async () => {
  for (const text of [JSON.stringify(examplePatch("pulse_bass")), "{"]) {
    const store = storage();
    store.setItem("autosynth.preset-draft", JSON.stringify({ text, about: "legacy", name: "Pulse bass" }));
    const { get, input } = await page({ store, accept: true });
    input("patch", "changed");
    get("reset").click();
    await settled();
    assert.equal(get("patch").value, text);
    assert.equal(get("description").value, "legacy");
  }
});

test("a pending render leaves a focused uncommitted number intact", async (t) => {
  const { get } = await page();
  const number = (name) => setting(get, name).querySelectorAll("input")[1];
  commit(number("Tuning"), 3);
  const fine = number("Fine tune");
  fine.focus();
  fine.value = "-17";
  fine.oninput?.();
  t.mock.timers.tick(200);
  await settled();
  assert.equal(document.activeElement, fine);
  assert.equal(document.activeElement, number("Fine tune"));
  assert.equal(number("Fine tune").value, "-17");
  commit(number("Fine tune"), -17);
  assert.equal(JSON.parse(get("patch").value).instrument.voice_nodes[0].params.fine_cents, -17);
});

test("direct automation blocks a fully overridden knob and lists remaining destinations otherwise", async () => {
  const editor = await page();
  const patch = starter().patch;
  patch.performance.automation = [{ target: "filter.cutoff_hz", points: [{ beat: 0, value: 1000 }, { beat: 2, value: 8000 }] }];
  await apply(editor, patch);
  const brightness = () => slider(editor.get, "Brightness");
  assert.ok(range(brightness()).disabled);
  assert.equal(editor.get("export").disabled, false);
  assert.match(brightness().children[3].textContent, /automat/i);
  patch.instrument.macros[0].maps.push({ to: "amp.level_db", min: -20, max: -10 });
  await apply(editor, patch);
  assert.equal(range(brightness()).disabled, false);
  assert.match(brightness().children[3].textContent, /only amplifier level/i);
});

test("depth controls require their matching catalog input", async () => {
  const editor = await page();
  for (const port of ["pm", "fm"]) {
    const label = port.toUpperCase() + " depth";
    const patch = starter().patch;
    await apply(editor, patch);
    const row = () => setting(editor.get, label);
    assert.ok(row().querySelectorAll("input").every((el) => el.disabled));
    assert.match(row().children.at(-1).textContent, new RegExp(port + ".*JSON", "i"));
    patch.instrument.voice_nodes.push({ id: "mod", type: "osc" });
    patch.instrument.voice_nodes[0].inputs = { [port]: "mod" };
    await apply(editor, patch);
    assert.ok(row().querySelectorAll("input").every((el) => !el.disabled));
  }
});

test("Reverse swell retains fractional tempo and macro precision", async () => {
  const editor = await page();
  await apply(editor, examplePatch("reverse_swell"));
  for (const [name, value] of [["Tempo", 87.5], ["Length", 0.946]]) {
    const row = slider(editor.get, name);
    assert.equal(row.children[1].textContent, String(value));
    assert.equal(Number(range(row).value), value);
    assert.equal(range(row).step, "any");
  }
});

test("transposition survives unrelated JSON edits and resets for new notes", async () => {
  const { get, input } = await page();
  const pitch = get("shape").children[1];
  commit(range(pitch), 5);
  input("patch", get("patch").value + " ");
  assert.equal(pitch.children[1].textContent, "+5");
  assert.match(pitch.children[3].textContent, /fixed/i);
  input("patch", "{");
  input("patch", JSON.stringify({ ...starter().patch, performance: {
    ...starter().patch.performance, bpm: 132, notes: [{ ...starter().patch.performance.notes[0], note: "F3" }],
  } }));
  assert.equal(pitch.children[1].textContent, "+5");
  commit(range(pitch), 0);
  assert.equal(JSON.parse(get("patch").value).performance.notes[0].note, "C3");
  commit(range(pitch), 5);
  input("patch", get("patch").value.replace("F3", "D3"));
  assert.equal(pitch.children[1].textContent, "0");
});

test("all downloads use the name at click time", async () => {
  const { get, input } = await page();
  await get("create-open").onclick();
  input("instrument-name", "Mine");
  for (const [id, file] of [["export", "mine.json"], ["wav", "mine.wav"]]) {
    assert.equal(get(id).disabled, false);
    get(id).click();
    assert.equal(document.download.download, file);
  }
  const html = await readFile(new URL("../page/index.html", import.meta.url), "utf8");
  assert.match(html, /<section id="json"[\s\S]*id="export"[\s\S]*<\/section>/); // Beside what it holds.
  assert.equal(get("downloaded").textContent, "Downloaded mine.json");
  input("description", "other");
  assert.equal(get("downloaded").textContent, "");
  get("play").click();
});

test("automated and shared knobs explain takeover and affected settings in both places", async () => {
  const { get } = await page({ hash: "#preset=pulse_bass" });
  const brightness = slider(get, "Brightness");
  assert.match(brightness.children.map((x) => x.textContent).join(" "), /Automated.*overrid/i);
  const destinations = /Ladder drive.*Amplifier level/;
  assert.match(slider(get, "Grit").children[3].textContent, destinations);
  get("nodes").children.find((b) => b.value === "filt").click();
  assert.match(setting(get, "Drive · Grit").children[2].textContent, destinations);
  assert.match(setting(get, "Cutoff · Brightness").children[2].textContent, /Automated.*overrid/i);
});

test("Play sits beside the waveform and both stay in reach with the name, status and Save", async () => {
  const html = await readFile(new URL("../page/index.html", import.meta.url), "utf8");
  const bar = html.split('id="save-bar"')[1].split('<section id="top"')[0];
  for (const id of ["play", "wave", "seek", "loop", "status", "name", "keep", "edited"]) assert.ok(bar.includes('id="' + id + '"'));
  assert.match(bar, /class="player">\s*<div class="transport">(?:\s*<button .*)+\s*<\/div>\s*<div class="wave">/);
  assert.match(bar, /type="checkbox".*Loop/);
  const css = await readFile(new URL("../page/style.css", import.meta.url), "utf8");
  assert.doesNotMatch(css, /\.loop input \{[^}]*opacity: 0/);
  assert.match(css, /#save-bar \{[^}]*position: sticky/);
  assert.match(css, /\.player \.wave \{ flex: 1; min-width: 0/);
  const { get, input } = await page();
  const pending = get("patch").onkeydown(APPLY);
  assert.equal(get("status").textContent, "Rendering");
  await pending;
  assert.equal(get("status").textContent, "Ready");
  get("loop").checked = true;
  get("loop").onchange();
  get("play").click();
  assert.equal([...playing][0].loop, true);
  assert.equal(get("play").getAttribute("aria-label"), "Pause");
  get("play").click();
  assert.equal(JSON.parse(get("patch").value).performance.loop, undefined);
  input("patch", "{");
  await get("patch").onkeydown(APPLY);
  assert.equal(get("status").textContent, "Error");
});

test("New synth asks first, plays the choices without touching the editor, and Create opens them", async () => {
  const { get, prompts } = await page();
  const inputs = () => get("questions").querySelectorAll("input");
  const choose = (name, value) => {
    const input = inputs().find((el) => el.name === name && el.value === value);
    input.checked = true;
    input.onchange();
  };
  assert.deepEqual(inputs().filter((el) => el.checked).map((el) => el.value), questions.map((q) => q.options[0][0]));
  assert.equal(inputs().filter((el) => el.type === "checkbox").length, effects.length);
  const before = get("patch").value;
  get("play").click();
  get("new").click();
  assert.ok(get("create").open);
  assert.equal(get("patch").value, before);

  choose("plays", "chords");
  assert.equal(get("create-listen").textContent, undefined); // A choice alone is silent.
  await get("create-listen").onclick();
  assert.equal(playing.size, 1); // The dialog has stopped the editor.
  assert.equal(get("create-listen").textContent, "Stop");
  const [first] = playing;
  choose("space", "on");
  await settled();
  assert.equal(playing.size, 1);
  assert.ok(!playing.has(first)); // What plays follows the choices.
  assert.equal(get("patch").value, before);
  get("close-create").click();
  assert.equal(playing.size, 0);
  assert.equal(get("patch").value, before);

  get("new").click();
  get("create-name").value = " Fog ";
  await get("create-open").onclick();
  assert.equal(get("create").open, false);
  assert.equal(playing.size, 1);
  assert.equal(get("instrument-name").value, "Fog");
  assert.equal(get("create-name").value, ""); // The next one is not called the same.
  const { instrument } = JSON.parse(get("patch").value);
  assert.deepEqual(instrument.shared_nodes.map((n) => n.id), ["space", "limit"]);
  assert.equal(instrument.voice, undefined); // Chords need more than one voice.
  assert.ok(instrument.macros.some((m) => m.name === "Reverb"));
  assert.deepEqual(prompts, []);
  get("play").click();
});

test("the arrow of a select is drawn inside its outline", async () => {
  const css = await readFile(new URL("../page/style.css", import.meta.url), "utf8");
  assert.match(css, /#builder select, #wish select \{\s*appearance: none;\s*padding-right: 2\.25rem;[^}]*right 0\.75rem center/);
});

test("New synth offers a shortcut to edit connections and notes until another preset opens", async () => {
  const { get } = await page();
  assert.ok(get("intro").hidden);
  await get("create-open").onclick();
  assert.equal(playing.size, 1); // Heard at once, like a preset.
  get("play").click();
  assert.equal(document.activeElement, get("play"));
  assert.equal(get("intro").hidden, false);
  get("edit-notes").click();
  assert.equal(document.activeElement, get("patch"));
  get("next").click();
  assert.ok(get("intro").hidden);
  await settled();
});

test("Synth names distinguish actions, extra effects and the measures", async () => {
  const html = await readFile(new URL("../page/index.html", import.meta.url), "utf8");
  for (const [id, label] of Object.entries({
    wav: "Download WAV", rename: "Rename", delete: "Delete", import: "Open file",
    edited: "Not saved", reset: "Reset to original", undo: "Undo", keep: "Save", export: "Download JSON",
  })) assert.match(html, new RegExp('id="' + id + '".*>' + label + '<'));
  assert.match(html, /Tempo, transpose and extra effects[\s\S]*after the instrument/);
  assert.match(html, /<dl id="facts"[^>]*>(?:(?!<\/dl>|<details)[\s\S])*id="length"(?:(?!<\/dl>|<details)[\s\S])*id="loudness"(?:(?!<\/dl>|<details)[\s\S])*id="peak"/);
  const editor = await page();
  assert.equal(editor.get("status").textContent, "Ready");
  await apply(editor, examplePatch("chip_lead"));
  assert.ok(slider(editor.get, "Extra echo"));
  assert.ok(slider(editor.get, "Echo"));
  assert.ok(slider(editor.get, "Transpose notes"));
});

test("arrows follow visual rows and columns, including an incomplete row", async () => {
  const { get } = await page();
  for (const parentElement of [get("groups"), get("presets")]) {
    const buttons = Array.from({ length: 5 }, (_, i) => Object.assign(element("button"), {
      parentElement, offsetTop: Math.floor(i / 2) * 40, offsetLeft: i % 2 * 120, offsetWidth: 120,
    }));
    parentElement.replaceChildren(...buttons);
    for (const [from, key, to] of [[0, "Down", 2], [2, "Right", 3], [3, "Up", 1], [1, "Left", 0], [3, "Down", 4]]) {
      parentElement.onkeydown({ key: "Arrow" + key, target: buttons[from], preventDefault() {} });
      assert.equal(buttons.indexOf(document.activeElement), to);
    }
  }
});

test("mapped inputs, endpoints and ordinary settings carry full labels and local help", async () => {
  const { get } = await page({ hash: "#preset=pulse_bass" });
  for (const [id, heading] of [["filt", "Drive · Grit"], ["vca", "Level · Grit"], ["a", "Width"]]) {
    get("nodes").children.find((b) => b.value === id).click();
    const row = setting(get, heading);
    const controls = row.querySelectorAll("input");
    const help = row.querySelectorAll("p");
    assert.equal(controls.length, id === "a" ? 2 : 4);
    for (const [i, field] of controls.entries()) {
      assert.equal(field.getAttribute("aria-label"), i < 2 ? heading : heading + " · At " + (i - 2));
      const ids = field.getAttribute("aria-describedby").split(" ");
      assert.ok(help.every((p) => p.id && ids.includes(p.id)));
    }
  }
});

test("the focused seek value follows playback without a live region", async (t) => {
  const { get } = await page();
  const context = new AudioContext();
  t.mock.method(globalThis, "AudioContext", function () { return context; });
  let frame;
  t.mock.method(globalThis, "requestAnimationFrame", (fn) => { frame = fn; });
  const seek = get("seek");
  seek.focus();
  seek.onfocus();
  get("play").click();
  context.currentTime = 0.6;
  frame();
  assert.equal(seek.getAttribute("aria-valuenow"), "60");
  get("play").click();
  assert.equal(seek.getAttribute("aria-valuenow"), "60");
  assert.equal(seek.getAttribute("aria-valuetext"), "0.6 s");
  assert.equal(seek.getAttribute("aria-live"), undefined);
  get("play").click();
  get("name").focus();
  context.currentTime = 0.9;
  frame();
  assert.equal(seek.getAttribute("aria-valuenow"), "60");
  get("play").click();
});

test("a Filter edited to another simple cutoff still requires explicit reset", async (t) => {
  const { get } = await page();
  const filter = slider(get, "Filter");
  commit(range(filter), -0.25);
  t.mock.timers.tick(200);
  await settled();
  get("nodes").children.find((b) => b.value === "page_filter").click();
  commit(setting(get, "Cutoff").querySelectorAll("input")[1], 1800);
  assert.equal(filter.children[1].textContent, "Custom");
  assert.ok(range(filter).disabled);
  t.mock.timers.tick(200);
  await settled();
  get("reset").click();
  await settled();
  assert.equal(range(filter).disabled, false);
  assert.equal(filter.children[1].textContent, "Off");
  get("undo").click();
  await settled();
  assert.equal(filter.children[1].textContent, "Custom");
  assert.ok(range(filter).disabled);
});

test("moving a main slider keeps focus throughout the edit", async () => {
  const { get } = await page();
  const control = range(slider(get, "Brightness"));
  control.focus();
  Object.defineProperty(control, "disabled", {
    set(value) { if (value) document.activeElement = null; },
    get() { return false; },
  });
  commit(control, 0.4);
  assert.equal(document.activeElement, control);
});

test("Undo takes back one drag, one name and one Reset at a time", async (t) => {
  const { get, input, prompts } = await page();
  const first = get("patch").value;
  assert.ok(get("undo").disabled && get("reset").disabled);
  const control = range(slider(get, "Brightness"));
  for (const x of [0.2, 0.3, 0.4]) {
    control.value = String(x);
    control.oninput();
    t.mock.timers.tick(500); // It renders while it is held.
    await settled();
  }
  control.onchange();
  t.mock.timers.tick(200);
  await settled();
  const moved = get("patch").value;
  input("instrument-name", "Mine");
  get("instrument-name").onchange();
  get("undo").click();
  await settled();
  assert.equal(get("patch").value, moved);
  assert.notEqual(get("name").textContent, "Mine");
  get("undo").click();
  await settled();
  assert.equal(get("patch").value, first);
  assert.ok(get("undo").disabled);
  assert.equal(document.activeElement, get("play"));
  commit(control, 0.7);
  t.mock.timers.tick(200);
  await settled();
  const changed = get("patch").value;
  get("reset").click();
  await settled();
  assert.equal(get("patch").value, first);
  get("undo").click();
  await settled();
  assert.equal(get("patch").value, changed);
  assert.deepEqual(prompts, []);
});

test("Undo puts Transpose notes back beside its notes", async (t) => {
  const { get } = await page();
  const row = slider(get, "Transpose notes");
  for (const x of [5, 7]) {
    commit(range(row), x);
    t.mock.timers.tick(200);
    await settled();
  }
  get("undo").click();
  await settled();
  assert.equal(row.children[1].textContent, "+5");
  assert.equal(JSON.parse(get("patch").value).performance.notes[0].note, "F3");
});

test("a drag that ends where it began is applied, though it brings no change event", async (t) => {
  const { get } = await page();
  const control = range(slider(get, "Brightness"));
  for (const x of [0.9, 0.6]) {
    control.value = String(x);
    control.oninput();
  }
  assert.ok(get("export").disabled);
  assert.equal(get("status").textContent, "Updating…");
  control.onpointerup();
  t.mock.timers.tick(200);
  await settled();
  assert.equal(get("status").textContent, "Ready");
  assert.equal(get("keep").disabled, false);
});

test("Save keeps a sound in the browser, updates it in place, and Reset still finds the original", async (t) => {
  const store = storage();
  const first = await page({ store });
  const original = first.get("patch").value;
  const kinds = (get) => get("groups").children.map((b) => b.textContent);
  assert.ok(!kinds(first.get).includes("My sounds"));
  const change = async ({ get }, x) => {
    commit(range(slider(get, "Brightness")), x);
    t.mock.timers.tick(200);
    await settled();
  };
  await change(first, 0.9);
  first.input("instrument-name", "Mine");
  assert.equal(first.get("edited").hidden, false);
  first.get("keep").click();
  assert.equal(first.get("status").textContent, "Saved in My sounds");
  assert.ok(first.get("edited").hidden);
  assert.equal(first.warned(), false);
  assert.equal(kinds(first.get)[0], "My sounds");
  assert.deepEqual(first.get("presets").children.map((b) => b.textContent), ["Mine"]);
  const { hash } = location;
  assert.match(hash, /^#mine=/);

  const again = await page({ store, hash });
  assert.equal(again.get("name").textContent, "Mine");
  assert.equal(slider(again.get, "Brightness").children[1].textContent, "0.9");
  assert.ok(again.get("edited").hidden);
  await change(again, 0.2);
  again.get("keep").click();
  assert.equal(JSON.parse(store.getItem("autosynth.sounds")).length, 1);
  again.get("reset").click();
  await settled();
  assert.equal(again.get("patch").value, original);
  assert.equal(again.get("edited").hidden, false); // What is saved differs.

  // A draft of a saved sound goes back to that sound.
  again.input("description", "draft");
  assert.ok(again.warned());
  const draft = await page({ store, accept: true });
  assert.equal(location.hash, hash);
  draft.get("keep").click();
  assert.equal(JSON.parse(store.getItem("autosynth.sounds")).length, 1);
  assert.equal(JSON.parse(store.getItem("autosynth.sounds"))[0].about, "draft");
  assert.equal(draft.get("delete").hidden, false);
  draft.get("delete").click();
  assert.deepEqual(JSON.parse(store.getItem("autosynth.sounds")), []);
  assert.ok(!kinds(draft.get).includes("My sounds"));
  assert.ok(draft.get("delete").hidden);
  await settled();
});

test("saving two sounds of one name numbers the second, and a pasted sound says that it is not saved", async () => {
  const { get, paste, store } = await page();
  for (const name of ["New synth", "New synth 2"]) {
    assert.ok(paste(JSON.stringify(starter().patch)));
    await settled();
    assert.equal(get("edited").hidden, false);
    get("keep").click();
    assert.equal(get("name").textContent, name);
    assert.ok(get("edited").hidden);
    assert.ok(!get("groups").children.some((b) => b.textContent === "Not saved"));
  }
  assert.equal(JSON.parse(store.getItem("autosynth.sounds")).length, 2);
});

test("a full or broken store keeps the sound unsaved and says what to do", async () => {
  const store = storage();
  store.setItem("autosynth.sounds", '[{"id":1},{"id":"a","text":"{","name":"","about":"","original":{}}]');
  const { get, input, warned } = await page({ store });
  assert.ok(!get("groups").children.some((b) => b.textContent === "My sounds"));
  input("description", "mine");
  store.setItem = () => { throw new Error("full"); };
  get("keep").click();
  assert.match(get("link-error").textContent, /Download JSON/);
  assert.ok(warned());
  assert.equal(get("edited").hidden, false);
});

test("Paste opens and plays what is on the clipboard, and Undo brings back the sound before with its edits", async (t) => {
  for (const id of ["paste", "paste-reply"]) {
    const { get, input, prompts } = await page({ accept: true });
    const clip = clipboard(t);
    clip.readText = async () => "Here you go\n" + fence(JSON.stringify(starter().patch));
    input("description", "mine");
    const before = [get("name").textContent, get("patch").value, location.hash];
    if (id === "paste-reply") await get("ask").onclick();
    await get(id).onclick();
    assert.deepEqual(prompts, ["Discard changes to this sound?"]);
    assert.equal(get("name").textContent, "New synth");
    assert.equal(get("opened-name").textContent, "Opened “New synth”.");
    assert.equal(get("back").hidden, false);
    assert.ok(!get("agent").open && !get("paster").open);
    assert.equal(playing.size, 1);
    get("back").click();
    await settled();
    assert.deepEqual([get("name").textContent, get("patch").value, location.hash], before);
    assert.equal(get("description").value, "mine");
    assert.equal(get("edited").hidden, false);
    assert.ok(get("back").hidden);
    assert.equal(playing.size, 0);
  }
});

const named = (name) => {
  const { patch } = starter();
  patch.instrument.name = name;
  return JSON.stringify(patch);
};

test("without the clipboard the page shows a field, and a text without a sound says so", async (t) => {
  const { get } = await page();
  const before = get("patch").value;
  const clip = clipboard(t);
  clip.readText = async () => { throw new Error("denied"); };
  await get("paste").onclick();
  assert.ok(get("paster").open);
  assert.equal(document.activeElement, get("reply"));
  assert.match(get("checking").textContent, /Paste into the field/);
  clip.readText = async () => "Sure, what should it sound like?";
  await get("paste-again").onclick();
  assert.match(get("checking").textContent, /no sound in this text/);
  assert.equal(get("patch").value, before);
  // The keyboard of a phone may only tell of an input.
  get("reply").value = fence(named("Typed"));
  get("reply").oninput();
  t.mock.timers.tick(700);
  await settled();
  assert.equal(get("paster").open, false);
  assert.equal(get("reply").value, "");
  assert.equal(get("name").textContent, "Typed");
  clip.readText = async () => named("Read");
  await get("paste").onclick();
  assert.equal(get("reply").value, ""); // Or it would be there when the clipboard is next refused.
});

test("a paste outside a field opens a sound, and one in a field stays there", async () => {
  const { get } = await page();
  const pasteAt = (tag, text, type) => {
    const event = new Event("paste", { cancelable: true });
    Object.defineProperty(event, "target", { value: { tagName: tag, type } });
    event.clipboardData = { getData: () => text };
    events.dispatchEvent(event);
    return event.defaultPrevented;
  };
  const { events } = get;
  const text = JSON.stringify(starter().patch);
  assert.equal(pasteAt("INPUT", text, "text"), false);
  assert.equal(pasteAt("MAIN", "words"), false);
  assert.ok(get("back").hidden);
  assert.equal(pasteAt("INPUT", text, "range"), true);
  await settled();
  assert.equal(get("back").hidden, false);
});

test("leaving or closing while the clipboard is read opens nothing", async (t) => {
  const clip = clipboard(t);
  const text = JSON.stringify(starter().patch);
  for (const leave of ["example", "close"]) {
    for (const answer of [() => text, () => "{", () => { throw new Error("denied"); }]) {
      const { get, go } = await page({ hash: "#preset=pulse_bass" });
      const name = get("name").textContent;
      let ready;
      const wait = new Promise((resolve) => { ready = resolve; });
      if (leave === "close") {
        clip.readText = () => { throw new Error("denied"); };
        await get("paste").onclick();
      }
      clip.readText = () => wait.then(answer);
      const before = woken;
      const pending = get(leave === "close" ? "paste-again" : "paste").onclick();
      assert.ok(woken > before); // During the press, or a phone stays silent.
      if (leave === "close") get("close-paster").onclick();
      else go("#track");
      ready();
      await pending;
      await settled();
      assert.ok(!get("paster").open);
      assert.equal(playing.size, 0);
      if (leave === "example") go("#synth");
      assert.equal(get("name").textContent, name);
    }
  }
});

test("Undo after a paste brings back edits that a download holds, the steps before and the stored draft", async (t) => {
  for (const saved of [false, true]) {
    const { get, input, paste, store } = await page({ accept: true });
    input("instrument-name", "Mine");
    get("instrument-name").onchange();
    if (saved) get("export").onclick();
    paste(JSON.stringify(starter().patch));
    await settled();
    assert.equal(get("name").textContent, "New synth");
    get("back").onclick();
    await settled();
    assert.equal(get("name").textContent, "Mine");
    assert.equal(get("edited").hidden, saved);
    assert.equal(get("undo").disabled, false);
    t.mock.timers.tick(300);
    const draft = [...store.values.values()].find((v) => v.includes("original"));
    if (saved) assert.equal(draft, undefined);
    else assert.equal(JSON.parse(draft).name, "Mine");
  }
});

test("of two pastes the later one opens", async () => {
  const { get, paste } = await page({ accept: true });
  paste(named("One"));
  for (let i = 0; i < 3; i++) await Promise.resolve();
  paste(named("Two"));
  await settled();
  assert.equal(get("name").textContent, "Two");
});

test("the prompt itself is not taken for a reply", async (t) => {
  const clip = clipboard(t);
  const { get } = await page();
  await get("ask").onclick();
  await get("copy-prompt").onclick();
  clip.readText = async () => clip.text.replaceAll("\n", "\r\n");
  await get("paste-reply").onclick();
  assert.match(get("checking").textContent, /^This is the prompt\./);
  assert.ok(get("back").hidden);
  const later = await page(); // As after the phone has put the tab away.
  await later.get("paste").onclick();
  assert.match(later.get("checking").textContent, /^This is the prompt\./);
});

test("Undo after a paste of the very same sound still marks it as not saved", async () => {
  const { get, input, store } = await page({ accept: true });
  input("instrument-name", "Mine");
  input("description", "");
  get("instrument-name").onchange();
  get("patch").onpaste({ clipboardData: { getData: () => get("patch").value }, preventDefault() {} });
  await settled();
  assert.equal(get("back").hidden, false);
  get("back").onclick();
  assert.equal(get("edited").hidden, false);
  assert.ok([...store.values.values()].some((v) => v.includes("original")));
});

test("unfinished JSON is a step of its own after a paste and Undo", async () => {
  const { get, input, paste } = await page({ accept: true });
  const before = get("patch").value;
  input("patch", "{");
  paste(named("Reply"));
  await settled();
  get("back").onclick();
  await settled();
  assert.equal(get("patch").value, "{");
  assert.equal(get("undo").disabled, false);
  get("undo").onclick();
  assert.equal(get("patch").value, before);
});

test("a press on Open or a paste wakes the sound, which a phone allows only then", async () => {
  const { get, paste } = await page({ accept: true });
  const wakes = async (press) => {
    const before = woken;
    const done = press();
    assert.ok(woken > before);
    await done;
  };
  await wakes(() => paste(fence(named("One")) + "\n" + fence(named("Two"))));
  await settled();
  await wakes(() => get("results").children[1].children[2].onclick());
  assert.equal(get("name").textContent, "Two");
  await wakes(() => get("reply").onpaste({ clipboardData: { getData: () => named("Three") }, preventDefault() {} }));
});

test("a dropped file opens, but not over the example", async () => {
  const { get, go } = await page();
  const drop = () => {
    const event = new Event("drop", { cancelable: true });
    event.dataTransfer = { types: ["Files"], files: [new Blob([named("Dropped")])] };
    get.events.dispatchEvent(event);
    return event.defaultPrevented;
  };
  go("#track");
  assert.equal(drop(), false);
  go("#synth");
  assert.equal(drop(), true);
  await settled();
  assert.equal(get("name").textContent, "Dropped");
});

test("a file opens though broken JSON waits to be checked, and a refused one leaves that to happen", async (t) => {
  const { postMessage } = Worker.prototype;
  t.after(() => (Worker.prototype.postMessage = postMessage));
  for (const works of [true, false]) {
    const { get, input } = await page({ accept: true });
    input("patch", "");
    const event = new Event("drop", { cancelable: true });
    const text = works ? named("Dropped") : '{"instrument":{},"performance":0}';
    event.dataTransfer = { types: ["Files"], files: [new Blob([text])] };
    let answer; // The render of the file ends when this is called.
    Worker.prototype.postMessage = function (data) {
      Worker.prototype.postMessage = postMessage;
      answer = () => postMessage.call(this, data);
    };
    get.events.dispatchEvent(event);
    await settled();
    assert.equal(get("status").textContent, "Rendering");
    t.mock.timers.tick(1500);
    await settled();
    assert.equal(get("status").textContent, "Rendering");
    answer();
    await settled();
    if (works) assert.equal(get("name").textContent, "Dropped");
    assert.equal(get("status").textContent, works ? "Ready" : "Error");
    assert.equal(get("file-error").children.length > 0, !works);
    assert.equal(get("json-error").children.length > 0, !works);
  }
});

test("Copy puts the JSON on the clipboard", async (t) => {
  const { get } = await page();
  const clip = clipboard(t);
  await get("copy-json").onclick();
  assert.equal(clip.text, get("patch").value);
  assert.equal(get("json-copied").textContent, "Copied");
});

test("saving keeps stored entries that this version cannot open, and puts a broken list aside", async () => {
  const odd = { id: "later", text: "{", name: "", about: "", original: {} };
  for (const [text, length] of [[JSON.stringify([odd]), 2], ["[{", 1]]) {
    const store = storage();
    store.setItem("autosynth.sounds", text);
    const { get, input } = await page({ store });
    input("description", "mine");
    get("keep").click();
    const list = JSON.parse(store.getItem("autosynth.sounds"));
    assert.equal(list.length, length);
    if (length === 2) assert.deepEqual(list[1], odd);
    assert.equal(store.getItem("autosynth.sounds.broken"), length === 2 ? null : text);
  }
});

test("a paste of too many sounds is refused before any is checked", async () => {
  const { get, paste } = await page();
  paste(Array(21).fill(fence('{"instrument":{}}')).join("\n"));
  await settled();
  assert.match(get("checking").textContent, /up to 20/);
  assert.equal(get("results").children.length, 0);
});

test("the JSON is the sound: typing plays, a slider lights its line, and only a whole sound replaces the text", async (t) => {
  const { get, input, paste } = await page();
  const patch = JSON.parse(get("patch").value);
  patch.performance.macros = { Brightness: 0.25 };
  input("patch", JSON.stringify(patch));
  assert.ok(get("wav").disabled);
  t.mock.timers.tick(700);
  await settled();
  assert.equal(get("wav").disabled, false);
  assert.equal(slider(get, "Brightness").children[1].textContent, "0.25");
  assert.ok(get("changed").hidden);
  commit(range(slider(get, "Brightness")), 0.5); // Formats the text.
  commit(range(slider(get, "Brightness")), 0.75);
  assert.equal(get("changed").hidden, false);
  assert.match(get("patch").value.split("\n")[get("changed").style["--row"]], /"Brightness": 0.75/);
  assert.equal(paste('"cutoff_hz": 900'), false);
});

test("a new sound is kept as a draft, asked for before another replaces it, and free once downloaded", async () => {
  const { get, prompts, warned, store } = await page();
  const create = (name) => {
    get("new").click();
    get("create-name").value = name;
    return get("create-name").onkeydown({ key: "Enter" });
  };
  await create("Fog");
  assert.equal(get("name").textContent, "Fog");
  assert.ok(warned());
  await create("Rain");
  assert.deepEqual(prompts, ["“Fog” is not saved. Replace it?"]);
  assert.equal(get("name").textContent, "Fog");
  assert.ok(get("create").open); // The answers wait.
  assert.equal(get("create-name").value, "Rain");
  get("create").close();

  // Another preset takes nothing away: the new sound stays in the list.
  get("next").click();
  assert.equal(prompts.length, 1);
  assert.ok(get("groups").children.some((b) => b.textContent === "Not saved"));
  assert.ok(get("edited").hidden);
  assert.ok(warned());

  const again = await page({ store, accept: true });
  assert.equal(again.get("name").textContent, "Fog");
  assert.equal(again.get("edited").hidden, false);
  again.get("export").click();
  assert.ok(again.get("edited").hidden);
  assert.equal(again.warned(), false);
  assert.equal(store.values.size, 0);
  again.get("new").click();
  await again.get("create-open").onclick();
  assert.equal(again.prompts.length, 1); // Only the one for the draft.
});

test("a restored draft of a preset is forgotten once its changes are discarded", async () => {
  const { input, warned, store } = await page();
  input("description", "changed");
  assert.ok(warned());
  const again = await page({ store, accept: true });
  again.get("next").click();
  assert.equal(again.warned(), false);
  assert.equal(store.values.size, 0);
});

test("leaving Synth closes its dialogs", async () => {
  const { get, go } = await page();
  for (const [button, dialog] of [["new", "create"], ["ask", "agent"]]) {
    await get(button).onclick();
    assert.ok(get(dialog).open);
    await go("#track");
    assert.equal(get(dialog).open, false);
    await go("#synth");
  }
});

test("the reason for refused JSON stands below it, and goes with the next change", async () => {
  const { get, input } = await page();
  input("patch", "{x");
  await get("patch").onkeydown(APPLY);
  assert.equal(get("json-error").children[0].textContent, "This is not valid JSON");
  assert.equal(get("refusal").children.length, 0);
  input("patch", "{");
  assert.equal(get("json-error").children.length, 0);
});

test("Copy link leaves the address of a saved sound alone", async (t) => {
  const clip = clipboard(t);
  const { get } = await page();
  get("keep").click();
  const { hash } = location;
  await get("link").onclick();
  assert.match(clip.text, /#patch=/);
  assert.equal(location.hash, hash);
});

test("a refused file leaves the status alone and brings back the render that it stopped", async (t) => {
  const { get } = await page();
  const refuse = async () => {
    get("file").files = [{ name: "bad.json", text: () => '{"instrument":{},"performance":0}' }];
    get("file").onchange();
    await settled();
    assert.equal(get("file-error").children[0].textContent, "Could not open this file");
    assert.equal(get("status").textContent, "Ready");
    assert.equal(get("play").disabled, false);
  };
  await refuse();
  const { postMessage } = Worker.prototype;
  let held = true; // The next render never ends by itself.
  Worker.prototype.postMessage = function (data) {
    if (held) held = false;
    else postMessage.call(this, data);
  };
  t.after(() => (Worker.prototype.postMessage = postMessage));
  get("next").click();
  await settled();
  assert.equal(get("status").textContent, "Rendering");
  await refuse();
});

test("a sound that is not saved can be deleted, a built-in preset cannot", async () => {
  const { get, prompts, warned, store } = await page({ accept: true });
  assert.ok(get("delete").hidden);
  get("new").click();
  get("create-name").value = "Fog";
  await get("create-open").onclick();
  assert.ok(warned());
  assert.equal(get("delete").hidden, false);
  get("delete").click();
  await settled();
  assert.deepEqual(prompts, ["Delete “Fog”? This cannot be undone."]);
  assert.ok(!get("groups").children.some((b) => b.textContent === "Not saved"));
  assert.ok(get("delete").hidden);
  assert.ok(get("edited").hidden);
  assert.equal(warned(), false);
  assert.equal(store.values.size, 0);
});

test("typing that stops at broken JSON says so by itself, and going on takes it back", async (t) => {
  const { get, input } = await page();
  const whole = get("patch").value;
  input("patch", "{");
  t.mock.timers.tick(1400);
  await settled();
  assert.equal(get("json-error").children.length, 0);
  assert.ok(get("rename").disabled);
  t.mock.timers.tick(100);
  await settled();
  assert.equal(get("status").textContent, "Error");
  assert.equal(get("json-error").children[0].textContent, "This is not valid JSON");
  input("patch", whole);
  assert.equal(get("json-error").children.length, 0);
  t.mock.timers.tick(700);
  await settled();
  assert.equal(get("status").textContent, "Ready");
  assert.equal(get("rename").disabled, false);
});

test("Rename opens the name and description, and closes them", async () => {
  const { get } = await page();
  get("identity").hidden = true; // As in the HTML, which these tests do not read.
  get("rename").click();
  assert.equal(get("identity").hidden, false);
  get("rename").click();
  assert.ok(get("identity").hidden);
});

/** Lists the contexts that the page makes and what it asks of them. `stuck` is a clock that stands still. */
function contexts(t) {
  const made = [];
  const { AudioContext } = globalThis;
  const held = Object.getOwnPropertyDescriptor(globalThis, "navigator");
  made.press = { isActive: true };
  Object.defineProperty(globalThis, "navigator", { configurable: true, value: { userActivation: made.press } });
  t.after(() => {
    globalThis.AudioContext = AudioContext;
    if (held) Object.defineProperty(globalThis, "navigator", held);
    else delete globalThis.navigator;
  });
  globalThis.AudioContext = class {
    calls = [];
    state = "running";
    #reads = 0;
    constructor() { made.push(this); this.stuck = made.stuck; }
    get currentTime() { return this.stuck ? this.#reads : ++this.#reads; }
    resume() { this.calls.push("resume"); if (this.mends) this.stuck = false; }
    suspend() {
      this.calls.push("suspend");
      this.state = "suspended";
      this.onstatechange?.();
      this.state = "running";
    }
    close() { this.calls.push("close"); this.onstatechange?.(); }
  };
  return made;
}

test("a clock that stands still is started again, and the sound stops if that fails", async (t) => {
  const made = contexts(t);
  for (const mends of [true, false]) {
    const { get } = await page();
    made.stuck = true;
    get("play").click();
    made.stuck = false;
    const context = made.at(-1);
    context.mends = mends;
    context.calls.length = 0;
    t.mock.timers.tick(1000);
    assert.deepEqual(context.calls, ["suspend"]);
    assert.equal(get("play").getAttribute("aria-label"), "Pause");
    t.mock.timers.tick(200);
    assert.deepEqual(context.calls, ["suspend", "resume"]);
    t.mock.timers.tick(3000);
    assert.equal(get("play").getAttribute("aria-label"), mends ? "Pause" : "Play");
    if (mends) continue;
    const before = made.length;
    get("play").click();
    assert.deepEqual(context.calls.slice(2), ["close"]);
    assert.equal(made.length, before + 1);
    t.mock.timers.tick(5000);
    assert.equal(get("play").getAttribute("aria-label"), "Pause");
    assert.deepEqual(made.at(-1).calls, ["resume"]);
  }
});

test("after the page was left, what plays is looked at again and the next press gets a new context", async (t) => {
  const made = contexts(t);
  const { get } = await page();
  const see = (hidden) => {
    document.hidden = hidden;
    get.events.dispatchEvent(new Event("visibilitychange"));
  };
  get("play").click();
  t.mock.timers.tick(5000);
  const [context] = made;
  assert.deepEqual(context.calls, ["resume"]);
  see(true);
  context.stuck = true;
  t.mock.timers.tick(5000);
  assert.deepEqual(context.calls, ["resume"]);
  see(false);
  t.mock.timers.tick(1000);
  assert.deepEqual(context.calls, ["resume", "suspend"]);
  context.stuck = false;
  t.mock.timers.tick(1200);
  assert.equal(get("play").getAttribute("aria-label"), "Pause");
  get("next").click(); // It plays while the next one renders, and no press is left when that ends.
  made.press.isActive = false;
  await settled();
  assert.equal(get("play").getAttribute("aria-label"), "Pause");
  get("play").click();
  assert.equal(made.length, 1);
  made.press.isActive = true;
  get("play").click();
  assert.equal(made.length, 2);
  assert.equal(context.calls.at(-1), "close");
});

test("an example that stood still plays on to its end", async (t) => {
  contexts(t);
  let now = 0;
  let still = false;
  const asked = [];
  globalThis.AudioContext = class {
    state = "running";
    get currentTime() { return now; }
    resume() { asked.push("resume"); still = false; }
    suspend() { asked.push("suspend"); }
  };
  const { get } = await page({ hash: "#track" });
  const { play } = example(get);
  play.click();
  for (let n = 0; n < 5; n++) await settled();
  assert.equal(playing.size, 2);
  asked.length = 0;
  const seconds = (136 * 60) / 116; // As app.js says.
  const run = (length) => {
    for (let n = 0; n < length * 10; n++) {
      if (!still) now += 0.1;
      t.mock.timers.tick(100);
    }
  };
  run(1.5);
  still = true;
  run(2.5);
  assert.deepEqual(asked, ["suspend", "resume"]);
  run(seconds - now - 0.3);
  assert.equal(playing.size, 2);
  run(1);
  assert.equal(playing.size, 0);
});

test("editing a saved name or description clears the save confirmation", async () => {
  const { get, input } = await page();
  for (const field of ["instrument-name", "description"]) {
    get("keep").click();
    assert.equal(get("status").textContent, "Saved in My sounds");
    input(field, "Changed");
    assert.equal(get("edited").hidden, false);
    assert.equal(get("status").textContent, "Ready");
  }
});

test("choosing a preset by keyboard keeps focus in view when the description grows", async () => {
  const { get } = await page();
  const list = get("presets");
  for (const keyboard of [true, false]) {
    const button = list.children[Number(keyboard)];
    button.matches = (selector) => keyboard && selector === ":focus-visible";
    button.focus();
    button.click();
    const selected = list.querySelector("[aria-current=true]");
    assert.equal(document.activeElement, selected);
    assert.equal(Boolean(selected.scrolled), keyboard);
  }
});

test("revealing the sidebar finds the current sound without undoing manual scrolling on resize", async (t) => {
  const observers = new Map();
  t.mock.method(globalThis, "ResizeObserver", class {
    constructor(callback) { this.observe = (target) => observers.set(target, callback); }
  });
  const { get } = await page();
  const list = get("presets");
  const current = list.querySelector("[aria-current=true]");
  const resize = (height) => {
    list.clientHeight = height;
    observers.get(list)?.([{ target: list, contentRect: { height } }]);
  };
  resize(0);
  Object.assign(current, { offsetTop: 300, offsetHeight: 40 });
  resize(200);
  assert.equal(list.scrollTop, 220);
  list.scrollTop = 42;
  resize(210);
  assert.equal(list.scrollTop, 42);
});

test("opening Presets reveals the current sound and leaves the patch alone", async () => {
  const { get } = await page();
  const patch = get("patch").value;
  const list = get("presets");
  const current = list.querySelector("[aria-current=true]");
  Object.assign(current, { offsetTop: 300, offsetHeight: 40 });
  list.clientHeight = 200;
  get("browse").click();
  assert.equal(get("browse").getAttribute("aria-expanded"), "true");
  assert.equal(list.scrollTop, 220);
  get("browse").click();
  assert.equal(get("browse").getAttribute("aria-expanded"), "false");
  assert.equal(get("patch").value, patch);
});

test("tabbing into the JSON brings the editor into view without moving it on a pointer press", async () => {
  const { get } = await page();
  const patch = get("patch");
  patch.matches = (selector) => selector === ":active";
  patch.onfocus();
  assert.ok(!patch.scrolled);
  patch.matches = () => false;
  patch.onfocus();
  assert.ok(patch.scrolled);
});
