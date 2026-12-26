const $ = (id) => document.getElementById(id);
const element = (tag, textContent, props) => Object.assign(document.createElement(tag), { textContent }, props);
const names = new Map(Object.entries({
  osc: "Oscillator", amp: "Amplifier", adsr: "Envelope (ADSR)", points: "Point envelope", lfo: "LFO", eq: "EQ", svf: "SVF",
  tune_st: "Tuning", fine_cents: "Fine tune", fixed_hz: "Fixed pitch", pm_depth: "PM depth", fm_depth: "FM depth",
}));
function title(id) {
  const name = id.replace(/_(hz|cents|st|ms|db|s)$/, "").replaceAll("_", " ");
  return names.get(id) ?? name.replace(/^./, (c) => c.toUpperCase());
}
const nodes = (p) => [...p.instrument.voice_nodes, ...(p.instrument.shared_nodes ?? [])];
/** What a macro moves, in the words of Modules: "Filter cutoff" for `lid.cutoff_hz`. */
export function targetName({ instrument }, to) {
  const [id, param] = to.split(".");
  const node = [instrument.voice_nodes, instrument.shared_nodes].flat().find((n) => n?.id === id);
  if (!node || !param) return to;
  return `${title(node.type)} ${title(param).replace(/^[A-Z](?=[a-z])/, (c) => c.toLowerCase())}`;
}
const waves = {
  sine: "M1 12C9 -1 15 -1 23 12S37 25 45 12",
  triangle: "M1 12L12 3 34 21 45 12",
  saw: "M1 12L12 3V21L34 3V21L45 12",
  pulse: "M1 21H8V3H23V21H38V3H45",
};

function waveform(id, value, set) {
  const box = element("div", "", { className: "waves" });
  for (const [name, d] of Object.entries(waves)) {
    const button = element("button", title(name), { type: "button" });
    button.onclick = () => {
      for (const b of box.children) b.setAttribute("aria-pressed", b === button);
      set(name);
    };
    button.setAttribute("aria-pressed", name === value);
    const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
    svg.setAttribute("viewBox", "0 0 46 24");
    const path = document.createElementNS(svg.namespaceURI, "path");
    path.setAttribute("d", d);
    svg.append(path);
    button.prepend(svg);
    box.append(button);
  }
  box.setAttribute("role", "group");
  box.setAttribute("aria-label", title(id));
  return box;
}

function numeric(spec, value, set) {
  const { min, max, whole, unit = "" } = spec;
  const log = spec.modulate_in === "octaves";
  const box = element("div", "", { className: "numeric" });
  const input = element("input", "", { type: "number", min, max, step: whole ? 1 : "any", value, required: true });
  const steps = whole && !log ? max - min : 1000;
  const slide = element("input", "", { type: "range", min: 0, max: steps });
  const show = (x) => {
    slide.value = steps * (log ? Math.log(x / min) / Math.log(max / min) : (x - min) / (max - min));
    slide.setAttribute("aria-valuetext", `${x} ${unit}`);
  };
  show(value);
  slide.oninput = () => {
    const t = slide.valueAsNumber / steps;
    const x = log ? min * (max / min) ** t : min + (max - min) * t;
    input.value = Math.min(max, Math.max(min, whole ? Math.round(x) : Number(x.toPrecision(5))));
    slide.setAttribute("aria-valuetext", `${input.value} ${unit}`);
  };
  slide.onchange = () => set(input.valueAsNumber);
  input.onchange = () => {
    if (!input.reportValidity()) {
      input.value = value;
      return;
    }
    show(input.valueAsNumber);
    set(input.valueAsNumber);
  };
  box.append(slide, input, element("span", unit));
  return box;
}

function field(spec, value, set) {
  if (spec.options || typeof value === "boolean") {
    const select = element("select", "");
    const choices = spec.options ?? [false, true];
    for (const x of choices) select.add(new Option(x === true ? "On" : x === false ? "Off" : title(x), x));
    select.value = value;
    select.onchange = () => set(choices[select.selectedIndex]);
    return select;
  }
  return numeric(spec, value, set);
}

/** A port takes a name, a source with a gain, or a sum of either. */
function sources(node) {
  return Object.values(node.inputs ?? {}).flat().map((input) => input.from ?? input);
}

/** Work back from the output. Parallel sources share a step. Only audio
    inputs count here, so a gain envelope or modulation stays off the path. */
function chain(instrument, modules) {
  const { voice_nodes: voice, shared_nodes: shared = [], voice_out, voice_buses, out = "voices" } = instrument;
  const byId = new Map([...voice, ...shared].map((n) => [n.id, n]));
  const step = new Map();
  function visit(id) {
    if (id === "voices" || id.startsWith("voices.")) {
      visit(id === "voices" ? voice_out : voice_buses[id.slice(7)]);
      return 0; // Shared steps start after the voices.
    }
    if (step.has(id)) return step.get(id);
    const node = byId.get(id);
    if (!node || modules.get(node.type).output !== "audio") return 0; // e.g. note.velocity or an envelope
    const depth = 1 + Math.max(0, ...sources(node).map(visit));
    step.set(id, depth);
    return depth;
  }
  visit(out);
  const path = (group) => group.filter((n) => step.has(n.id)).sort((a, b) => step.get(a.id) - step.get(b.id));
  const others = (group) => group.filter((n) => !step.has(n.id));
  const groups = [
    ["Voice · each note", path(voice)],
    ["Shared · all notes", path(shared)],
    ["Controls and other sources · voice", others(voice)],
    ["Controls and other sources · shared", others(shared)],
  ].filter(([, group]) => group.length);
  return { groups, step };
}

/** The same order and names as the builder, in a line for a layer. */
export function moduleNames(instrument, modules) {
  const { groups } = chain(instrument, modules);
  return groups.flatMap(([, group]) => group.map((node) => title(node.type)));
}

function connected(patch, node) {
  return Object.keys(node.inputs ?? {}).length > 0 ||
    nodes(patch).some((n) => sources(n).includes(node.id)) ||
    patch.instrument.modulation?.some((r) => r.from === node.id || r.via === node.id || r.to.startsWith(`${node.id}.`));
}

// The main choice of sound, even when the instrument uses the default.
const mainChoices = new Set(["wave", "shape", "bank", "color", "model", "mode", "circuit", "voice", "character", "stages", "on"]);

/** A module edits the same text as the sliders. */
export function builder(modules, change, macro) {
  const editedExtras = new Set();
  let selected;
  let previous;
  let patch;
  let typing;

  function inspect() {
    const node = nodes(patch).find((n) => n.id === selected);
    const module = modules.get(node.type);
    for (const b of $("nodes").querySelectorAll("button")) b.setAttribute("aria-pressed", b.value === selected);
    $("module-title").textContent = `${title(node.type)} · ${node.id}`;
    $("module-help").textContent = module.summary;
    const panel = $("parameters");
    panel.replaceChildren();
    const more = [];
    $("complex").hidden = !connected(patch, node);
    for (const spec of module.params) {
      const { id, help } = spec;
      const path = `${node.id}.${id}`;
      const knob = patch.instrument.macros?.find((m) => m.maps.some((map) => map.to === path));
      const automated = patch.performance.automation?.some((l) => l.target === path);
      const value = node.params?.[id] ?? spec.default;
      if (!["string", "boolean", "number"].includes(typeof value)) {
        $("complex").hidden = false;
        continue;
      }
      const row = element("div", "", { className: "setting" });
      const heading = knob ? `${title(id)} · ${knob.name}` : title(id);
      const port = module.inputs.find((input) => id === input.id + "_depth");
      const missing = port && ![node.inputs?.[port.id]].flat().filter(Boolean).length;
      const routes = patch.instrument.modulation?.filter((r) => r.to === path);
      const key = `${node.type}.${path}`;
      const explicit = Object.hasOwn(node.params ?? {}, id) && !editedExtras.has(key);
      const first = explicit || knob || routes?.length || automated || mainChoices.has(id);
      const set = (x) => change((p) => {
        const n = nodes(p).find((n) => n.id === node.id);
        (n.params ??= {})[id] = x;
        // Writing a default into the patch must not move its control on the next render.
        if (!first) editedExtras.add(key);
      }, node.id);
      if (id === "bank" && node.params?.frames?.length) {
        row.append(element("strong", title(id)), element("p", "Custom frames replace this bank. Edit them in JSON."));
      } else if (automated) {
        row.append(element("strong", title(id)), element("p", "The patch changes this setting as it plays."));
      } else if (knob) {
        const control = macro(knob);
        const { note } = control.hint(patch);
        row.append(
          element("strong", heading),
          numeric({ min: 0, max: 1 }, control.get(patch), (x) => change((p) => control.set(p, x))),
          element("p", [help, note].filter(Boolean).join(" · ")),
        );
        const map = knob.maps.find((m) => m.to === path);
        const limits = element("details", "");
        limits.append(element("summary", spec.unit ? `Macro range (${spec.unit})` : "Macro range"));
        for (const [end, label] of [["min", "At 0"], ["max", "At 1"]]) {
          const bound = element("label", label);
          const input = element("input", "", {
            type: "number", min: spec.min, max: spec.max, step: "any", required: true, value: map[end],
          });
          input.setAttribute("aria-label", `${heading} · ${label}`);
          input.onchange = () => {
            if (!input.reportValidity()) {
              input.value = map[end];
              return;
            }
            change((p) => {
              const m = p.instrument.macros.find((m) => m.name === knob.name);
              m.maps.find((x) => x.to === path)[end] = input.valueAsNumber;
            });
          };
          bound.append(input);
          limits.append(bound);
        }
        row.append(limits);
      } else if (node.type === "osc" && id === "wave") {
        row.classList.add("waveform");
        row.append(waveform(id, value, set), element("p", help));
      } else {
        row.append(element("strong", title(id)), field(spec, value, set), element("p", help));
      }
      if (routes?.length) {
        const sources = routes.map((r) => r.via ? `${r.from} via ${r.via}` : r.from);
        row.append(element("p", `Modulated by ${sources.join(", ")}.`));
      }
      if (missing) row.append(element("p", `Connect ${port.id.toUpperCase()} in JSON.`));
      const descriptions = [...row.querySelectorAll("p")].map((p, i) => (p.id = `help-${id}-${i}`));
      for (const control of row.querySelectorAll("input,select,button")) {
        if (control.type !== "button" && !control.getAttribute("aria-label")) control.setAttribute("aria-label", heading);
        control.setAttribute("aria-describedby", descriptions.join(" "));
        if (missing && !knob) control.disabled = true;
        if (control.type === "number") {
          const commit = control.onchange;
          control.oninput = () => (typing = control);
          control.onchange = () => {
            typing = undefined;
            commit();
          };
          control.onblur = () => {
            if (typing !== control) return;
            typing = undefined;
            refresh(patch);
          };
        }
      }
      if (first) panel.append(row);
      else more.push(row);
    }
    if (more.length) {
      const fold = element("details", "", { className: "more" });
      const fields = element("div", "", { className: "settings" });
      fields.append(...more);
      fold.append(element("summary", `More settings (${more.length})`), fields);
      panel.append(fold);
    }
  }

  return refresh;

  function refresh(p, reset = false) {
    patch = p;
    if (reset) {
      typing = undefined;
      editedExtras.clear();
      previous = selected = undefined;
      $("nodes").replaceChildren();
      $("parameters").replaceChildren();
      $("module-title").textContent = $("module-help").textContent = "";
      $("complex").hidden = true;
      if (!patch) return; // A draft or link still needs checking.
    }
    const list = nodes(patch);
    const key = JSON.stringify([patch.instrument, patch.performance.macros, patch.performance.automation]);
    if (document.activeElement !== $("instrument-name")) $("instrument-name").value = patch.instrument.name ?? "";
    if (key === previous) return;
    // A render for the previous setting may finish midway through typing.
    if (typing && document.activeElement === typing) return;
    previous = key;
    const { groups, step } = chain(patch.instrument, modules);
    if (!list.some((n) => n.id === selected)) selected = groups[0][1][0].id;
    const focus = [...$("parameters").querySelectorAll("input,select,button")].indexOf(document.activeElement);
    const open = [...$("parameters").querySelectorAll("details")].map((d) => d.open);
    const { scrollTop, scrollLeft } = $("nodes");
    $("nodes").replaceChildren();
    for (const [label, group] of groups) {
      $("nodes").append(element("h3", label));
      for (const n of group) {
        const b = element("button", title(n.type), { type: "button", value: n.id });
        if (step.has(n.id)) b.dataset.step = String(step.get(n.id));
        b.append(element("small", n.id));
        b.onclick = () => {
          if (selected === n.id) return;
          selected = n.id;
          inspect();
        };
        $("nodes").append(b);
      }
    }
    Object.assign($("nodes"), { scrollTop, scrollLeft });
    inspect();
    $("parameters").querySelectorAll("details").forEach((d, i) => (d.open = Boolean(open[i])));
    $("parameters").querySelectorAll("input,select,button")[focus]?.focus({ preventScroll: true });
  }
}
