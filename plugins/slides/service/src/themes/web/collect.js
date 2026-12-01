([sampleStyles, dumpSheets, snapshotMarkup]) =>
  (args) => {
    // the sampled styles are the theme; the native part (the stylesheets' rules, the markup
    // snapshot, the document's base URL) is optional, so its failure is reported, not fatal
    const sample = sampleStyles([args[0], args[1], args[2]]);
    try {
      const sheets = dumpSheets();
      const snap = snapshotMarkup([args[3], args[4], args[5]]);
      return { sample, native: { base: document.baseURI, sheets, snap } };
    } catch (e) {
      sample.native_error = e.name + ": " + e.message;
      return { sample, native: null };
    }
  }
