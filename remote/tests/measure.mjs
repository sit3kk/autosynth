// Run after remote/build.sh. Measure the same Wasm instance across the whole bank.
import { readFileSync } from "node:fs";
import { engine } from "../worker/engine.js";

const module = new WebAssembly.Module(readFileSync(new URL("../dist/autosynth.wasm", import.meta.url)));
if (WebAssembly.Module.imports(module).length) throw Error("unexpected host imports");
const one = engine(module);
const context = { origin: "https://a.test", folder: "https://a.test/s/test/", expires: "later" };
function call(name, args) {
  const params = { name, arguments: args };
  const body = new TextEncoder().encode(JSON.stringify({ jsonrpc: "2.0", id: 1, method: "tools/call", params }));
  const start = process.cpuUsage();
  const looked = one.look(context, body);
  if (looked.tool !== name) throw Error(JSON.stringify(looked));
  let done;
  try {
    done = one.run(context, body);
  } catch (error) {
    if (!error.short) throw error;
    done = one.run({ ...context, refuse: "Wasm memory exhausted" }, body);
  }
  const { user, system } = process.cpuUsage(start);
  const result = JSON.parse(done.text).result.structuredContent;
  const bytes = (done.wav?.length ?? 0) + (done.mp3?.length ?? 0);
  return { result, bytes, memory: one.memory(), cpuMs: (user + system) / 1000 };
}

const { presets } = call("list_modules", {}).result;
const rows = [];
if (process.argv.includes("--audit")) {
  for (const { id } of presets) {
    const { result, cpuMs, memory } = call("audit_patch", { preset: id });
    const row = { id, cpuMs, memory, pass: result.pass, probes: result.probes, refusal: result.issues?.[0].problem };
    console.log(JSON.stringify(row));
    rows.push(row);
  }
  console.log("audits", rows.length, "refused", rows.filter((r) => r.refusal).length);
  for (const key of ["cpuMs", "memory"]) {
    console.log(key, rows.reduce((a, b) => b[key] > a[key] ? b : a));
  }
  console.log("Node peak RSS in KiB", process.resourceUsage().maxRSS);
  process.exitCode = rows.some((r) => r.refusal) ? 1 : 0;
} else {
  renderBank();
}

function renderBank() {
  function measure(label, args) {
    const { result, ...row } = call("render_patch", { file: "a.wav", ...args });
    rows.push({ label, ...row, estimate: result.report?.cost.memory_bytes, refusal: result.issues?.[0].problem });
    console.log(JSON.stringify(rows.at(-1)));
  }
  for (const { id } of presets) measure(id, { preset: id });
  console.log("presets", presets.length, "rendered", rows.filter((r) => r.bytes).length);
  const frames = Array.from({ length: 32 }, () => ({ points: [[0, 1], [0.5, 1], [0.5, -1], [1, -1]] }));
  for (const beats of [4, 60, 62]) {
    const patch = {
      instrument: {
        voice_nodes: [
          { id: "mod", type: "osc" },
          { id: "wave", type: "wavetable", params: { frames, fm_depth: 1 }, inputs: { fm: "mod" } },
        ],
        voice_out: "wave",
      },
      performance: { beats, bpm: 120, notes: [{ bar: 0, beat: 0, length_beats: 2, note: "C4" }] },
    };
    measure("custom-" + beats, { patch });
  }
  for (const key of ["memory", "cpuMs", "bytes", "estimate"]) {
    const peak = (rows) => rows.reduce((a, b) => ((b[key] ?? 0) > (a[key] ?? 0) ? b : a));
    console.log(key, peak(rows.slice(0, presets.length)), peak(rows));
  }
  console.log("Node peak RSS in KiB", process.resourceUsage().maxRSS);
}
