const $ = (id) => document.getElementById(id);
const element = (tag, textContent, props) => Object.assign(document.createElement(tag), { textContent }, props);
const names = new Map(Object.entries({
  osc: "Oscillator", amp: "Amplifier", adsr: "ADSR", lfo: "LFO", eq: "EQ", svf: "SVF",
  tune_st: "Tuning", fine_cents: "Fine tune", fixed_hz: "Fixed pitch", pm_depth: "PM depth", fm_depth: "FM depth",
}));
function title(id) {
  const name = id.replace(/_(hz|cents|st|ms|db|s)$/, "").replaceAll("_", " ");
  return names.get(id) ?? name.replace(/^./, (c) => c.toUpperCase());
}
const nodes = (p) => [...p.instrument.voice_nodes, ...(p.instrument.shared_nodes ?? [])];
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
  const { min, max, whole, unit = "", id } = spec;
  const log = spec.modulate_in === "octaves";
  const box = element("div", "", { className: "numeric" });
  const input = element("input", "", { type: "number", min, max, step: whole ? 1 : "any", value, required: true });
  const steps = whole && !log ? max - min : 1000;
  const slide = element("input", "", { type: "range", min: 0, max: steps });
  for (const control of [slide, input]) control.setAttribute("aria-label", title(id));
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
    select.setAttribute("aria-label", title(spec.id));
    const choices = spec.options ?? [false, true];
    for (const x of choices) select.add(new Option(x === true ? "On" : x === false ? "Off" : title(x), x));
    select.value = value;
    select.onchange = () => set(choices[select.selectedIndex]);
    return select;
  }
  return numeric(spec, value, set);
}

/** Connections can name a source directly, with a gain, or in a sum. */
function connected(patch, node) {
  const reads = (input) => Array.isArray(input) ? input.some(reads) : (input.from ?? input) === node.id;
  return Object.keys(node.inputs ?? {}).length > 0 ||
    nodes(patch).some((n) => Object.values(n.inputs ?? {}).some(reads)) ||
    patch.instrument.modulation?.some((r) => r.from === node.id || r.via === node.id || r.to.startsWith(`${node.id}.`));
}

/** A module edits the same text as the sliders. */
export function builder(catalog, change, macro) {
  const modules = new Map(catalog.map((m) => [m.type, m]));
  let selected;
  let previous;
  let patch;

  function inspect() {
    const node = nodes(patch).find((n) => n.id === selected);
    const module = modules.get(node.type);
    for (const b of $("nodes").querySelectorAll("button")) b.setAttribute("aria-pressed", b.value === selected);
    $("module-title").textContent = title(node.type);
    $("module-help").textContent = module.summary;
    const panel = $("parameters");
    panel.replaceChildren();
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
      const set = (x) => change((p) => {
        const n = nodes(p).find((n) => n.id === node.id);
        (n.params ??= {})[id] = x;
      });
      if (id === "bank" && node.params?.frames?.length) {
        row.append(element("strong", title(id)), element("p", "Custom frames replace this bank. Edit them in JSON."));
      } else if (automated) {
        row.append(element("strong", title(id)), element("p", "Controlled by automation in the patch."));
      } else if (knob) {
        const control = macro(knob);
        const moving = control.moves(patch);
        row.append(
          element("strong", `${title(id)} · ${knob.name}`),
          numeric({ id: knob.name, min: 0, max: 1 }, control.get(patch), (x) => change((p) => control.set(p, x))),
          element("p", moving ? "Moving this macro replaces its automation." : help),
        );
        const map = knob.maps.find((m) => m.to === path);
        const limits = element("details", "");
        limits.append(element("summary", spec.unit ? `Macro range (${spec.unit})` : "Macro range"));
        for (const [end, label] of [["min", "At 0"], ["max", "At 1"]]) {
          const bound = element("label", label);
          const input = element("input", "", {
            type: "number", min: spec.min, max: spec.max, step: "any", required: true, value: map[end],
          });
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
        row.append(waveform(id, value, set));
      } else {
        row.append(element("strong", title(id)), field(spec, value, set), element("p", help));
      }
      const routes = patch.instrument.modulation?.filter((r) => r.to === path);
      if (routes?.length) {
        const sources = routes.map((r) => r.via ? `${r.from} via ${r.via}` : r.from);
        row.append(element("p", `Modulated by ${sources.join(", ")}.`));
      }
      panel.append(row);
    }
  }

  return (p, reset = false) => {
    patch = p;
    if (reset) {
      previous = selected = undefined;
      $("nodes").replaceChildren();
      $("parameters").replaceChildren();
      $("module-title").textContent = $("module-help").textContent = "";
      $("complex").hidden = true;
      if (!patch) return; // A draft or link still needs checking.
    }
    const list = nodes(patch);
    const key = JSON.stringify([patch.instrument.voice_nodes.length, list, patch.instrument.macros,
      patch.instrument.modulation, patch.performance.macros, patch.performance.automation]);
    if (document.activeElement !== $("instrument-name")) $("instrument-name").value = patch.instrument.name ?? "";
    if (key === previous) return;
    previous = key;
    if (!list.some((n) => n.id === selected)) selected = list[0].id;
    const focus = [...$("parameters").querySelectorAll("input,select,button")].indexOf(document.activeElement);
    const open = [...$("parameters").querySelectorAll("details")].map((d) => d.open);
    const { scrollTop, scrollLeft } = $("nodes");
    $("nodes").replaceChildren();
    for (const [label, group] of [["Voice", patch.instrument.voice_nodes], ["Shared", patch.instrument.shared_nodes]]) {
      if (!group?.length) continue;
      $("nodes").append(element("h3", label));
      for (const n of group) {
        const b = element("button", title(n.type), { type: "button", value: n.id });
        b.append(element("small", n.id));
        b.onclick = () => {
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
  };
}
