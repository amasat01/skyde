"""The page's theme sampler on the real host, in the real page.

A site is shown by the web proxy, sampled in a hidden frame, and its answer comes back by
postMessage. A site styled only by `@media (prefers-color-scheme: dark)` must be sampled in the
mode asked, not in the viewer's (light) one: the hidden frame carries the mode as its
`color-scheme`.
"""

import os

import pytest
from helpers import VIEW, ready

SITE = (
    "<!doctype html><html><head><style>"
    "body{background:#FAFAFA;color:#222222}"
    "@media (prefers-color-scheme: dark){body{background:#101820;color:#E0E0E0}}"
    "</style></head><body><p>text</p></body></html>"
)
SCRIPT = "() => { const s = getComputedStyle(document.body); return [s.backgroundColor, s.color]; }"
SAMPLE = """async ([url, mode, script]) => {
  const { sample } = await import('/plugins/slides/page/sampler.js');
  return sample({ url, mode, script, args: null });
}"""


# Chrome gives an iframe the viewer's preferred scheme whatever the frame's `color-scheme`; WebKit
# (the app's engine) gives it the frame's. The test pins that difference, so it turns red, and
# says so, when Chrome starts to follow too.
CHROME_IGNORES_THE_FRAME = pytest.mark.xfail(
    os.environ.get("SKYDE_BROWSER", "chrome") != "webkit",
    reason="Chrome does not apply the iframe's color-scheme to prefers-color-scheme",
    strict=True,
)


@pytest.mark.parametrize(
    ("mode", "background"),
    [
        pytest.param("dark", "rgb(16, 24, 32)", marks=CHROME_IGNORES_THE_FRAME),
        ("light", "rgb(250, 250, 250)"),
    ],
)
def test_a_media_query_site_is_sampled_in_the_mode_asked_while_the_viewer_is_light(
    open_deck, rig, mode, background
):
    p = ready(open_deck("# T\n", color_scheme="light", **VIEW))
    folder = rig.dir.name
    with open(os.path.join(folder, "scheme_site.html"), "w", encoding="utf-8") as f:
        f.write(SITE)
    assert p.evaluate("matchMedia('(prefers-color-scheme: dark)').matches") is False
    url = "file://" + os.path.join(os.path.realpath(folder), "scheme_site.html")
    assert p.evaluate(SAMPLE, [url, mode, SCRIPT])[0] == background


def test_a_site_that_cannot_be_shown_is_refused_by_the_hosts_words(open_deck):
    p = ready(open_deck("# T\n", **VIEW))
    message = p.evaluate(
        """async () => {
          const { sample } = await import('/plugins/slides/page/sampler.js');
          try { await sample({ url: 'ftp://example.org/', mode: 'light', script: '() => 1' }); }
          catch (e) { return e.message; }
        }"""
    )
    assert "site refused" in message


# a site that keeps its mode in storage, as documentation themes do: its head script reads and
# writes localStorage before the page loads
STORING_SITE = (
    "<!doctype html><html><head><script>"
    "localStorage.setItem('mode', localStorage.getItem('mode') || 'auto');"
    "document.documentElement.dataset.seen = localStorage.getItem('mode');"
    "</script></head><body><p>text</p></body></html>"
)


def test_a_site_that_uses_storage_runs_as_on_a_first_visit_in_the_sandboxed_frame(open_deck, rig):
    p = ready(open_deck("# T\n", **VIEW))
    p.errors.clear()
    path = os.path.join(os.path.realpath(rig.dir.name), "storing_site.html")
    with open(path, "w", encoding="utf-8") as f:
        f.write(STORING_SITE)
    script = "() => [document.documentElement.dataset.seen, sessionStorage.length]"
    # storage starts empty and works: the site's script ran to its end, nothing was thrown
    assert p.evaluate(SAMPLE, ["file://" + path, "light", script]) == ["auto", 0]
    assert p.errors == []


# A literal address of RFC 1918 space: opening the site only resolves it (a literal answers
# itself), and the test answers the frame's own request, so nothing ever connects to it.
PRIVATE_SITE = "http://10.255.255.1/docs/"
ASK = """async (url) => {
  const { sample } = await import('/plugins/slides/page/sampler.js');
  window.__outcome = sample({ url, mode: 'light', script: '() => 1', args: null }).then(
    (value) => ({ value }),
    (error) => ({ error: error.message }),
  );
}"""
DIALOG = "dialog.ptrust"


def answering_the_frame(page):
    """Fix the sampler's nonce and answer the hidden frame as a loaded site would (no network)."""
    page.add_init_script("crypto.randomUUID = () => 'fixed-nonce';")
    loaded = '<script>parent.postMessage({nonce: "fixed-nonce", result: "sampled"}, "*")</script>'
    page.route("**/web/**", lambda route: route.fulfill(content_type="text/html", body=loaded))


def test_a_site_on_a_private_network_asks_once_and_a_yes_is_remembered_by_the_host(open_deck, rig):
    p = ready(open_deck("# T\n", before=answering_the_frame, **VIEW))
    p.evaluate(ASK, PRIVATE_SITE)
    p.wait_for_selector(DIALOG)
    text = p.inner_text(DIALOG)
    assert "Allow a site on your private network?" in text and "10.255.255.1" in text
    assert p.locator(DIALOG).count() == 1
    assert p.inner_text(f"{DIALOG} button[data-trust=yes]") == "Allow"
    p.click(f"{DIALOG} button[data-trust=yes]")
    assert p.evaluate("window.__outcome") == {"value": "sampled"}
    # asked once per host: the next sample of the host opens at once
    p.evaluate(ASK, PRIVATE_SITE + "other")
    assert p.evaluate("window.__outcome") == {"value": "sampled"}
    assert p.locator(DIALOG).count() == 0
    kept = os.path.join(rig.dir.name, ".cache", "skyde", "private_sites.json")
    with open(kept, encoding="utf-8") as f:
        assert f.read() == '["10.255.255.1"]'


def test_not_now_names_the_host_and_address_and_nothing_is_remembered(open_deck, rig):
    requests = []

    def record(page):
        page.on("request", lambda request: requests.append(request.url))

    p = ready(open_deck("# T\n", before=record, **VIEW))
    p.evaluate(ASK, PRIVATE_SITE)
    p.wait_for_selector(DIALOG)
    p.click(f"{DIALOG} button[data-trust=no]")
    assert p.evaluate("window.__outcome") == {
        "error": "10.255.255.1 is on a private network (10.255.255.1) and was not allowed"
    }
    assert not [url for url in requests if "/web/" in url]  # no frame was ever loaded
    kept = os.path.join(rig.dir.name, ".cache", "skyde", "private_sites.json")
    assert not os.path.exists(kept)
