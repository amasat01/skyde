// Sparklines and still pictures of the graph views: pure helpers (no plugin state).

/**
 * The `points` attribute of a polyline that draws `values` (a typed array) in a `width` x `height`
 * box, the lowest value at the bottom and the highest at the top; a flat signal runs through the
 * middle.
 */
export function sparkPoints(values, width, height) {
  const lo = Math.min(...values),
    span = Math.max(...values) - lo,
    last = Math.max(values.length - 1, 1);
  return Array.from(values, (v, i) => {
    const level = span > 0 ? (v - lo) / span : 0.5;
    return `${((i * width) / last).toFixed(1)},${(height - level * height).toFixed(1)}`;
  }).join(" ");
}

// the presentation properties an <svg> copy needs to look the same once it is an image, where the
// page's style sheets and custom properties no longer apply
const LOOK = ["fill", "stroke", "stroke-width", "font-family", "font-size", "font-weight"];

/**
 * A PNG Blob of the live <svg> element `svg`, `width` x `height` px: a copy with every element's
 * computed look written onto it, drawn through an image onto a canvas.
 */
export function svgToPng(svg, width, height) {
  const copy = /** @type {SVGSVGElement} */ (svg.cloneNode(true)),
    live = [svg, ...svg.querySelectorAll("*")],
    flat = [copy, ...copy.querySelectorAll("*")];
  live.forEach((from, i) => {
    const look = getComputedStyle(from);
    for (const name of LOOK) flat[i].style.setProperty(name, look.getPropertyValue(name));
  });
  copy.setAttribute("width", String(width));
  copy.setAttribute("height", String(height));
  copy.setAttribute("xmlns", "http://www.w3.org/2000/svg");
  return new Promise((done, fail) => {
    const image = new Image(),
      canvas = Object.assign(document.createElement("canvas"), { width, height });
    image.onload = () => {
      canvas.getContext("2d").drawImage(image, 0, 0, width, height);
      canvas.toBlob((blob) => (blob ? done(blob) : fail(new Error("the picture is empty"))));
    };
    image.onerror = () => fail(new Error("the graph could not be drawn as a picture"));
    const text = new XMLSerializer().serializeToString(copy);
    image.src = `data:image/svg+xml;charset=utf-8,${encodeURIComponent(text)}`;
  });
}
