// The bridge exposes only this instance's parameters and patch document.
const send = (message) => window.webkit.messageHandlers.synth.postMessage(message);
const program = $("program");
const text = $("patch");
let base, patch, refresh, custom;
let stale = false;
let dragging;
function finish() {
  if (!dragging) return;
  dragging = undefined;
  send("end").catch((e) => status(e.message, true));
}
window.addEventListener("blur", finish);
window.addEventListener("pointerup", finish);
window.addEventListener("pointercancel", finish);
document.addEventListener("visibilitychange", finish);
let revision = 0;
let busy = false;
let dirty = false;
const sliders = new Map();

function status(message, error = false) {
  $("status").classList.toggle("error", error);
  $("status").textContent = message;
}
function enable() {
  program.disabled = $("open").disabled = dirty || busy;
  $("revert").disabled = !dirty || busy;
  $("apply").disabled = stale || !dirty || busy;
  for (const input of $("macros").querySelectorAll("input")) input.disabled = stale || busy;
  text.disabled = busy;
  $("builder").inert = busy;
}
function draft(raw) {
  dirty = true;
  if (raw) $("builder").hidden = true;
  enable();
  status("Apply to replace the project’s JSON sound. Closing the editor discards this draft.");
}
function change(edit) {
  edit(patch);
  text.value = JSON.stringify(patch, null, 2);
  draft(false);
  inspectLive();
}

// The example is saved intact but its automation does not run in a DAW.
function inspectLive(reset = false) {
  refresh({ instrument: patch.instrument, performance: { macros: patch.performance.macros } }, reset);
}
const macro = ({ name, default: initial }) => ({
  get: (p) => p.performance.macros?.[name] ?? initial,
  set: (p, x) => { p.performance.macros = { ...p.performance.macros, [name]: x }; },
  hint: () => ({ note: "Base value before the live offset." }),
});

function slider(index, label, min) {
  const box = element("div", "", { className: "slider" });
  const input = element("input", "", { id: "knob-" + index, type: "range", min, max: 1, step: .001 });
  const out = element("output", "");
  function show(x) {
    input.value = x;
    out.value = x.toFixed(3);
    input.style.setProperty("--from", (Math.min(x, 0) - min) / (1 - min));
    input.style.setProperty("--to", (Math.max(x, 0) - min) / (1 - min));
  }
  const key = base;
  input.onpointerdown = () => {
    finish();
    dragging = input;
    send("begin " + key + " " + index).catch((e) => status(e.message, true));
  };
  input.onblur = () => {
    if (dragging === input) finish();
  };
  input.oninput = () => {
    show(input.valueAsNumber);
    send("set " + key + " " + index + " " + input.value).catch((e) => status(e.message, true));
  };
  sliders.set(index, (x) => { if (!input.matches(":active")) show(x); });
  box.append(element("label", label, { htmlFor: input.id }), out, input);
  $("macros").append(box);
}

async function sync(force = false) {
  const current = revision;
  const [key, ...values] = (await send("state")).split(" ");
  const [index, saved] = key.split(":").map(Number);
  if (current !== revision) return;
  custom.disabled = !saved;
  if (force || (key !== base && !dirty)) {
    const source = await send("read " + key);
    if (current !== revision || (!force && dirty)) return;
    const file = JSON.parse(source);
    patch = { instrument: file.instrument, performance: file.performance ?? file.example };
    text.value = source;
    finish();
    base = key;
    dirty = false;
    program.value = saved && index === saved ? "custom" : String(index);
    sliders.clear();
    $("macros").replaceChildren();
    patch.instrument.macros?.forEach((m, i) => slider(i + 1, m.name, -1));
    slider(7, "Output", 0);
    $("builder").hidden = false;
    inspectLive(true);
    status("Macro offsets and output are live. Apply module edits to hear them.");
  }
  const changed = key !== base;
  if (stale !== changed) {
    finish();
    stale = changed;
    enable();
    if (!stale && dirty) status("The original sound is active again. Apply or revert your draft.");
  }
  if (stale) {
    status("The host changed sound. Copy your draft before reverting.", true);
    $("apply").disabled = true;
    return;
  }
  for (const [i, show] of sliders) show(Number(values[i - 1]));
}

async function action(work) {
  if (busy) return;
  finish();
  revision++;
  busy = true;
  enable();
  try {
    await work();
  } catch (e) {
    const index = Number(base?.split(":")[0]);
    program.value = index >= custom.index ? "custom" : String(index);
    status(e.message, true);
  } finally {
    busy = false;
    enable();
  }
}

async function start() {
  const catalog = JSON.parse(await send("modules"));
  refresh = builder(new Map(catalog.map((m) => [m.type, m])), change, macro);
  (await send("programs")).split("\n").forEach((name, i) => program.add(new Option(name, i)));
  custom = new Option("Project JSON", "custom");
  program.add(custom);
  program.onchange = () => action(async () => {
    await send("choose " + program.value);
    await sync(true);
  });
  $("instrument-name").onchange = (e) => change((p) => { p.instrument.name = e.target.value; });
  text.oninput = () => draft(true);
  $("revert").onclick = () => action(() => sync(true));
  $("apply").onclick = () => action(async () => {
    await send("apply " + base + " " + text.value);
    await sync(true);
  });
  $("open").onclick = () => $("file").click();
  $("file").onchange = (e) => {
    const file = e.target.files[0];
    e.target.value = "";
    if (!file) return;
    action(async () => {
      if (file.size > 1048576) throw Error("JSON exceeds 1 MiB.");
      text.value = await file.text();
      $("code").open = true;
      draft(true);
    });
  };
  await action(() => sync(true));
  async function poll() {
    try {
      if (!busy && !document.hidden) await sync();
    } catch (e) {
      status(e.message, true);
    }
    setTimeout(poll, 250);
  }
  poll();
}
start().catch((e) => status(e.message, true));
