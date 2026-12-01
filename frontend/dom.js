// The DOM builders every module shares, and the test of whether a key event belongs to a field;
// there is no framework, so all UI is built with these. Imported by most UI modules (editor,
// format, panes, present, runtime, ...). Pure: touches no shared state.
/**
 * Create an element: el(tag, className, text, parent). Empty className/text are skipped; if
 * `parent` is given the element is appended to it. Returns the element.
 */
export const el = (tag, cls, text, parent) => {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (text) e.textContent = text;
  parent?.append(e);
  return e;
};
/** @typedef {{ dataset?: object, [property: string]: unknown }} Props */
/**
 * Create an element from properties: h(tag, props, ...children). `props` is assigned onto the
 * element (so `onclick`, `title`, `className` work) except `dataset`, which is merged into
 * element.dataset.
 */
export const h = (tag, { dataset, ...p } = /** @type {Props} */ ({}), ...kids) => {
  const e = Object.assign(document.createElement(tag), p);
  Object.assign(e.dataset, dataset);
  e.append(...kids);
  return e;
};
/**
 * Create an SVG element: svgEl(tag, attrs, style). `attrs` become attributes, `style` is assigned
 * onto element.style. Returns the element.
 */
export const svgEl = (tag, attrs = {}, style = {}) => {
  const e = document.createElementNS("http://www.w3.org/2000/svg", tag);
  for (const [k, v] of Object.entries(attrs)) e.setAttribute(k, v);
  Object.assign(e.style, style);
  return e;
};

/** True when the key's target is a field or editor that keeps its own keys. */
export const inField = (e) =>
  !!(/** @type {Element} */ (e.target).closest?.(".cm-editor, input, select, textarea, dialog"));
