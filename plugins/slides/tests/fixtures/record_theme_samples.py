"""Record what the page-side collector of the theme import returns for the fixture pages.

The Rust theme importer (plugins/slides/service/src/themes/web.rs) is tested against these
recordings instead of a live browser: each is the answer of the collector script, run by Chrome on
a fixture page, exactly what the open page would post back. Run from the repository root:

    .venv/bin/python plugins/slides/tests/fixtures/record_theme_samples.py

It rewrites theme_site_light.json, theme_site_dark.json, icons_sample.json and sphinx_sample.json
beside it. Needs the Playwright package and Google Chrome. sphinx_project/ is a tiny Sphinx
project and its build, made once with

    python -m sphinx -b html -q sphinx_project sphinx_project/_build/html

(then trimmed to index.html and the four stylesheets the importer reads); sphinx_sample.json holds
the collector's answer for its index page and the rules of each stylesheet the page could not read
(a `file:` sheet is another origin to the page), with the folder's address written as @FIXTURE@.
"""

import json
import pathlib
import urllib.parse

from playwright.sync_api import sync_playwright

HERE = pathlib.Path(__file__).parent
WEB = HERE.parents[1] / "service" / "src" / "themes" / "web"
SITE = "https://docs.example.test/"
ICONS = "https://icons.example.test/"

ROLES = {
    "body": ["body"],
    "article": ["article.bd-article", "main", "[role=main]", "div.document", "article", ".body"],
    "h1": ["article h1", "main h1", "[role=main] h1", "h1"],
    "h2": ["article h2", "main h2", "[role=main] h2", "h2"],
    "link": ["article a.reference", "main a", "article a", "[role=main] a", "a"],
    "header": [
        ".bd-header",
        "header.header",
        ".wy-nav-top",
        "header",
        "nav.navbar",
        ".navbar",
        ".related",
        "nav",
    ],
    "code": ["article p code", "main p code", "code.literal", "p code", "code"],
    "pre": [".highlight pre", "div.highlight", "pre"],
    "admonition": [".admonition", ".alert", "div.note"],
}
LOGOS = [
    ".navbar-brand img",
    ".bd-header img",
    "header img",
    ".logo img",
    "img.logo",
    ".wy-side-nav-search img",
    "img",
]
HIGHLIGHT = {
    "--hl-keyword": ["k", "kn", "kd"],
    "--hl-string": ["s", "s2", "s1"],
    "--hl-number": ["mi", "m", "mf"],
    "--hl-comment": ["c", "c1", "cm"],
    "--hl-func": ["nf"],
    "--hl-type": ["nc"],
}
FOOTERS = ["footer.bd-footer", "footer", ".footer", "div[role=contentinfo]"]
ARGS = [ROLES, LOGOS, HIGHLIGHT, ROLES["article"], ROLES["header"], FOOTERS]


def collector():
    """The script the importer sends the page: collect.js around the three page-side scripts."""
    scripts = ", ".join((WEB / f"{n}.js").read_text() for n in ("sample", "dump", "snapshot"))
    return f"({(WEB / 'collect.js').read_text()})([{scripts}])"


def record(browser, mode, url, page_file, logo=None):
    """The collector's answer for `page_file` served as `url` in colour `mode`."""
    context = browser.new_context(viewport={"width": 1440, "height": 900}, color_scheme=mode)
    served = {url: (HERE / page_file).read_bytes()}
    if logo:
        served[url + "logo.svg"] = (HERE / logo).read_bytes()

    def answer(route):
        body = served.get(route.request.url)
        kind = "image/svg+xml" if route.request.url.endswith(".svg") else "text/html"
        if body is None:
            route.abort()
        else:
            route.fulfill(status=200, headers={"content-type": kind}, body=body)

    context.route("**/*", answer)
    page = context.new_page()
    page.goto(url, wait_until="load")
    page.add_style_tag(content="*{transition:none!important;animation:none!important}")
    page.evaluate("document.fonts.ready")
    page.wait_for_timeout(300)
    result = page.evaluate(collector(), ARGS)
    context.close()
    return result


def record_sphinx(browser):
    """Record the built Sphinx project's index page.

    The answer is the collector's, plus the dumped rules of the stylesheets the page could not
    read, in the order the importer asks for them.
    """
    html = HERE / "sphinx_project" / "_build" / "html"
    context = browser.new_context(viewport={"width": 1440, "height": 900}, color_scheme="light")
    page = context.new_page()
    page.goto((html / "index.html").as_uri(), wait_until="load")
    page.evaluate("document.fonts.ready")
    page.wait_for_timeout(300)
    answer = page.evaluate(collector(), ARGS)
    texts = [
        pathlib.Path(urllib.parse.unquote(urllib.parse.urlparse(sheet["href"]).path)).read_text()
        for sheet in answer["native"]["sheets"]
        if sheet["rules"] is None
    ]
    dump = (WEB / "text_dump.js").read_text()
    dumps = page.evaluate(f"({dump})({(WEB / 'dump.js').read_text()})", texts)
    context.close()
    return {"answer": answer, "dumps": dumps}


def main():
    """Record the samples next to this file."""
    with sync_playwright() as pw:
        browser = pw.chromium.launch(channel="chrome", headless=True)
        try:
            for name, mode, url, page_file, logo in (
                ("theme_site_light", "light", SITE, "theme_site.html", "theme_logo.svg"),
                ("theme_site_dark", "dark", SITE, "theme_site.html", "theme_logo.svg"),
                ("icons_sample", "light", ICONS, "icons.html", None),
            ):
                answer = record(browser, mode, url, page_file, logo)
                (HERE / f"{name}.json").write_text(json.dumps(answer, indent=1, sort_keys=True))
            recorded = record_sphinx(browser)
            text = json.dumps(recorded, indent=1, sort_keys=True)
            text = text.replace((HERE / "sphinx_project" / "_build" / "html").as_uri(), "@FIXTURE@")
            (HERE / "sphinx_sample.json").write_text(text)
        finally:
            browser.close()


if __name__ == "__main__":
    main()
