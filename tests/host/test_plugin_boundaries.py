"""The boundaries of the plugin platform, as static checks over the source trees.

A plugin's page half imports only files inside its own plugin folder; `frontend/` imports nothing
under `plugins/` (the Rust host's own check is in native/crates/platform).
"""

import pathlib
import posixpath
import re

import pytest

ROOT = pathlib.Path(__file__).resolve().parents[2]
PLUGIN_ROOTS = [ROOT / "plugins", ROOT / "tests" / "fixtures" / "plugins"]
JS_SPECIFIER = re.compile(
    r"""(?:\bimport\s+(?:[^'"()]*?\s+from\s+)?|\bexport\s[^'"()]*?\sfrom\s+|\bimport\(\s*)(['"])([^'"]+)\1"""
)


def js_specifiers(path):
    """The module specifiers a JavaScript file imports with a string literal."""
    return [m.group(2) for m in JS_SPECIFIER.finditer(path.read_text(encoding="utf-8"))]


def page_escapes(plugin):
    """Imports of a plugin's page files that leave the plugin folder, as `file: specifier`."""
    found = []
    for path in (plugin / "page").rglob("*.js"):
        for spec in js_specifiers(path):
            resolved = posixpath.normpath(posixpath.join(path.parent.as_posix(), spec))
            if not spec.startswith(".") or not resolved.startswith(plugin.as_posix() + "/"):
                found.append(f"{path}: {spec}")
    return found


def host_imports_of_plugins():
    """Imports under `plugins/` by `frontend/`, as `file: specifier`."""
    found = []
    for path in (ROOT / "frontend").glob("*.js"):
        for spec in js_specifiers(path):
            resolved = posixpath.normpath(posixpath.join(path.parent.as_posix(), spec))
            if spec.startswith("/plugins/") or resolved.startswith((ROOT / "plugins").as_posix()):
                found.append(f"{path}: {spec}")
    return found


def plugin_folders():
    """Every plugin folder of the repo's `plugins/` and of the fixtures."""
    return [
        p for base in PLUGIN_ROOTS if base.is_dir() for p in sorted(base.iterdir()) if p.is_dir()
    ]


@pytest.mark.parametrize("plugin", plugin_folders(), ids=lambda p: p.name)
def test_a_plugin_page_imports_only_inside_its_own_folder(plugin):
    assert page_escapes(plugin) == []


def test_the_host_imports_nothing_under_plugins():
    assert host_imports_of_plugins() == []


def test_the_checks_catch_each_kind_of_escape(tmp_path):
    plugin = tmp_path / "bad"
    (plugin / "page").mkdir(parents=True)
    (plugin / "page" / "index.js").write_text(
        "import { a } from './own.js';\nimport b from '../../other/page/x.js';\n"
        "import c from '/frontend/host.js';\nconst d = await import('../../../outside.js');\n"
        "export { e } from 'bare-package';\n"
    )
    assert [e.split(": ")[1] for e in page_escapes(plugin)] == [
        "../../other/page/x.js",
        "/frontend/host.js",
        "../../../outside.js",
        "bare-package",
    ]


# The host's tests that still drive a real plugin, by file name, each with the reason. Every other
# host test names no plugin; a plugin's own tests live in plugins/<id>/tests/.
PROBES = {
    "test_plugin_boundaries.py": "this check names the plugins it looks for",
    "test_embed.py": "a graph view embedded in a deck slide: one plugin's view inside another's",
    "test_plugin_views.py": "the graph plugin's view in the editor area, beside the deck tab",
    "test_plugin_page_api.py": "the host API with the deck in front: what an action acts on",
    "test_backstage.py": "the File backstage filled with a real plugin's pages (slides.new, open)",
    "test_app_menu.py": "the window's File menu bar filled with a real plugin's backstage pages",
    "test_ribbon.py": "the ribbon's tabs, groups and contextual tabs filled by the slides manifest",
    "test_side_panel.py": "the icon bar and side panel filled by the slides views",
    "test_code_editor.py": "the code editor beside the deck tab: switching between the two",
    "test_text_switch.py": "the switch between a real view and the text of its file (deck, graph)",
    "test_files_panel.py": "the files panel, left for the deck's slides view of the icon bar",
    "test_frontend.py": "kernel runs of a deck's cells: a cell id carries its plugin's prefix",
    "test_page_robustness.py": "a runaway kernel stream into a deck's cell",
    "test_make_workspace_in_the_page.py": "the workspace's template trust, on the slides route",
    "helpers.py": "the shared browser steps: the deck's ribbon tab names, the share question",
    "test_mcp_endpoint.py": "the MCP endpoint's page tools, proved with the slides tools",
    "test_open_document.py": "the explicit-claim rule of POST /api/open, proved on the deck kind",
    "test_files_route.py": "opening a file as an explicit kind, proved on slides.deck",
    "test_app_open.py": "the app's Open names the file kind it asked for, proved on slides.deck",
    "test_open_in_kind_view.py": "a kind's view opened from either Explorer root, on graph",
    "deckapi.py": "the deck calls of the host-level tests, through the generic plugin route",
    "structure.test.mjs": "key handlers and the test hook, found across host and plugin pages",
}


def plugin_name_pattern(root):
    """The regex of a plugin's name used as a tool, topic, file, command or id."""
    ids = [p.name for p in (root / "plugins").iterdir() if p.is_dir()]
    return re.compile("|".join(rf"\b{i}[_/.]|[\"']{i}[\"']|plugin: {i}\b" for i in ids))


def host_test_lines_naming_a_plugin(root=ROOT, exempt=PROBES):
    """Lines of the host's tests that name a plugin of `plugins/` as a tool, topic, file or id.

    Files named in `exempt` are skipped.
    """
    named = plugin_name_pattern(root)
    found = []
    for tree in ("tests/host", "tests/js", "tests/agent", "tests/e2e"):
        for path in (root / tree).rglob("*"):
            if path.suffix in (".py", ".mjs") and path.name not in exempt:
                for number, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
                    if named.search(line):
                        found.append(f"{path}:{number}: {line.strip()}")
    return found


def test_the_hosts_tests_name_no_plugin_outside_the_probe_list():
    assert host_test_lines_naming_a_plugin() == []


def host_page_lines_naming_a_plugin(root=ROOT):
    """Lines of the host page's modules (`frontend/*.js`) that name a plugin or one of its ids.

    The host reaches plugins only through the generic host API, never by their names.
    """
    named = plugin_name_pattern(root)
    return [
        f"{path}:{number}: {line.strip()}"
        for path in sorted((root / "frontend").glob("*.js"))
        for number, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1)
        if named.search(line)
    ]


def test_the_host_page_names_no_plugin():
    assert host_page_lines_naming_a_plugin() == []


def test_the_host_page_check_finds_a_plugin_command_id(tmp_path):
    (tmp_path / "plugins" / "deck").mkdir(parents=True)
    (tmp_path / "frontend").mkdir()
    (tmp_path / "frontend" / "view.js").write_text('const id = "deck.run-all";\nconst ok = 1;\n')
    assert host_page_lines_naming_a_plugin(tmp_path) == [
        f'{tmp_path}/frontend/view.js:1: const id = "deck.run-all";'
    ]


def test_every_probe_still_names_a_plugin():
    # a probe that no longer drives a plugin leaves the list, so the list never outgrows the need
    naming = {
        line.split(":")[0].rsplit("/", 1)[-1] for line in host_test_lines_naming_a_plugin(exempt={})
    }
    assert sorted(set(PROBES) - naming) == []


def frontend_imports():
    """The host page's import graph: each `frontend/` module name to the modules it imports."""
    graph = {}
    for path in (ROOT / "frontend").glob("*.js"):
        graph[path.stem] = {
            posixpath.basename(spec)[: -len(".js")]
            for spec in js_specifiers(path)
            if spec.startswith("./") and spec.endswith(".js")
        }
    return graph


def cycles_through(module, graph):
    """The import paths that lead from `module` back to itself, each as a list of module names."""
    found, seen = [], set()

    def walk(name, path):
        for target in sorted(graph.get(name, ())):
            if target == module:
                found.append([*path, target])
            elif target not in seen:
                seen.add(target)
                walk(target, [*path, target])

    walk(module, [module])
    return found


def test_the_plugin_host_is_on_no_import_cycle():
    # the host API delegates to the host's modules through the hooks main.js hands it, so a module
    # the plugin host reaches never needs the plugin host at its own load time
    assert cycles_through("plugins", frontend_imports()) == []
