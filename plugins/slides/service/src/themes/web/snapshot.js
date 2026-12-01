([articleSels, headerSels, footerSels]) => {
  const first = (sels, ok) => {
    for (const s of sels) for (const el of document.querySelectorAll(s)) if (!ok ||
    ok(el)) return el; return null; };
  const drawn = e => { const r = e.getBoundingClientRect();
    return r.width > 0 && r.height > 0 && getComputedStyle(e).visibility !== 'hidden'; };
  const clean = el => {
    const c = el.cloneNode(true);
    // a picture not drawn in this mode (the other variant of a light / dark logo) is left out
    const originals = el.querySelectorAll('img');
    c.querySelectorAll('img').forEach((n, i) => { if (!drawn(originals[i])) n.remove(); });
    c.querySelectorAll('script,iframe,form,input,button,select,textarea,noscript,object,embed,'
      + '[role=search],.search-button,.theme-switch-button').forEach(n => n.remove());
    for (const n of [c, ...c.querySelectorAll('*')]) {
      for (const a of [...n.attributes]) { const k = a.name.toLowerCase();
        if (k.startsWith('on') || k === 'srcset' || k === 'target' || k === 'id' ||
          (k === 'href' && n.tagName.toLowerCase() === 'a')) n.removeAttribute(a.name); }
      if (n.tagName === 'IMG') { n.setAttribute('src', n.currentSrc || n.src);
        n.removeAttribute('loading'); }
    }
    return c.outerHTML;
  };
  const cls = e => e ? e.getAttribute('class') || '' : '';
  const attrs = e => Object.fromEntries([...e.attributes].filter(a => !['class', 'style',
    'id'].includes(a.name) && !a.name.startsWith('on')).map(a => [a.name, a.value]));
  const shown = e => e.textContent.trim().length > 0 || !!e.querySelector('img,svg');
  const art = first(articleSels), hdr = first(headerSels, shown), ftr = first(footerSels, e =>
    shown(e) && !e.closest('article'));
  const chain = [];
  for (let e = art; e && e !== document.body && e !== document.documentElement; e = e.parentElement)
    chain.unshift({tag: e.tagName.toLowerCase(), class: cls(e), attrs: attrs(e)});
  const nav = first(['nav.bd-docs-nav', '.bd-sidebar-primary nav', 'nav.sidebar-tree', '.wy-menu',
    '.sphinxsidebar nav', 'nav[aria-label]'],
                    e => !e.closest('header,.bd-sidebar-secondary,.bd-toc'));
  let sidebar = null;
  if (nav) { const ul = nav.querySelector('ul'), li = ul && ul.querySelector(':scope > li'),
    a = li && li.querySelector(':scope > a');
    const cur = nav.querySelector('li.current, a.current, [aria-current]'), curli = cur &&
      (cur.tagName === 'LI' ? cur : cur.closest('li')),
          cura = cur && (cur.tagName === 'A' ? cur : cur.querySelector('a'));
    sidebar = {container: cls(nav.closest('[class*=sidebar]')), nav: cls(nav), ul: cls(ul), li:
      cls(li), a: cls(a),
               current_li: cls(curli), current_a: cls(cura), nested_ul:
                 cls(nav.querySelector('li ul'))}; }
  return {header: hdr ? clean(hdr) : null, footer: ftr ? clean(ftr) : null, article: chain,
          html_attrs: Object.fromEntries([...document.documentElement.attributes].filter(a =>
            !['lang', 'style'].includes(a.name)).map(a => [a.name, a.value])),
          body_class: cls(document.body), sidebar};
}
