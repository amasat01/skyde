// The page half of the echo fixture: one use of each contract 1.1 member, for the host tests.
// `window.__echo` hands the tests the host API object (a test hook, like the deck's `__skydeTest`).
export function start(host) {
  window.__echo = host;
  // the manifest's `styles` apply before the half starts
  window.__echoStyledAtStart = getComputedStyle(document.documentElement)
    .getPropertyValue("--echo-styled")
    .trim();
  host.pageRequests.handle("draw", (params) => ({ drawn: params.n }));
  // registered while the half starts: the host hands over what it held before the start
  host.kernel.on("pending", (ev) => (window.__echoPendingAtStart = ev.cells));
  host.events.on("note", (ev) => (window.__echoNotes = [...(window.__echoNotes ?? []), ev.n]));
  host.workspace.on("change", (ev) => {
    window.__echoChanges = [...(window.__echoChanges ?? []), ev];
  });
  const text = (tag, id, content) => host.ui.h(tag, { id }, content);
  return {
    files: {
      echo: { parse: (t) => ({ text: t }), serialise: (v) => v.text },
      memo: { parse: (t) => ({ text: t }), serialise: (v) => v.text },
    },
    views: {
      side: {
        mount(box, ctx) {
          box.append(text("p", "echo-side", `side ${JSON.stringify(ctx.params ?? null)}`));
          // the view takes q and c (c is also a host shortcut) and records what it got
          ctx.keys?.((e) => {
            if (!["q", "c", "Escape"].includes(e.key)) return false;
            window.__echoKeys = (window.__echoKeys ?? "") + e.key;
            return true;
          });
          const channel = host.channel("talk");
          channel.onmessage = ({ data }) => box.append(text("p", "echo-heard", data));
          return { unmount: () => channel.close() };
        },
      },
      // an embeddable view whose still says, in `window.__echoStills[name]`, how many ms after its
      // mount it was taken; with `wait` it subscribes to a topic that never gets a value
      probe: {
        mount(box, ctx) {
          const mountedAt = performance.now();
          if (ctx.params?.wait) ctx.bus.subscribe("echo/never", "latest", () => {});
          box.append(text("p", "", "probe"));
          return {
            unmount() {},
            still() {
              const taken = performance.now() - mountedAt;
              window.__echoStills = { ...window.__echoStills, [ctx.params.name]: taken };
              return Promise.resolve(new Blob(["probe"], { type: "image/png" }));
            },
          };
        },
      },
    },
    commands: {
      // the control pressed is handed over: the test reads which command it carries
      "echo.say": (control) => {
        window.__echoControl = control?.dataset.command;
        host.toast("echo says hi");
      },
    },
    panels: { log: (box) => box.replaceChildren(text("p", "echo-panel", "log panel")) },
    backstage: { about: (box) => box.replaceChildren(text("p", "echo-about", "about page")) },
    slots: {
      badge: (box) => box.append(text("b", "echo-badge", "echo")),
      swatch: (box) => box.append(text("i", "echo-swatch", "swatch")),
    },
  };
}
