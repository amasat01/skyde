(dumpSheets) => (texts) => {
  // the rules of stylesheets given as text, dumped as the page's own sheets are
  dumpSheets();
  return texts.map((text) => {
    try {
      const sheet = new CSSStyleSheet();
      sheet.replaceSync(text);
      return window.__dump(sheet.cssRules);
    } catch (e) {
      return null;
    }
  });
}
