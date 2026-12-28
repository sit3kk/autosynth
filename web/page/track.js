// Each example has its own mix and playhead. Nothing renders until a
// listener presses Play; the drawings are stored.
import { RATE, module } from "./engine.js";
import { Output } from "./player.js";
import { seek } from "./seek.js";
import { bars, spectrum } from "./wave.js";

const still = matchMedia("(prefers-reduced-motion: reduce)");
const FADE = 0.02;
const FIRST = 10; // It plays once the layers of the next seconds are there.
// From the first lane to the last, along the colours of the banner.
const [FROM, TO] = [spectrum[0], spectrum.at(-1)].map((hex) =>
  hex.slice(1).match(/../g).map((pair) => parseInt(pair, 16)),
);

const factor = (db) => 10 ** (db / 20);
const element = (tag, className, textContent = "") => Object.assign(document.createElement(tag), { className, textContent });

function button(label, text = "") {
  const b = element("button", "", text);
  b.type = "button";
  b.setAttribute("aria-label", label);
  return b;
}

function icon(b, name) {
  const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  const use = document.createElementNS(svg.namespaceURI, "use");
  use.setAttribute("href", name);
  svg.setAttribute("aria-hidden", "true");
  svg.append(use);
  b.append(svg);
  return use;
}

/** What of a render sounds, as a buffer, and where in the track it begins. */
function heard({ left, right }) {
  const silent = (i) => Math.abs(left[i]) < 1e-5 && Math.abs(right[i]) < 1e-5;
  let from = 0;
  let to = left.length;
  while (from < to - 1 && silent(from)) from++;
  while (to > from + 1 && silent(to - 1)) to--;
  const sides = left.every((x, i) => x === right[i]) ? [left] : [left, right];
  const buffer = new AudioBuffer({ numberOfChannels: sides.length, length: to - from, sampleRate: RATE });
  sides.forEach((side, c) => buffer.copyToChannel(side.subarray(from, to), c));
  return { buffer, at: from / RATE };
}

/** Renders one layer after the other until none is left. */
async function work(rest, done) {
  const m = await module;
  const worker = new Worker("worker.js");
  try {
    for (let layer; (layer = rest.shift()); ) {
      const answer = await new Promise((resolve, reject) => {
        worker.onmessage = ({ data }) => (data.error ? reject(new Error(data.error)) : resolve(data.answer));
        worker.onerror = () => reject(new Error("The engine did not start."));
        const input = new TextEncoder().encode(JSON.stringify(layer.patch));
        worker.postMessage({ module: m, call: "render", input });
      });
      if (answer.issues) throw new Error(`${layer.name}: ${answer.issues[0].problem}`);
      done(layer, heard(answer));
    }
  } catch (e) {
    rest.length = 0;
    throw e;
  } finally {
    worker.terminate();
  }
}

/** A stored drawing, so that a sound shows before it renders: levels from 0 to z. */
export function drawn(shape, wide) {
  const all = Array.from(shape, (c) => parseInt(c, 36) / 35);
  const count = Math.floor(wide / 6);
  return Array.from({ length: count }, (_, k) => {
    const from = Math.floor((k * all.length) / count);
    return Math.max(...all.slice(from, Math.max(from + 1, Math.floor(((k + 1) * all.length) / count))));
  });
}

export function examples(list, tracks) {
  const players = tracks.map((track) => example(list, track));
  return { show: () => players.forEach((p) => p.show()), pause: () => players.forEach((p) => p.pause()) };
}

function example(list, { name, about, seconds: duration, shape, file }) {
  const row = element("li", "example");
  const bar = element("div", "bar");
  const toggle = button(`Play ${name}`);
  toggle.className = "play";
  const symbol = icon(toggle, "#i-play");
  const lanes = element("ul", "layers");
  lanes.setAttribute("aria-label", `Layers of ${name}`);
  const status = element("p", "hint");
  status.setAttribute("role", "status");
  // The status is announced once; the count beside it is for the eye.
  const progress = element("div", "rendering");
  const count = element("span", "time");
  const meter = element("progress", "");
  meter.setAttribute("aria-label", `Sounds of ${name} rendered`);
  progress.hidden = true;
  progress.append(status, count, meter);
  const error = element("p", "error");
  error.setAttribute("role", "alert");
  const words = element("div", "words");
  words.append(element("h3", "", name), element("p", "hint", about));
  const positions = new WeakMap(); // Only the focused waveform reports the time.
  const whole = { name };
  const length = `${Math.floor(duration / 60)}:${String(Math.floor(duration % 60)).padStart(2, "0")}`;
  bar.append(toggle, words, element("span", "time", length));
  row.append(bar, waveform(whole), progress, error, lanes);
  list.append(row);

  let layers;
  const output = new Output(() => playing && pause());
  let context;
  let playing; // {out, press, start, sources, end}
  let wanted = false;
  let from = 0;
  let drag;
  let run;

  let loading;
  const load = () => (loading ??= fetchLayers().catch((e) => {
    loading = undefined;
    throw e;
  }));

  async function fetchLayers() {
    const r = await fetch(file);
    if (!r.ok) throw new Error(`${file}: ${r.status}`);
    const all = await r.json();
    const { bpm } = all[0].patch.performance;
    layers = all.map((l, i) => ({
      ...l,
      on: true,
      color: `rgb(${FROM.map((c, k) => Math.round(c + ((TO[k] - c) * i) / Math.max(1, all.length - 1))).join(" ")})`,
      enters: (Math.min(...l.patch.performance.notes.map((n) => 4 * n.bar + n.beat)) * 60) / bpm,
    }));
    lanes.replaceChildren(...layers.map(lane));
    layers.forEach(draw);
  }

  /** Shows the layers; nothing renders yet. */
  function reveal() {
    drawWhole();
    load().then(() => (error.textContent = ""), (e) => (error.textContent = `Could not load ${name}. ${e.message}`));
  }

  function make() {
    run ??= renderLayers().catch((e) => {
      run = undefined;
      pause();
      status.textContent = "";
      progress.hidden = true;
      error.textContent = `Could not render ${name}. ${e.message}`;
    });
  }

  async function renderLayers() {
    error.textContent = "";
    status.textContent = "Rendering the sounds in your browser";
    progress.hidden = false;
    const counted = () => {
      meter.max = layers.length;
      meter.value = layers.filter((l) => l.sound).length;
      count.textContent = `${meter.value} of ${meter.max}`;
    };
    await load();
    counted();
    const rest = layers.filter((l) => !l.sound);
    let failed = false;
    const done = (layer, sound) => {
      if (failed) return;
      layer.sound = sound;
      layer.row.classList.remove("waiting");
      counted();
      if (playing) join(layer);
      else if (wanted && ready()) play();
    };
    // One core is left for the page.
    const workers = Math.min(4, Math.max(1, (globalThis.navigator?.hardwareConcurrency || 2) - 1));
    try {
      await Promise.all(Array.from({ length: Math.min(rest.length, workers) }, () => work(rest, done)));
      status.textContent = "";
      progress.hidden = true;
    } catch (e) {
      failed = true;
      throw e;
    }
  }

  const ready = () => layers?.every((l) => !l.on || l.sound || l.enters > from + FIRST);

  /** Draws a layer in its lane, all to one scale. */
  function draw({ canvas, shape, color }) {
    if (canvas.clientWidth) bars(canvas, drawn(shape, canvas.clientWidth), color);
  }

  function drawWhole() {
    const wide = whole.canvas.clientWidth;
    if (wide) bars(whole.canvas, drawn(shape, wide), ...spectrum);
  }

  function show() {
    const on = playing || wanted;
    toggle.setAttribute("aria-label", `${on ? "Pause" : "Play"} ${name}`);
    symbol.setAttribute("href", on ? "#i-pause" : "#i-play");
    toggle.classList.toggle("busy", wanted);
    showHead();
  }

  /** Where it plays or is paused. */
  const here = () => (playing ? Math.min(duration, Math.max(from, context.currentTime - playing.start)) : from);

  function showHead() {
    const at = drag ?? here();
    positions.get(document.activeElement)?.(at);
    row.classList.toggle("positioned", Boolean(playing || at));
    const position = still.matches && drag === undefined ? Math.floor(at) : at;
    row.style.setProperty("--at", `${100 * position / duration}%`);
  }

  function wake() {
    output.wake(!playing);
    context = output.context;
  }

  function play() {
    wanted = false;
    wake();
    // Holds the sum of the layers under full scale.
    const press = new DynamicsCompressorNode(context, { threshold: -9, knee: 6, ratio: 12, attack: 0.002, release: 0.12 });
    const out = new GainNode(context, { gain: factor(-0.5) });
    if (from) out.gain.setValueAtTime(0, context.currentTime + 0.05).linearRampToValueAtTime(factor(-0.5), context.currentTime + 0.05 + FADE);
    press.connect(out).connect(context.destination);
    playing = { out, press, start: context.currentTime + 0.05 - from, sources: [] };
    finish();
    output.watch();
    for (const layer of layers) if (layer.sound) join(layer);
    show();
    move();
  }

  /** Stops at the end. The clock may have stood still on the way there. */
  function finish() {
    playing.end = setTimeout(() => {
      if (duration - here() > 0.1) return finish();
      stop();
      from = 0;
      show();
    }, Math.max(0, duration - here()) * 1000 + 100);
  }

  /** Adds a layer to what plays, at the place where it is by now. */
  function join(layer) {
    const { buffer, at } = layer.sound;
    const now = context.currentTime + 0.03;
    const starts = playing.start + at;
    const source = new AudioBufferSourceNode(context, { buffer });
    layer.level = new GainNode(context, { gain: layer.on ? factor(layer.gain_db) : 0 });
    source.connect(layer.level).connect(playing.press);
    if (starts >= now) {
      source.start(starts);
    } else if (now - starts < buffer.duration) {
      const { gain } = layer.level;
      gain.setValueAtTime(0, now).linearRampToValueAtTime(layer.on ? factor(layer.gain_db) : 0, now + FADE);
      source.start(now, now - starts);
    } else {
      return;
    }
    playing.sources.push(source);
  }

  function stop() {
    wanted = false;
    if (playing) {
      const { sources, out, end } = playing;
      playing = undefined;
      output.rest();
      clearTimeout(end);
      clearTimeout(tick);
      cancelAnimationFrame(frame);
      out.gain.cancelScheduledValues(context.currentTime);
      out.gain.setTargetAtTime(0, context.currentTime, FADE / 4);
      for (const s of sources) s.stop(context.currentTime + 2 * FADE);
    }
    show();
  }

  /** Stops, and keeps the place. */
  function pause() {
    from = here();
    stop();
  }

  /** Plays from where it is, once what is heard there is rendered. */
  function begin() {
    dispatchEvent(new CustomEvent("sounds", { detail: row }));
    wake();
    wanted = !ready();
    if (wanted) show();
    else play();
    make();
  }

  let frame;
  let tick;

  function move() {
    if (!playing) return;
    showHead();
    if (still.matches) tick = setTimeout(move, 1000);
    else frame = requestAnimationFrame(move);
  }

  /** The name of a layer is its switch. */
  function lane(layer) {
    const { name, about } = layer;
    const row = element("li", "layer");
    row.classList.add("waiting");
    const lamp = button(name, name);
    lamp.className = "lamp";
    lamp.setAttribute("role", "switch");
    lamp.setAttribute("aria-checked", true);
    lamp.onclick = () => {
      layer.on = !layer.on;
      lamp.setAttribute("aria-checked", layer.on);
      row.classList.toggle("quiet", !layer.on);
      if (playing && layer.level) {
        const { gain } = layer.level;
        gain.cancelScheduledValues(context.currentTime);
        gain.setTargetAtTime(layer.on ? factor(layer.gain_db) : 0, context.currentTime, FADE);
      }
      if (wanted && ready()) play();
    };
    layer.row = row;
    row.append(lamp, element("p", "hint", about), waveform(layer));
    return row;
  }

  function waveform(layer) {
    const wave = element("div", "wave");
    layer.canvas = element("canvas", "");
    layer.canvas.setAttribute("aria-hidden", true);
    const track = element("div", "track");
    track.append(element("div", "playhead"));
    const slider = element("div", "seek");
    slider.tabIndex = 0;
    slider.setAttribute("role", "slider");
    slider.setAttribute("aria-label", `Position in ${layer.name}`);
    slider.setAttribute("aria-valuemin", 0);
    slider.setAttribute("aria-valuemax", 100);
    slider.setAttribute("aria-valuenow", 0);
    slider.setAttribute("aria-disabled", false);
    const tellPosition = seek(slider, {
      length: () => duration,
      at: () => here(),
      go: (at) => {
        stop();
        from = at;
        begin();
      },
      show: (at) => {
        drag = at;
        showHead();
      },
    });
    positions.set(slider, tellPosition);
    wave.append(layer.canvas, track, slider);
    return wave;
  }

  addEventListener("sounds", (e) => e.detail !== row && pause());
  toggle.onclick = () => {
    if (playing || wanted) pause();
    else begin();
  };
  let resized;
  new ResizeObserver(() => {
    clearTimeout(resized);
    resized = setTimeout(() => {
      drawWhole();
      layers?.forEach(draw);
    }, 150);
  }).observe(row);

  return { pause, show: reveal };
}
