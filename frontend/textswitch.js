// One key and one button to switch between a plugin's view of a file and the text of that same
// file: with a view in front it brings forward (or opens) the file's code tab; with a code tab in
// front whose file a view shows (an open view tab of it, or a plugin claiming its kind) it brings
// that view forward. A file no view shows offers nothing. The button is drawn by views.js in the
// quick-access strip and the View tab; keys.js calls `toggle` for the key.
import { open as openCode } from "./codeedit.js";
import { claimantId, open as openView, pluginName } from "./plugins.js";
import { $ } from "./state.js";
import * as views from "./views.js";

/** The `{root, path, target?}` of the file a code tab or a view tab shows, or null. */
const sourceOf = (tab) => (tab.viewId === "code" ? tab : (tab.source ?? null));

/** The open view tab (not a code tab) of the file `source`, or undefined. */
const viewTabOf = ({ root, path }) =>
  views.list().find((t) => {
    const at = t.viewId === "code" ? null : t.source;
    return at && at.root === root && at.path === path;
  });

/** What the strip offers for `tab` (views.js `Offer`), or null when it has no other face. */
function offerFor(tab) {
  const source = sourceOf(tab);
  if (!source) return null;
  const { root, path, target } = source;
  if (tab.viewId !== "code")
    return {
      label: `${pluginName(tab.viewId.split(".")[0])} source`,
      icon: "file-text",
      title: "Show the source text (Option+Cmd+U)",
      go: () => openCode({ root, path, target }),
    };
  const shown = viewTabOf(source);
  const plugin = shown?.viewId.split(".")[0] ?? claimantId(path);
  if (!plugin) return null;
  return {
    label: pluginName(plugin),
    icon: "eye",
    title: "Show in its view (Option+Cmd+U)",
    go: () => (shown ? views.activate(shown) : openView({ root, path, target })),
  };
}

/** Switch the active tab to its other face; false when it has none (the key is then free). */
export function toggle() {
  const tab = views.active(),
    offer = tab && offerFor(tab);
  offer?.go();
  return !!offer;
}

views.setOffer(offerFor);
// the home view's file is named once its document is read: draw the offer again then
new MutationObserver(views.refresh).observe($("file"), {
  childList: true,
  characterData: true,
  subtree: true,
});
