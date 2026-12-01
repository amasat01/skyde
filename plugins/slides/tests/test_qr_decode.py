"""Every QR style, eye shape, gradient and frame still decodes with the system decoder."""

import itertools
import pathlib
import subprocess

URL = "https://192.168.100.100:55555/r#abcdefghijklmnopqrstuv"


STYLES, EYES = (
    ["square", "rounded", "dots", "diamond", "bars"],
    ["square", "rounded", "circle", "leaf"],
)


LOGO = "data:image/svg+xml;utf8," + (
    "%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 10 10'%3E%3Ccircle cx='5' cy='5' "
    "r='5' fill='%23e5222a'/%3E%3C/svg%3E"
)


THEMES = {"light": ("#ffffff", "#111111"), "dark": ("#0b0e12", "#f0f0f0")}


SCRIPT = str(pathlib.Path(__file__).with_name("qr_decode.swift"))


RENDER = (
    """async ({ o, bg, fg, logo }) => {
  const { render, resolveStyle } = await import('/plugins/slides/page/qrstyle.js');
  document.body.innerHTML = ''; const host = Object.assign(document.createElement('div'), { id:
    'h' }); Object.assign(host.style, { background: bg, color: fg, width: '380px', height:
    '420px', display: 'grid', placeItems: 'center' }); document.body.append(host);
  host.append(render('%s', resolveStyle(host, '', { fg, ...o }), host, 'audience', logo));
  host.firstChild.style.width = '360px';
}"""
    % URL
)


def cases():
    for th, (bg, fg) in THEMES.items():
        for s, e in itertools.product(STYLES, EYES):
            yield f"{th}-{s}-{e}", dict(o={"style": s, "eye": e}, bg=bg, fg=fg)
        yield (
            f"{th}-gradient",
            dict(
                o={
                    "fg": "linear-gradient(45deg, %s, %s)"
                    % (("#0a3d91", "#7a1fa2") if th == "light" else ("#ffd166", "#06d6a0")),
                    "style": "rounded",
                    "eye": "leaf",
                },
                bg=bg,
                fg=fg,
            ),
        )
        for z in ("10", "14", "18", "20"):
            yield (
                f"{th}-logo-{z}",
                dict(o={"logo": "deck", "logo-size": z}, bg=bg, fg=fg, logo=LOGO),
            )
        yield (
            f"{th}-logo-max-square",
            dict(o={"logo": "deck", "logo-size": "22"}, bg=bg, fg=fg, logo=LOGO),
        )
        yield (
            f"{th}-logo-max-dots",
            dict(
                o={"logo": "deck", "logo-size": "22", "style": "dots", "eye": "circle"},
                bg=bg,
                fg=fg,
                logo=LOGO,
            ),
        )
        yield f"{th}-frame-box", dict(o={"frame": "box"}, bg=bg, fg=fg)
        yield (
            f"{th}-frame-label",
            dict(o={"frame": "label", "style": "rounded", "eye": "rounded"}, bg=bg, fg=fg),
        )
        yield (
            f"{th}-solid-bg",
            dict(o={"bg": "#fff3d6", "fg": "#222222", "margin": "2"}, bg=bg, fg=fg),
        )
    yield (
        "guard-low-contrast",
        dict(o={"fg": "#8a8a8a", "eye-color": "#8c8c8c"}, bg="#999999", fg="#8a8a8a"),
    )


def test_every_style_decodes_back_to_the_url(open_deck, tmp_path):
    p = open_deck("# x\n")
    files = []
    for name, kw in cases():
        p.evaluate(RENDER, {"logo": None, **kw})
        f = tmp_path / f"{name}.png"
        p.locator("#h").screenshot(path=str(f))
        files.append(f)
    out = subprocess.run(
        ["swift", SCRIPT, *map(str, files)], capture_output=True, text=True, timeout=600
    )
    got = dict(line.split("\t") for line in out.stdout.strip().splitlines())
    assert len(got) == len(files), out.stderr[-800:]
    bad = sorted(pathlib.Path(k).stem for k, v in got.items() if v != URL)
    assert not bad, f"{len(bad)} of {len(files)} did not decode: {bad}"
    assert (
        p.evaluate("document.querySelector('#h svg').dataset.guard") == "adjusted"
    )  # the last case: the low-contrast colours were swapped
