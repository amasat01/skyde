// The template choice shared by Design > Template and File > New: a menu of None, the templates the
// slides service lists for a deck, and Browse... for a path or a web address of the user's own.
import { host } from "./host.js";
import { menu } from "./menus.js";
import { askText } from "./insert.js";

/** The Finder panel that chooses a template file. */
export const TEMPLATE_PANEL = {
  kind: "file",
  title: "Choose a PowerPoint template",
  extensions: ["pptx", "potx"],
};

/** The templates the service lists for the deck `path` (omitted: for the workspace folder). */
export async function listTemplates(path) {
  const { templates } = await host.api("templates", path ? { path } : {});
  return templates.map((t) => t.template);
}

/**
 * Open the template menu at (x, y). `path` is the deck the choice is for (omitted for a deck that
 * is not created yet: its folder is the workspace's), `current` the template now chosen ("" for
 * none); `choose(template)` gets the chosen value, "" for None.
 */
export async function templateMenu(path, current, choose, x, y) {
  const listed = await listTemplates(path),
    typed = async () => {
      const spec = await askText(
        "Template: a .pptx or .potx file, a Sphinx folder or a web address",
      );
      if (spec) choose(spec);
    },
    browse = async () => {
      const spec = await host.files.pick(TEMPLATE_PANEL);
      if (spec) choose(spec);
    };
  menu(
    [
      { label: "None", on: !current, run: () => choose("") },
      "-",
      ...listed.map((t) => ({ label: t, on: t === current, run: () => choose(t) })),
      ...(listed.length ? ["-"] : []),
      ...(host.files.pick ? [{ label: "Browse…", run: browse }] : []),
      { label: "Path or web address…", run: typed },
    ],
    x,
    y,
  );
}
