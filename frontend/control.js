// {control} items: an input (slider, dropdown, toggle) whose change goes to the `onControl` of the
// code that mounted it (outputs.js), which sets the kernel variable and runs the `:runs:` cells.
// The .control elements keep their {name, value} on `_ctl`. Dragging fires oninput continuously:
// the change is handed on only after it settles.
const SLIDER_DEBOUNCE_MS = 300;

/**
 * Hand every control under `root` with its variable's current value to `set(name, value)`, once
 * per variable: when the kernel becomes ready, after a restart, after a deck load.
 */
export function applyAll(root, set) {
  const seen = new Set();
  for (const b of root.querySelectorAll(".control"))
    if (b._ctl && !seen.has(b._ctl.name)) {
      seen.add(b._ctl.name);
      set(b._ctl.name, b._ctl.value());
    }
}

/**
 * Build the control for a {control} item into `slot`; a change calls `onControl({name, value,
 * runs})` with the item's variable, its new value and the ids of its `runs` cells.
 */
export function fill(slot, it, onControl) {
  const o = it.opts,
    kind = o.kind || "slider",
    box = document.createElement("label"),
    name = document.createElement("span"),
    read = document.createElement("output");
  box.className = "control";
  name.textContent = o.label || o.var;
  let input;
  if (kind === "dropdown") {
    // the value is always one of the listed options
    input = document.createElement("select");
    for (const v of (o.options || "").split("|").filter(Boolean)) input.add(new Option(v, v));
    if (o.value && [...input.options].some((x) => x.value === o.value)) input.value = o.value;
  } else if (kind === "toggle") {
    Object.assign((input = document.createElement("input")), {
      type: "checkbox",
      checked: /^(true|1|on)$/i.test(o.value || ""),
    });
  } else {
    Object.assign((input = document.createElement("input")), {
      type: "range",
      min: o.min ?? 0,
      max: o.max ?? 100,
      step: o.step ?? 1,
    });
    input.value = o.value ?? input.min;
  }
  const value = () =>
    // numbers parsed, never raw text
    kind === "toggle" ? input.checked : kind === "dropdown" ? input.value : Number(input.value);
  let t;
  const show = () => {
    read.textContent = kind === "toggle" ? "" : String(value());
  };
  input.oninput = () => {
    show();
    clearTimeout(t);
    t = setTimeout(
      () =>
        onControl?.({
          name: o.var,
          value: value(),
          runs: (o.runs || "").split(/\s+/).filter(Boolean),
        }),
      kind === "slider" ? SLIDER_DEBOUNCE_MS : 0,
    );
  };
  box._ctl = { name: o.var, value };
  show();
  box.append(name, input, read);
  slot.append(box);
}
