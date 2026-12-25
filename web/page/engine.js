// Asks the worker. A new request ends the one before.
export const RATE = 48000;
const MOST_SECONDS = 60;

export class Replaced extends Error {}

const module = fetch("autosynth.wasm")
  .then((r) => (r.ok ? r.arrayBuffer() : Promise.reject(new Error(`autosynth.wasm: ${r.status}`))))
  .then((b) => WebAssembly.compile(b));

let worker;
let current;

function end(error, answer) {
  const { resolve, reject, timer } = current;
  current = undefined;
  clearTimeout(timer);
  if (error) reject(error);
  else resolve(answer);
}

function kill(error) {
  if (!current) return;
  worker.terminate();
  worker = undefined;
  end(error);
}

async function ask(call, input, rate) {
  const m = await module;
  kill(new Replaced());
  if (!worker) {
    worker = new Worker("worker.js");
    worker.onmessage = ({ data }) => end(data.error && new Error(data.error), data.answer);
    worker.onerror = () => kill(new Error("The engine did not start."));
  }
  return new Promise((resolve, reject) => {
    const late = new Error(`The render was stopped after ${MOST_SECONDS} s.`);
    current = { resolve, reject, timer: setTimeout(kill, MOST_SECONDS * 1000, late) };
    worker.postMessage({ module: m, call, input, rate });
  });
}

/** The presets: `[{id, about, patch}]`. */
export const presets = async () =>
  (await ask("list_presets")).map(({ id, file }) => ({
    id,
    about: file.about,
    patch: { instrument: file.instrument, performance: file.example },
  }));

/** Renders the text of a patch: a sound, or `{issues}`. */
export const render = (text) => ask("render", new TextEncoder().encode(text));

/** The loudness of an AudioBuffer in LUFS, or null. */
export function loudness(buffer) {
  const left = buffer.getChannelData(0);
  const right = buffer.getChannelData(buffer.numberOfChannels > 1 ? 1 : 0);
  const both = new Float32Array(2 * left.length);
  for (let i = 0; i < left.length; i++) {
    both[2 * i] = left[i];
    both[2 * i + 1] = right[i];
  }
  return ask("measure_loudness", new Uint8Array(both.buffer), buffer.sampleRate);
}

/** Shows why a patch was refused. */
export function showIssues(box, title, issues = []) {
  const p = document.createElement("p");
  p.textContent = title;
  const list = document.createElement("ul");
  for (const { path, problem, allowed } of issues) {
    const li = document.createElement("li");
    const code = document.createElement("code");
    code.textContent = path;
    li.append(code, `: ${problem}`, allowed ? ` (allowed: ${allowed})` : "");
    list.append(li);
  }
  box.replaceChildren(p, ...(issues.length ? [list] : []));
}

/** Gives a file to save. */
export function save(name, content, type) {
  const a = document.createElement("a");
  a.href = URL.createObjectURL(new Blob([content], { type }));
  a.download = name;
  a.click();
  setTimeout(URL.revokeObjectURL, 10000, a.href);
}
