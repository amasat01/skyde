([roles, logoSels, hl]) => {
  const cv = document.createElement('canvas'); cv.width = cv.height = 1;
  const g = cv.getContext('2d', {willReadFrequently: true});
  const rgba = c => { g.clearRect(0,0,1,1); g.fillStyle = '#000'; g.fillStyle = c;
    g.fillRect(0,0,1,1);
    const d = g.getImageData(0,0,1,1).data; return [d[0], d[1], d[2], d[3] / 255]; };
  const over = (t, b) => [t[0]*t[3] + b[0]*(1-t[3]), t[1]*t[3] + b[1]*(1-t[3]),
    t[2]*t[3] + b[2]*(1-t[3]), 1];
  const hex = c => '#' + c.slice(0,3).map(v =>
    Math.round(v).toString(16).padStart(2,'0')).join('').toUpperCase();
  const bgOf = el => { const L = []; for (let e = el; e; e = e.parentElement) {
      const c = rgba(getComputedStyle(e).backgroundColor); if (c[3] > 0) { L.push(c);
        if (c[3] >= 1) break; } }
    let b = [255,255,255,1]; for (const l of L.reverse()) b = over(l, b); return b; };
  // a role is the first element that is drawn in the sampled mode: a theme that ships a light and
  // a dark variant of its logo hides one of them
  const drawn = el => { const r = el.getBoundingClientRect();
    return r.width > 0 && r.height > 0 && getComputedStyle(el).visibility !== 'hidden'; };
  const first = sels => { for (const s of sels) for (const el of document.querySelectorAll(s))
    if (drawn(el)) return [s, el]; return [null, null]; };
  const info = sels => { const [s, el] = first(sels); if (!el) return null;
    const cs = getComputedStyle(el), b = bgOf(el);
    return {sel: s, bg: hex(b), fg: hex(over(rgba(cs.color), b)), family: cs.fontFamily, weight:
      cs.fontWeight}; };
  const out = {};
  for (const [k, sels] of Object.entries(roles)) out[k] = info(sels);
  out.hl = {};
  for (const [name, classes] of Object.entries(hl)) for (const k of classes) {
    const el = document.querySelector('.highlight .' + k) || document.querySelector('pre .' + k);
    if (el) { out.hl[name] = hex(over(rgba(getComputedStyle(el).color), bgOf(el))); break; } }
  const [ls, img] = first(logoSels);
  out.logo = img && ls ? {src: img.currentSrc || img.src, w: img.naturalWidth ||
    img.getBoundingClientRect().width,
                          h: img.naturalHeight || img.getBoundingClientRect().height} : null;
  out.rules = [];
  for (const sh of document.styleSheets) { let rs; try { rs = sh.cssRules; } catch (e) { continue; }
    for (const r of rs) if (r.type === CSSRule.FONT_FACE_RULE) {
      const src = r.style.getPropertyValue('src');
      out.rules.push({family: r.style.getPropertyValue('font-family').replace(/["']/g, '').trim(),
        weight: r.style.getPropertyValue('font-weight') || '400', style:
          r.style.getPropertyValue('font-style') || 'normal',
        urls: [...src.matchAll(/url\(["']?([^"')]+)["']?\)/g)].map(m => new URL(m[1], sh.href ||
          document.baseURI).href)}); } }
  out.loaded = [...document.fonts].filter(f => f.status === 'loaded')
    .map(f => ({family: f.family.replace(/["']/g, ''), weight: f.weight, style: f.style}));
  out.title = document.title;
  return out;
}
