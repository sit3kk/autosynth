// Each example has its own mix and playhead. Nothing renders until a
// listener presses Play or opens the list of layers; the drawing is stored.
import { moduleNames } from "./builder.js";
import { RATE, module } from "./engine.js";
import { newContext } from "./player.js";
import { seek } from "./seek.js";
import { bars, peaks } from "./wave.js";

const still = matchMedia("(prefers-reduced-motion: reduce)");
const FADE = 0.02;
const FIRST = 10; // It plays once the layers of the next seconds are there.
// From the first lane to the last, along the colours of the banner.
const [FROM, TO] = [[98, 217, 230], [183, 214, 92]];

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

function disclosure(name, panel, text, opened) {
  const b = button(name, text);
  b.className = text ? "layer-name" : "icon";
  icon(b, "#i-next");
  panel.hidden = true;
  b.setAttribute("aria-expanded", false);
  b.onclick = () => {
    panel.hidden = !panel.hidden;
    b.setAttribute("aria-expanded", !panel.hidden);
    if (!panel.hidden) opened?.();
  };
  return b;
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

/** The drawing that a track brings, so that it shows before anything renders: levels from 0 to z. */
export function drawn(shape, wide) {
  const all = Array.from(shape, (c) => parseInt(c, 36) / 35);
  const count = Math.floor(wide / 6);
  return Array.from({ length: count }, (_, k) => {
    const from = Math.floor((k * all.length) / count);
    return Math.max(...all.slice(from, Math.max(from + 1, Math.floor(((k + 1) * all.length) / count))));
  });
}

export function examples(list, tracks, modules, openLayer) {
  const players = tracks.map((track) => example(list, track, modules, openLayer));
  return () => players.forEach((pause) => pause());
}

function example(list, { name, about, seconds: duration, sounds, shape, file }, modules, openLayer) {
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
  const progress = element("div", "progress");
  const count = element("span", "time");
  const meter = element("progress", "");
  meter.setAttribute("aria-label", `Sounds of ${name} rendered`);
  meter.max = sounds;
  progress.hidden = true;
  progress.append(status, count, meter);
  const error = element("p", "error");
  error.setAttribute("role", "alert");
  const words = element("div", "words");
  words.append(element("h3", "", name), element("p", "hint", about));
  const whole = { name };
  const expand = disclosure(`The ${sounds} sounds of ${name}`, lanes, `${sounds} sounds`, make);
  const length = `${Math.floor(duration / 60)}:${String(Math.floor(duration % 60)).padStart(2, "0")}`;
  bar.append(toggle, words, element("span", "time", length));
  row.append(bar, waveform(whole), progress, error, expand, lanes);
  list.append(row);

  let layers;
  let piece; // The one layer that is listened to by itself.
  let context;
  let playing; // {out, press, start, sources, end}
  let wanted = false;
  let from = 0;
  let drag;
  let run;

  async function load() {
    const r = await fetch(file);
    if (!r.ok) throw new Error(`${file}: ${r.status}`);
    const all = await r.json();
    const { bpm } = all[0].patch.performance;
    layers = all.map((l, i) => ({
      ...l,
      color: `rgb(${FROM.map((c, k) => Math.round(c + ((TO[k] - c) * i) / Math.max(1, all.length - 1))).join(" ")})`,
      enters: (Math.min(...l.patch.performance.notes.map((n) => 4 * n.bar + n.beat)) * 60) / bpm,
      leaves: (Math.max(...l.patch.performance.notes.map((n) => 4 * n.bar + n.beat + n.length_beats)) * 60) / bpm,
    }));
    lanes.replaceChildren(...layers.map(lane));
    mix();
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
      meter.value = layers?.filter((l) => l.sound).length ?? 0;
      count.textContent = `${meter.value} of ${sounds}`;
    };
    counted();
    if (!layers) await load();
    const rest = layers.filter((l) => !l.sound);
    let failed = false;
    const done = (layer, sound) => {
      if (failed) return;
      layer.sound = sound;
      layer.controls.row.classList.remove("waiting");
      counted();
      draw(layer);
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
  function draw(layer) {
    const { canvas } = layer;
    const wide = canvas.clientWidth;
    if (!layer.sound || !wide) return;
    if (layer.wide !== wide) {
      const { buffer, at } = layer.sound;
      layer.peaks = peaks(buffer, wide, 2 * factor(layer.gain_db), at / duration, buffer.duration / duration);
      layer.wide = wide;
    }
    bars(canvas, layer.peaks, layer.color);
  }

  function drawWhole() {
    const wide = whole.canvas.clientWidth;
    if (wide) bars(whole.canvas, drawn(shape, wide), `rgb(${FROM.join(" ")})`, `rgb(${TO.join(" ")})`);
  }

  function show() {
    const on = playing || wanted;
    const mark = (b, use, what, mine) => {
      b.setAttribute("aria-label", `${mine ? "Pause" : "Play"} ${what}`);
      use.setAttribute("href", mine ? "#i-pause" : "#i-play");
      b.classList.toggle("busy", mine && wanted);
    };
    mark(toggle, symbol, name, on && !piece);
    for (const l of layers ?? []) mark(l.controls.play, l.controls.symbol, l.name, on && piece === l);
    showHead();
  }

  /** Where it plays or is paused. */
  const here = () => (playing ? Math.min(duration, Math.max(from, context.currentTime - playing.start)) : from);

  function showHead() {
    const at = drag ?? here();
    row.classList.toggle("positioned", Boolean(playing || at));
    const position = still.matches && drag === undefined ? Math.floor(at) : at;
    row.style.setProperty("--at", `${100 * position / duration}%`);
  }

  function wake() {
    context ??= newContext(() => playing && pause());
    context.resume();
  }

  function play() {
    wanted = false;
    wake();
    // Holds the sum of the layers under full scale.
    const press = new DynamicsCompressorNode(context, { threshold: -9, knee: 6, ratio: 12, attack: 0.002, release: 0.12 });
    const out = new GainNode(context, { gain: factor(-0.5) });
    if (from) out.gain.setValueAtTime(0, context.currentTime + 0.05).linearRampToValueAtTime(factor(-0.5), context.currentTime + 0.05 + FADE);
    press.connect(out).connect(context.destination);
    const end = setTimeout(() => {
      stop();
      from = 0;
      show();
    }, Math.max(0, (piece?.sound ? piece.sound.at + piece.sound.buffer.duration : duration) - from) * 1000 + 100);
    playing = { out, press, start: context.currentTime + 0.05 - from, sources: [], end };
    for (const layer of layers) if (layer.sound) join(layer);
    show();
    move();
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

  /** Goes on with one layer by itself, or with the mix. */
  function choose(layer) {
    pause();
    piece = layer;
    if (layers) mix();
  }

  /** A mute or a solo is about the mix, so it ends the listening to one layer. */
  function remix() {
    const on = playing || wanted;
    if (piece) choose();
    else mix();
    if (on && !playing) begin();
  }

  let frame;
  let tick;

  function move() {
    if (!playing) return;
    showHead();
    if (still.matches) tick = setTimeout(move, 1000);
    else frame = requestAnimationFrame(move);
  }

  // The waveform and gain all follow the same decision. Keep the
  // mute choices untouched until the last solo is cleared.
  function mix() {
    const soloing = layers.some((l) => l.solo);
    for (const layer of layers) {
      const on = piece ? layer === piece : soloing ? layer.solo : !layer.muted;
      const { mute, solo, row } = layer.controls;
      mute.disabled = soloing;
      mute.setAttribute("aria-pressed", !soloing && layer.muted);
      solo.setAttribute("aria-pressed", layer.solo);
      row.classList.toggle("quiet", !on);
      if (playing && layer.level && on !== layer.on) {
        const { gain } = layer.level;
        gain.cancelScheduledValues(context.currentTime);
        gain.setTargetAtTime(on ? factor(layer.gain_db) : 0, context.currentTime, FADE);
      }
      layer.on = on;
    }
  }

  function lane(layer) {
    const { name, about, patch } = layer;
    const row = element("li", "layer");
    row.classList.add("waiting");
    const play = button(`Play ${name}`);
    play.className = "play";
    const symbol = icon(play, "#i-play");
    play.onclick = () => {
      if (piece === layer && (playing || wanted)) return pause();
      choose(layer);
      if (from < layer.enters || from >= layer.leaves) from = layer.enters;
      begin();
    };
    const mute = button(`Mute ${name}`, "Mute");
    const solo = button(`Solo ${name}`, "Solo");
    layer.controls = { play, symbol, mute, solo, row };
    layer.muted = layer.solo = false;
    mute.onclick = () => {
      layer.muted = !layer.muted;
      remix();
    };
    solo.onclick = () => {
      layer.solo = !layer.solo;
      remix();
    };

    const info = element("div", "layer-info");
    const expand = disclosure(name, info, name, () => {
      if (!info.children.length) describe(info, name, patch);
    });
    row.append(play, expand, element("p", "hint", about), mute, solo, waveform(layer), info);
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
    seek(slider, {
      length: () => duration,
      at: () => here(),
      go: (at) => {
        stop();
        if (layer === whole && piece) choose();
        from = at;
        begin();
      },
      show: (at) => {
        drag = at;
        showHead();
      },
    });
    wave.append(layer.canvas, track, slider);
    return wave;
  }

  function describe(info, name, patch) {
    const count = patch.performance.notes.length;
    const open = button("Open in Synth", "Open in Synth");
    open.className = "solid";
    open.onclick = async () => {
      try {
        await openLayer(patch);
      } catch (e) {
        error.textContent = `Could not open ${name}. ${e.message}`;
      }
    };
    info.append(
      element("p", "hint", moduleNames(patch.instrument, modules).join(" · ")),
      element("span", "", `${count} ${count === 1 ? "note" : "notes"}`),
      open,
    );
  }

  addEventListener("sounds", (e) => e.detail !== row && pause());
  toggle.onclick = () => {
    if (!piece && (playing || wanted)) return pause();
    if (piece) choose();
    begin();
  };
  let resized;
  new ResizeObserver(() => {
    clearTimeout(resized);
    resized = setTimeout(() => {
      drawWhole();
      layers?.forEach(draw);
    }, 150);
  }).observe(row);

  return pause;
}
