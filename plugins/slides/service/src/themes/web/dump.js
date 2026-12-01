() => {
  // CSSOM writes a var()-valued shorthand (e.g. `font: var(--fa-font-solid)`) followed by one of
  // its longhands as
  // EMPTY longhands: drop those; restore the shorthand when CSSOM still reports it (when it does
  // not, the value is
  // only in the source text).
  const SH = ['font', 'background', 'border', 'border-top', 'border-right', 'border-bottom',
    'border-left',
    'border-color', 'border-style', 'border-width', 'border-radius', 'margin', 'padding', 'inset',
      'outline', 'flex',
    'flex-flow', 'gap', 'grid', 'grid-area', 'grid-template', 'grid-row', 'grid-column',
      'place-items',
    'place-content', 'place-self', 'transition', 'animation', 'list-style', 'text-decoration',
      'columns', 'overflow',
    'mask', 'container', 'font-variant', 'text-emphasis', 'scroll-margin', 'scroll-padding'];
  const body = (st) => {
    let t = st.cssText.replace(/(^|;)\s*[\w-]+:\s*(?=;|$)/g, '$1');
    for (const sh of SH) {
      const v = st.getPropertyValue(sh);
      if (v && v.includes('var(') && !new RegExp('(^|;)\\s*' + sh + ':').test(t))
        t += ` ${sh}: ${v}${st.getPropertyPriority(sh) ? ' !important' : ''};`;
    }
    return t;
  };
  window.__dump = function dump(rules) {
    const out = [];
    for (const r of rules) {
      if (r instanceof CSSStyleRule) out.push({k: 's', sel: r.selectorText, body: body(r.style),
        lost: /(^|;)\s*[\w-]+:\s*(;|$)/.test(r.style.cssText)});
      else if (r instanceof CSSImportRule) { try { const m = r.media.mediaText;
        out.push({k: 'g', head: m && m !== 'all' ? '@media ' + m : null, rules:
          dump(r.styleSheet.cssRules)}); } catch (e) {} }
      else if (r instanceof CSSFontFaceRule) out.push({k: 'f', body: r.style.cssText});
      else if (r instanceof CSSPageRule || r instanceof CSSNamespaceRule) continue;
      else if (r instanceof CSSKeyframesRule) out.push({k: 't', text: r.cssText});
      else if (r.cssRules) out.push({k: 'g', head: r.cssText.slice(0,
        r.cssText.indexOf('{')).trim(), rules: dump(r.cssRules)});
      else out.push({k: 't', text: r.cssText});
    }
    return out;
  };
  return [...document.styleSheets].filter(sh => !sh.disabled).map(sh => {
    let rules = null; try { rules = window.__dump(sh.cssRules); } catch (e) {}
    return {href: sh.href, media: sh.media.mediaText, rules,
            text: sh.ownerNode && sh.ownerNode.tagName === 'STYLE' ? sh.ownerNode.textContent :
              null};
  });
}
