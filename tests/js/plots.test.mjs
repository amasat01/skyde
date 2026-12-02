import test from "node:test";
import assert from "node:assert/strict";
import { PANEL, panelLook, plotSetup, plotTokens } from "../../frontend/plots.js";

const host = {
  "--text": "#ffffff",
  "--bg": "#000000",
  "--accent": "#058dc7",
  "--accent-2": "#24cbe5",
};

test("tokens: template accents win, muted is a mix, accents fall back to the set's two", () => {
  const t = plotTokens({
    ...host,
    "--fg": "#ffffff",
    "--accent1": "#ff0000",
    "--accent2": "#00ff00",
    "--accent3": "red",
    "--font-body": "Mulish",
  });
  assert.deepEqual(t, {
    fg: "#ffffff",
    muted: "#666666",
    accents: ["#ff0000", "#00ff00"],
    font: "Mulish",
  });
  assert.deepEqual(plotTokens(host).accents, ["#058dc7", "#24cbe5"]);
});

test("setup code: guarded import, transparent figures, the colour cycle and font", () => {
  const code = plotSetup({
    fg: "#112233",
    muted: "#445566",
    accents: ["#aa0000", "#00aa00"],
    font: "Mulish",
  });
  assert.match(code, /\ntry:\n    import matplotlib as _m/);
  assert.match(code, /except ImportError:\n    pass\n$/);
  for (const s of [
    '"figure.facecolor": "none"',
    '"savefig.transparent": True',
    '"text.color": "#112233"',
    '"grid.color": "#445566"',
    '_c(color=["#aa0000","#00aa00"])',
    '"Mulish" in {_x.name for _x in _f.fontManager.ttflist}',
    '_m.rcParams["font.family"] = ["Mulish", "sans-serif"]',
  ])
    assert.ok(code.includes(s), s);
  assert.ok(
    !plotSetup({ fg: "#fff", muted: "#999", accents: [], font: "" }).includes("prop_cycle"),
  );
});

test("setup: a ratio above 1 raises the figure resolution, 1 leaves the kernel's own", () => {
  const t = { fg: "#ffffff", muted: "#666666", accents: [], font: "" };
  assert.ok(!plotSetup(t).includes("figure.dpi"));
  assert.ok(!plotSetup({ ...t, ratio: 1 }).includes("figure.dpi"));
  assert.ok(plotSetup({ ...t, ratio: 2 }).includes('"figure.dpi": 144'));
});

test("panel: the defaults, with the finite numbers given laid over them", () => {
  assert.deepEqual(panelLook(), PANEL);
  assert.deepEqual(panelLook({ opacity: 88, soft: 10 }), { opacity: 88, radius: 22, soft: 10 });
  assert.deepEqual(panelLook({ opacity: Number.NaN, radius: undefined }), PANEL);
});

test("setup: the kernel's environment carries the panel numbers as JSON", () => {
  const t = { fg: "#ffffff", muted: "#666666", accents: [], font: "" };
  assert.ok(
    plotSetup(t).includes(`_o.environ["SKYDE_PANEL"] = ${JSON.stringify(JSON.stringify(PANEL))}`),
  );
  const own = plotSetup({ ...t, panel: { opacity: 90, radius: 5, soft: 12 } });
  assert.ok(own.includes('{\\"opacity\\":90,\\"radius\\":5,\\"soft\\":12}'));
});
