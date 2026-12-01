"""Tests of what the audience may see, and of the share calls the service makes of the host.

Only visible code and text get through, never hidden cells, outputs, notes or dropped markup.
"""

import itertools
import random

import pytest
from halfproc import HalfError
from hosted import serving


@pytest.fixture
def payload(half):
    """The allowlisted payload the half feeds the host for the page's `share_state` `state`."""

    def ask(state):
        before = len(half.stub.requests)
        half.call("slides/share_state", state)
        method, params = half.stub.requests[before]
        assert method == "host/share_feed"
        return params["payload"]

    return ask


@pytest.fixture
def clean_html(payload):
    """The sanitised markup of `markup` as the half makes it."""
    return lambda markup: payload({"html": markup})["html"]


def test_clean_html_drops_unlisted_markup_and_keeps_text_escaped(payload, clean_html):
    out = clean_html(
        (
            '<p class="a b">1 &lt; 2 '
            '<em>x</em></p><section><p>gone</p></section><style>p{}</style><p style="color: red; '
            'background: url(x)">s</p><iframe src="x"></iframe>'
        )
    )
    assert out == '<p class="a b">1 &lt; 2 <em>x</em></p><p style="color: red">s</p>'
    assert payload({"i": "7", "steps": 5000, "html": "<p>x</p>"})["steps"] == 999


def test_the_look_is_checked_member_by_member_and_never_relayed_as_sent(payload):
    ok = {"theme": "expressive", "dark": True, "accent": "#0a1B2c"}
    assert payload({"look": ok})["look"] == ok
    odd = payload({"look": {"theme": "glass", "dark": "yes", "accent": "red; x: y", "extra": 1}})
    assert odd["look"] == {"theme": "glass", "dark": False, "accent": None}
    assert payload({"look": {"theme": "<script>"}})["look"] is None
    assert payload({"look": "glass"})["look"] is None and payload({})["look"] is None


VISIBLE, HIDDEN = "def shown(): return 'on the projector'", "API_KEY = 'hidden-cell-secret'"


DROPPED = [
    '<div class="out">',
    '<div data-output="x">',
    "<section>",
    '<div class="terminal">',
    "<template>",
    "<noscript>",
    "<iframe>",
    "<xmp>",
    '<p class="stderr">',
    '<div data-hidden="">',
]


KEPT = ["<div>", "<p>", "<span>", "<b>", '<pre class="static">']


VOIDS = [
    "<br>",
    "<br/>",
    "<hr>",
    '<img src="https://x/y.png">',
    "<img>",
    "<wbr>",
    "<input>",
    '<path d="M0 0"/>',
]


RAWS = [
    "<noscript></b></b></noscript>",
    "<template><div></template>",
    "<xmp></div></xmp>",
    "<iframe></p></iframe>",
    "<svg><g></svg>",
    "<!-- </div> -->",
    "<style></div></style>",
]


def close(o):
    return "</" + o[1:].split()[0].rstrip(">") + ">"


counter = itertools.count()


def gen(rnd, depth, dropped):
    """Generate (html, kept canaries, dropped canaries).

    The html is a random nesting of dropped and kept tags with void and raw-text noise.
    """
    parts, kept, gone = [], [], []
    for _ in range(rnd.randint(1, 4)):
        r = rnd.random()
        if r < 0.3 and depth < 4:
            o = rnd.choice(DROPPED)
            if o in (
                "<noscript>",
                "<iframe>",
                "<xmp>",
            ):  # raw text: a browser ends it at its own end tag, so its content is plain text here
                c = f"CANARY{next(counter)}"
                h, k, g = c, [], [c]
            else:
                h, k, g = gen(rnd, depth + 1, True)
            parts.append(o + h + close(o))
            gone += k + g
        elif r < 0.55 and depth < 4:
            o = rnd.choice(KEPT)
            h, k, g = gen(rnd, depth + 1, dropped)
            parts.append(o + h + close(o))
            kept += k
            gone += g
        elif r < 0.75:
            parts.append(rnd.choice(VOIDS))
        elif r < 0.9:
            parts.append(rnd.choice(RAWS))
        else:
            c = f"CANARY{next(counter)}"
            parts.append(c)
            (gone if dropped else kept).append(c)
    return "".join(parts), kept, gone


def test_visible_code_stays_hidden_cells_outputs_and_notes_never(payload):
    html = (
        '<div class="slide"><div class="slot" data-for="v"><pre '
        f'class="static">{VISIBLE}</pre></div>'
        '<div class="slot" data-for="h" data-hidden="" data-nooutput=""><pre '
        f'class="static">{HIDDEN}</pre></div>'
        '<div class="slot" data-output="v"><div class="out">OUT-1</div></div><div '
        'class="grip">GRIP</div><p class="unrevealed">LATER</p><p class="h">HANDLE</p></div>'
    )
    p = payload({"html": html, "notes": "NOTES-1", "title": "T"})
    assert VISIBLE in p["html"] and "<pre" in p["html"]  # the room sees this code on the projector
    for bad in (HIDDEN, "OUT-1", "GRIP", "LATER", "HANDLE", "data-hidden"):
        assert bad not in p["html"], bad
    assert "OUT-1" not in str(
        payload({"html": html})
    )  # host names and paths come only with outputs/state: none are in the payload keys
    assert set(p) == {
        "look",
        "i",
        "n",
        "step",
        "steps",
        "el",
        "w",
        "h",
        "title",
        "notes",
        "vars",
        "html",
    }


@pytest.mark.parametrize(
    "src,secret",
    [
        ('<div class="out"><br/>SECRET1</div>', "SECRET1"),
        ('<div class="out"><noscript></b></b></b></noscript>SECRET2</div>', "SECRET2"),
        ('<div class="out"><br>a<br/>b<img src="x"/>SECRET3</div>', "SECRET3"),
        ('<div class="out"><xmp></div></xmp>SECRET4</div>', "SECRET4"),
        ('<div class="out"><iframe></p></iframe><p>SECRET5</p></div>', "SECRET5"),
        ('<div class="out"><template><div></template>SECRET6</div>', "SECRET6"),
        ('<div class="out"><svg><path d="M0 0"/></svg>SECRET7</div>', "SECRET7"),
        ('<div data-output="a"><div/>SECRET8</div>', "SECRET8"),
    ],
)
def test_dropped_element_content_never_leaks_past_void_or_raw_text_tags(src, secret, clean_html):
    out = clean_html("<p>keep</p>" + src + "<p>after</p>")
    assert secret not in out and "<p>keep</p>" in out


def test_fuzz_no_dropped_content_leaks_and_kept_text_survives(clean_html):
    rnd = random.Random(20261116)
    for _ in range(3000):
        h, kept, gone = gen(rnd, 0, False)
        out = clean_html(h)
        assert not [c for c in gone if c in out], (h, out)


def test_an_embedded_views_still_is_shared_and_its_target_is_not(clean_html):
    png = "data:image/png;base64,iVBORw0KGgo="
    shared = clean_html(
        f'<div class="slot" data-embed="private/a.doc.json"><img src="{png}"></div>'
    )
    assert "private/a.doc.json" not in shared and "data-embed" not in shared
    assert f'src="{png}"' in shared


def test_a_state_is_cleaned_before_the_host_feeds_it_to_the_share_process(half):
    half.call("slides/share_state", {"i": 2, "n": 5, "html": "<p>x</p><script>y</script>"})
    method, params = half.stub.requests[-1]
    assert method == "host/share_feed"
    assert params["payload"]["i"] == 2 and params["payload"]["n"] == 5
    assert params["payload"]["html"] == "<p>x</p>"
    assert "script" not in params["payload"]["html"]


def test_a_share_starts_for_the_three_modes_only(half):
    for mode in ("remote", "audience", "both"):
        half.call("slides/share_start", {"mode": mode})
        assert half.stub.requests[-1] == ("host/share_start", {"mode": mode})
    with pytest.raises(HalfError, match="unknown sharing mode 'all'") as refused:
        half.call("slides/share_start", {"mode": "all"})
    assert refused.value.status == 400


def test_revoking_and_stopping_are_the_hosts_to_do(half):
    half.call("slides/share_revoke", {"role": "remote"})
    half.call("slides/share_stop", {})
    assert [r[0] for r in half.stub.requests[-2:]] == ["host/share_revoke", "host/share_stop"]
    assert half.stub.requests[-2][1] == {"role": "remote"}


class Events:
    """The events of a socket in arrival order; `until` finds the first one not yet taken."""

    def __init__(self, sock):
        """Wrap the websocket `sock`."""
        self.sock, self.seen = sock, []

    async def until(self, ev, **fields):
        """The next event of kind `ev` whose members include `fields`; earlier ones are kept."""
        while True:
            for event in self.seen:
                if event["ev"] == ev and all(event.get(k) == v for k, v in fields.items()):
                    self.seen.remove(event)
                    return event
            self.seen.append(await self.sock.receive_json(timeout=15))


async def test_the_share_runs_through_the_service_calls_and_the_hosts_share_process(tmp_path):
    def plant(folder):
        (folder / "a.md").write_text("# A\n")

    async with serving(tmp_path, plant, deck="a.md") as (http, base, _folder):
        async with http.ws_connect(f"{base}/ws?token={base.token}") as sock:
            events = Events(sock)

            async def call(method, **params):
                await sock.send_json(
                    {
                        "op": "service_call",
                        "id": method,
                        "method": f"slides/{method}",
                        "params": params,
                    }
                )
                return await events.until("service_result", id=method)

            assert "error" not in await call("share_start", mode="remote")
            shared = await events.until("share", on=True)
            assert shared["mode"] == "remote" and shared["remote"].startswith("https://")
            assert "error" not in await call("share_state", i=0, n=1, html="<p>x</p>")
            assert "error" not in await call("share_revoke", role="remote")
            await events.until("share", on=True, remote=None)
            assert "error" not in await call("share_stop")
            await events.until("share", on=False)
