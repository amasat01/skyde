"""Web and Sphinx themes through the Rust half, sampled by a real browser page.

The half asks the open page for each sample (`host/page_request` kind `sample`); here a real
browser answers (realpage.py), the way the app's page does. The pure parts of the importer
(tokens, selectors, assets, the cache, the recorded samples) are tested in the half's own crate,
plugins/slides/service/src/themes/web.rs and its submodules.
"""

import hashlib
import os
import pathlib
import re
import sys

import pytest
from realpage import RealPage

ASSET_URL = "/plugins/slides/api/theme_asset/"
FIXTURES = pathlib.Path(__file__).parent / "fixtures"
SITE = "https://docs.example.test/"
DARK_CSS = (
    ":root, html[data-theme=light], html[data-theme=dark] { --pst-color-primary: #CC3300; "
    "--pst-color-link: #CC3300; }"
)
INDEX = """Tiny
====

Some text with a `link <https://example.org>`_ and ``inline``.

.. code-block:: python

   def f(x):
       return "s" + str(12)  # comment

   class A: pass
"""
LOGO = (FIXTURES / "theme_logo.svg").read_bytes()
PAGE = (FIXTURES / "theme_site.html").read_bytes()
ICON_PAGE = (FIXTURES / "icons.html").read_bytes()


@pytest.fixture
def served(half, tmp_path):
    """The half on the real path of `tmp_path`, which the host's trust requests name."""
    half.use_workspace(tmp_path.resolve())
    return half


@pytest.fixture
def real_page(served):
    """A real browser answering the half's `sample` requests for pages and sites a test serves."""
    page = RealPage()
    served.stub.page = page
    yield page
    page.close()


def cache_key(base):
    """The cache folder name (the theme's hash) of an `assets.base` URL."""
    return base.rstrip("/").rsplit("/", 1)[-1]


def group(pattern, text):
    """The first group of the match of `pattern` in `text`; the test fails when nothing matches."""
    found = re.search(pattern, text)
    assert found
    return found.group(1)


def tree_hash(path):
    """A hash of every file name and content under `path`."""
    h = hashlib.sha1()
    for root, _dirs, files in sorted(os.walk(path)):
        for f in sorted(files):
            h.update(os.path.join(root, f).encode() + pathlib.Path(root, f).read_bytes())
    return h.hexdigest()


def theme_of(served, tmp_path, template, mode=None, python=None, trust=True):
    """The `slides/theme` answer for `template` of deck talk.md (trusted first if it runs code)."""
    (tmp_path / "talk.md").write_text("# Hi\n")
    asked = {"path": "talk.md", "template": template}
    asked |= {k: v for k, v in (("mode", mode), ("python", python)) if v}
    if trust and "theme_untrusted" in served.call("slides/theme", asked):
        served.call("slides/trust", asked)
    return served.call("slides/theme", asked)


def themes_folder(tmp_path, key=None):
    """The half's cache of built themes (its state folder is under `tmp_path`)."""
    folder = tmp_path / "state" / "themes"
    return folder / key if key else folder


def sphinx_project(tmp_path, name="proj"):
    """A tiny Sphinx project with a custom stylesheet, in the deck's folder."""
    proj = tmp_path / name
    (proj / "_static").mkdir(parents=True)
    (proj / "conf.py").write_text(
        'project = "Tiny Docs"\nhtml_theme = "sphinx_book_theme"\nhtml_static_path = ["_static"]\n'
        'html_css_files = ["custom.css"]\npygments_style = "friendly"\n'
    )
    (proj / "_static" / "custom.css").write_text(DARK_CSS)
    (proj / "index.rst").write_text(INDEX)
    return proj


def test_sphinx_folder_sampled_and_source_untouched(served, real_page, tmp_path):
    proj = sphinx_project(tmp_path)
    before = tree_hash(proj)
    light = theme_of(served, tmp_path, "proj", python=sys.executable)["theme"]
    dark = theme_of(served, tmp_path, "proj", mode="dark")["theme"]
    assert tree_hash(proj) == before  # the build ran on a copy in the cache
    assert not (proj / "_build").exists()
    assert light["tokens"]["--accent1"] == "#CC3300"  # the custom CSS override
    assert (
        light["tokens"]["--bg"] != dark["tokens"]["--bg"] and light["tokens"]["--bg"] == "#FFFFFF"
    )
    hl = [
        light["tokens"][k] for k in ("--hl-keyword", "--hl-string", "--hl-number", "--hl-comment")
    ]
    assert len(set(hl)) == 4 and all(light["tokens"].get(k) for k in ("--hl-func", "--hl-type"))
    assert light["tokens"]["--font-code"] and light["tokens"]["--code-bg"].startswith("#")
    assert (
        light["name"] == "Tiny Docs"
        and light["source"]["conf"]["html_theme"] == "sphinx_book_theme"
    )
    assert {"article", "h1", "link", "pre", "header"} <= set(light["source"]["sampled"])
    assert set(light["layouts"]) == {"title", "default", "two-cols", "code", "section"}
    assert light["aliases"] == {n: n for n in light["layouts"]} and light["stage"] == {
        "w": 1920,
        "h": 1080,
    }
    assert light["assets"]["base"].startswith(ASSET_URL) and light["assets"]["base"].endswith("/")
    built = themes_folder(tmp_path, cache_key(light["assets"]["base"]))
    assert not [n for n in os.listdir(built) if n.startswith("build-")]


def test_native_block_of_a_built_sphinx_folder(served, real_page, tmp_path):
    sphinx_project(tmp_path)
    t = theme_of(served, tmp_path, "proj")["theme"]
    nat, base = t["native"], t["assets"]["base"]
    d = themes_folder(tmp_path, cache_key(base))
    css = (d / nat["css"]).read_text()
    heads = [
        h
        for h in preludes(css)
        if h and not h.startswith(("@font-face", "@keyframes", "@-webkit-keyframes", "@property"))
    ]
    assert heads and all(p.strip().startswith(".docs-native") for h in heads for p in split(h))
    # html/body/:root were rewritten to the scope root
    assert not re.search(r"(^|[\s,>+~(])(html|body|:root)\b", ",".join(heads))
    urls = re.findall(r"""url\(\s*(?:"([^"]*)"|'([^']*)'|([^)"'\s]*))\s*\)""", css)
    urls = ["".join(parts) for parts in urls]
    remote = [u for u in urls if not u.startswith(("data:", "#", base))]
    assert not remote and not re.search(r"https?://[^\"')]*\.(woff2?|ttf|png|svg)", css)
    ours = [u for u in urls if u.startswith(base)]
    assert ours and all((d / u[len(base) :]).is_file() for u in ours)  # downloaded into the cache
    assert (
        nat["stats"]["rules"] > 100
        and nat["stats"]["bytes"] == len(css.encode())
        and nat["stats"]["assets"] == len(set(ours))
    )
    assert (
        nat["article"][-1]["tag"] == "article"
        and "bd-article" in nat["article"][-1]["class"]
        and len(nat["article"]) >= 3
    )
    assert nat["html_attrs"]["data-theme"] == "light" and nat["sidebar"]["nav"]
    dark = theme_of(served, tmp_path, "proj", mode="dark")["theme"]
    assert dark["native"]["html_attrs"]["data-theme"] == "dark"


def split(head):
    """The selectors of a comma-separated prelude (commas inside quotes or parentheses stay)."""
    parts, depth, quote, current = [], 0, None, ""
    for ch in head:
        if quote:
            quote = None if ch == quote else quote
        elif ch in "\"'":
            quote = ch
        elif ch in "(":
            depth += 1
        elif ch == ")":
            depth -= 1
        elif ch == "," and depth == 0:
            parts.append(current)
            current = ""
            continue
        current += ch
    return [*parts, current]


def preludes(css):
    """List the selector preludes of every style rule, also inside @media/@supports/@layer.

    It also lists the at-rule heads.
    """
    out, i, n = [], 0, len(css)
    while i < n:
        j = css.find("{", i)
        if j < 0:
            break
        head = css[i:j].strip()
        k, depth = j + 1, 1
        while depth:
            depth += {"{": 1, "}": -1}.get(css[k], 0)
            k += 1
        if head.startswith(("@media", "@supports", "@layer", "@container")):
            out += preludes(css[j + 1 : k - 1])
        else:
            out.append(head)
        i = k
    return out


def test_synthetic_build_is_minimal_and_survives_missing_autodoc_module(
    served, real_page, tmp_path
):
    proj = tmp_path / "proj"
    (proj / "_static").mkdir(parents=True)
    (proj / "_static" / "logo.svg").write_bytes(LOGO)
    (proj / "_static" / "custom.css").write_text(DARK_CSS)
    (proj / "big").mkdir()
    (proj / "big" / "huge.rst").write_text(
        "Huge\n====\n\n.. automodule:: no_such_module_xyz\n   :members:\n"
    )
    (proj / "conf.py").write_text(
        'extensions = ["sphinx.ext.autodoc", "sphinx_book_theme"]\nproject = "P"\nhtml_theme = '
        '"sphinx_book_theme"\n'
        'html_logo = "_static/logo.svg"\nhtml_static_path = ["_static"]\nhtml_css_files = '
        '["custom.css"]\n'
    )
    builds = []
    real = served.stub.run_local

    def watched(params):
        """Run the build as the host does, and look at what it was given and made."""
        src, out = (pathlib.Path(a) for a in params["args"][-2:])
        reply = real(params)
        builds.append(
            {
                "src": sorted(p.name for p in src.iterdir()),
                "logo": (src / "_static" / "logo.svg").is_file(),
                "html": {p.stem for p in out.glob("*.html")} - {"genindex", "search"},
                "code": reply["code"],
            }
        )
        return reply

    served.stub.run_local = watched
    theme = theme_of(served, tmp_path, "proj", python=sys.executable)["theme"]
    # the stand-in has no page that imports the missing module, so the first build is the one
    assert [b["code"] for b in builds] == [0] and theme["source"]["dropped_extensions"] == []
    last = builds[-1]
    assert last["src"] == ["_static", "conf.py", "index.rst", "page1.rst", "page2.rst"]
    assert last["logo"] and last["html"] == {"index", "page1", "page2"}  # nothing else is built
    assert theme["tokens"]["--accent1"] == "#CC3300" and theme["native"]["css"] == "native.css"


def test_the_logo_of_a_built_theme_is_a_box_and_painted_into_no_background(
    served, real_page, tmp_path
):
    proj = sphinx_project(tmp_path)
    (proj / "_static" / "logo.svg").write_bytes(LOGO)
    conf = proj / "conf.py"
    conf.write_text(conf.read_text() + 'html_logo = "_static/logo.svg"\n')
    theme = theme_of(served, tmp_path, "proj", python=sys.executable)["theme"]
    assert theme["assets"]["logo"]
    for name in ("default", "two-cols", "code"):
        layout = theme["layouts"][name]
        box = layout["boxes"]["logo"]
        assert box["w"] > 0 and box["h"] > 0 and "<image" not in layout["background"]
    assert "<image" not in theme["master"]["background"] and "logo" in theme["master"]["boxes"]
    # the title and section layouts carry the logo at the same place (a deck hides it per layout)
    for name in ("title", "section"):
        assert (
            theme["layouts"][name]["boxes"]["logo"] == theme["layouts"]["default"]["boxes"]["logo"]
        )


def test_a_rebuild_samples_the_site_again_and_a_plain_load_does_not(served, real_page, tmp_path):
    real_page.served[SITE] = (PAGE, "text/html")
    samples = []
    sample = real_page.__call__
    served.stub.page = lambda params: samples.append(params) or sample(params)
    first = theme_of(served, tmp_path, SITE)["theme"]
    asked = len(samples)
    assert theme_of(served, tmp_path, SITE)["theme"] == first and len(samples) == asked
    served.call("slides/theme", {"path": "talk.md", "template": SITE, "rebuild": True})
    assert len(samples) > asked
    # the fresh theme replaced the cached one in the same folder
    assert theme_of(served, tmp_path, SITE)["theme"]["assets"]["base"] == first["assets"]["base"]


# a site that ships a light and a dark logo and shows the one of its mode, as a docs theme does
TWO_LOGOS = b"""<!doctype html><html data-theme="light"><head><style>
html[data-theme=dark] .only-light, html[data-theme=light] .only-dark { display: none }
</style></head><body><header class="bd-header"><a class="navbar-brand">
<img class="logo__image only-light" src="/light.svg" width="40" height="40">
<img class="logo__image only-dark" src="/dark.svg" width="120" height="40"></a></header>
<article class="bd-article"><h1>T</h1><p>x</p></article></body></html>"""


def test_a_theme_takes_the_logo_drawn_in_its_mode_and_its_header_holds_only_that_one(
    served, real_page, tmp_path
):
    real_page.served[SITE] = (TWO_LOGOS, "text/html")
    taken = {}
    for mode in ("light", "dark"):
        theme = theme_of(served, tmp_path, SITE, mode=mode)["theme"]
        # no network here: the half names the logo it chose among what it did not take
        taken[mode] = {d["url"] for d in theme["assets_dropped"]}
        header = theme["native"]["header"]
        assert header.count("<img") == 1 and ("only-dark" in header) == (mode == "dark")
    assert SITE + "light.svg" in taken["light"] and SITE + "dark.svg" not in taken["light"]
    assert SITE + "dark.svg" in taken["dark"] and SITE + "light.svg" not in taken["dark"]


def test_a_template_without_conf_py_or_of_an_unsupported_kind_is_refused(served, tmp_path):
    (tmp_path / "empty").mkdir()
    (tmp_path / "x.txt").write_text("x")
    for spec, msg in (("empty", "without conf.py"), ("x.txt", "unsupported template")):
        reply = theme_of(served, tmp_path, spec)
        assert reply["theme"] is None and msg in reply["theme_error"]


def test_the_theme_method_builds_a_url_theme_with_its_mode_and_names_its_errors(
    served, real_page, tmp_path
):
    real_page.served[SITE] = (PAGE, "text/html")
    real_page.served[SITE + "logo.svg"] = (LOGO, "image/svg+xml")
    (tmp_path / "emptydir").mkdir()
    results = {
        "dark": theme_of(served, tmp_path, SITE, mode="dark"),
        "bad": theme_of(served, tmp_path, SITE, mode="purple"),
        "nodir": theme_of(served, tmp_path, "emptydir"),
    }
    dark = results["dark"]["theme"]
    assert dark["source"]["mode"] == "dark" and dark["tokens"]["--bg"] == "#101820"
    assert dark["tokens"]["--fg"] == "#E0E0E0" and dark["tokens"]["--accent1"] == "#FFB300"
    assert results["bad"]["theme"] is None and "light or dark" in results["bad"]["theme_error"]
    assert results["nodir"]["theme"] is None and "conf.py" in results["nodir"]["theme_error"]
    # the half reads the logo itself, from a public address only: with no network here it says so
    assert {d["url"] for d in dark["assets_dropped"]} == {SITE + "logo.svg"}
    assert "logo" not in dark["assets"]


def test_var_shorthand_lost_by_cssom_is_restored_from_source_text(served, real_page, tmp_path):
    url = "https://icons.example.test/"
    real_page.served[url] = (ICON_PAGE, "text/html")
    t = theme_of(served, tmp_path, url)["theme"]
    css = (themes_folder(tmp_path, cache_key(t["assets"]["base"])) / t["native"]["css"]).read_text()
    body = group(r"\.docs-native \.x:{1,2}after\{([^}]*)\}", css)
    # the shorthand comes first, as in the source
    assert body.index("font: var(--fa)") < body.index("font-weight: 900")
    assert "font-family: ;" not in css and not re.search(r"[\w-]+:\s*;", css)  # no empty longhands
    lh = group(r"\.docs-native \.w:{1,2}after\{([^}]*)\}", css)
    assert lh.index("font: var(--fa)") < lh.index("line-height")  # a non-`font-` longhand broke it
    ambiguous = re.findall(r"\.docs-native \.y:{1,2}before\{([^}]*)\}", css)
    assert ambiguous and all("font:" not in b for b in ambiguous)  # two values: left alone
    # in a browser, the restored rule gives the icon font to the pseudo-element
    html = f"<style>{css}</style><div class='docs-native'><i class='x'>t</i></div>"
    assert "TinyIcons" in real_page.computed(html, ".x", "fontFamily")
