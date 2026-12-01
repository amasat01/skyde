"""Tests of tools/deck.mjs: list, check and edit on fixtures.

Edits leave every untouched byte as it was, and check reports pasteboard items, alt text, and
invalid rotate, crop, animation and connector keys.
"""

import json
import os
import pathlib
import subprocess

ROOT = pathlib.Path(__file__).resolve().parents[3]


DECK = """---
title: T
---
# One

::: block {#a x=10 y=10 w=50 h=20}
hello
:::
```{code-cell} python
:id: c
:x: 5
:y: 40
:w: 90
:h: 30
print(1)
```

---

# Two
<!-- speak -->
"""


def tool(*args):
    return subprocess.run(
        ["node", "tools/deck.mjs", *args], cwd=ROOT, capture_output=True, text=True
    )


def fixture(tmp_path, text=DECK):
    f = tmp_path / "d.md"
    f.write_bytes(text.encode())
    return f


def test_list_gives_slides_items_rects_and_notes(tmp_path):
    r = tool("list", str(fixture(tmp_path)))
    assert r.returncode == 0, r.stderr
    s = json.loads(r.stdout)["slides"]
    assert (
        [x["title"] for x in s] == ["One", "Two"]
        and s[1]["notes"] == "speak"
        and s[0]["layout"] == "default"
    )
    assert [(i["id"], i["kind"], i["rect"]) for i in s[0]["items"]] == [
        ("a", "block", {"x": 10, "y": 10, "w": 50, "h": 20}),
        ("c", "cell", {"x": 5, "y": 40, "w": 90, "h": 30}),
    ]
    assert s[0]["items"][0]["attrs"]["w"] == "50"


def test_check_is_clean_or_warns_with_exit_1(tmp_path):
    r = tool("check", str(fixture(tmp_path)))
    assert r.returncode == 0 and json.loads(r.stdout) == []
    bad = (
        DECK.replace("w=50", "w=95 bogus=1 step=3")
        .replace(":h: 30", ":h: 90")
        .replace("# Two", "# Two\n```{output} ghost\n```\n::: block {#a}\ndup\n:::")
    )
    r = tool("check", str(fixture(tmp_path, bad)))
    assert r.returncode == 1
    msgs = " | ".join(w["warning"] for w in json.loads(r.stdout))
    for part in (
        "duplicate id",
        'unknown attribute "bogus"',
        "rect outside 0..100",
        'missing cell "ghost"',
        "step 1 is skipped",
    ):
        assert part in msgs, msgs


def test_edit_changes_only_the_edited_bytes_and_reports_new_ids(tmp_path):
    f = fixture(tmp_path)
    os.chmod(f, 0o640)
    r = tool("edit", str(f), "setAttrs", '[0, "a", {"step": "2", "color": "var(--accent1)"}]')
    assert r.returncode == 0, r.stderr
    assert json.loads(r.stdout) == {"ok": True, "changed": True, "ids": []}
    assert f.read_text() == DECK.replace(
        "{#a x=10 y=10 w=50 h=20}", "{#a x=10 y=10 w=50 h=20 step=2 color=var(--accent1)}"
    )
    assert (f.stat().st_mode & 0o777) == 0o640 and [p.name for p in tmp_path.iterdir()] == [
        "d.md"
    ]  # atomic: no temp left
    r = tool(
        "edit",
        str(f),
        "insertBlock",
        '[1, {"kind": "text", "content": "new", "rect": {"x": 1, "y": 2, "w": 30, "h": 10}}]',
    )
    ids = json.loads(r.stdout)["ids"]
    assert len(ids) == 1 and f"{{#{ids[0]} x=1 y=2 w=30 h=10}}" in f.read_text()
    tool("edit", str(f), "setNotes", '[1, "line one\\nline two"]')
    assert "<!--\nline one\nline two\n-->" in f.read_text()
    r = tool("edit", str(f), "setAttrs", '[0, "a", {"x": "10"}]')
    assert json.loads(r.stdout)["changed"] is False


def test_edit_keeps_crlf_and_refuses_unknown_functions_and_bad_input(tmp_path):
    f = fixture(tmp_path, DECK.replace("\n", "\r\n"))
    assert tool("edit", str(f), "setAttrs", '[0, "c", {"y": "41"}]').returncode == 0
    assert f.read_bytes() == DECK.replace("\n", "\r\n").replace(":y: 40", ":y: 41").encode()
    before = f.read_bytes()
    for args in (
        ("ensureIds", "[]"),
        ("setAttrs", "not json"),
        ("setAttrs", '[0, "missing", {"x": "1"}]'),
        ("setAttrs", '[9, "a", {}]'),
    ):
        r = tool("edit", str(f), *args)
        assert r.returncode == 2 and r.stderr, args
    assert f.read_bytes() == before


def test_slide_keys_are_listed_and_unknown_keys_warned(tmp_path):
    text = DECK.replace(
        "---\n\n# Two", '---\nbackground: "#102030"\ntext: light\nbogus: 1\n---\n# Two'
    )
    s = json.loads(tool("list", str(fixture(tmp_path, text))).stdout)
    assert s["keys"] == {"title": "T"} and s["slides"][1]["keys"] == {
        "background": "#102030",
        "text": "light",
        "bogus": "1",
    }  # quotes read as content
    r = tool("check", str(fixture(tmp_path, text)))
    assert r.returncode == 1
    assert [w["warning"] for w in json.loads(r.stdout)] == ['unknown slide key "bogus"']


PASTEBOARD_DECK = (
    "# One\n::: block {#a x=-40 y=10 w=20 h=10}\nout\n:::\n::: block {#b x=10 y=10 w=20 h=10 z=2}\n"
    "in\n:::\n"
)


def test_check_reports_the_pasteboard_as_info_and_alt_as_warning(tmp_path):
    f = tmp_path / "d.md"
    f.write_text(PASTEBOARD_DECK)
    r = tool("check", str(f))
    out = json.loads(r.stdout)
    assert (
        r.returncode == 0
        and [o["id"] for o in out if "info" in o] == ["a"]
        and not any("warning" in o for o in out)
    )
    f.write_text(
        PASTEBOARD_DECK
        + "![](x.png)\n--- \n"[:-5]
        + "\n---\nsection: S\nsummary: true\n---\n# Two\n"
    )
    r = tool("check", str(f))
    out = json.loads(r.stdout)
    assert r.returncode == 1 and [o["warning"] for o in out if "warning" in o] == [
        "image without alt text (x.png)"
    ]
    assert "unknown" not in r.stdout
    r = tool("check", str(f), "--order")
    assert "reading order: a, b (z 2)" in r.stdout


OK = (
    "# A\n::: block {#a x=10 y=10 w=20 h=10 rotate=15 anim=zoom emph=pulse step=1}\nx\n:::\n::: "
    "block {#b x=50 y=10 w=20 h=10 crop=1,2,3,4}\ny\n:::\n::: shape {#c kind=connector from=a to=b "
    "route=elbow}\n:::\n::: shape {#ln x=10 y=50 w=30 h=0 kind=arrow}\n:::\n::: block {#m x=60 "
    "y=50 w=10 h=10 step=1 path=ln}\nz\n:::\n"
)


def check(tmp_path, text):
    f = tmp_path / "d.md"
    f.write_text(text)
    r = subprocess.run(
        ["node", "tools/deck.mjs", "check", str(f)], cwd=ROOT, capture_output=True, text=True
    )
    return r.returncode, json.loads(r.stdout)


def test_valid_deck_is_clean(tmp_path):
    assert check(tmp_path, OK) == (0, [])


def test_fade_in_is_known_and_an_opacity_outside_zero_to_one_hundred_is_a_warning(tmp_path):
    cell = "# A\n```{code-cell} python\n:id: c\n:fade-in: true\n:opacity: 40\n1\n```\n"
    assert check(tmp_path, cell) == (0, [])
    for bad in ("150", "-1", "half"):
        code, out = check(tmp_path, cell.replace("40", bad))
        assert code == 1 and [o["warning"] for o in out] == [
            f'opacity "{bad}" is not a percentage from 0 to 100'
        ]


def test_bad_values_and_dangling_ends_are_warnings(tmp_path):
    bad = (
        OK.replace("anim=zoom", "anim=spin")
        .replace("emph=pulse", "emph=wobble")
        .replace("route=elbow", "route=curvy")
        .replace("from=a", "from=zz")
        .replace("path=ln", "path=nope")
        .replace("rotate=15", "rotate=x")
        .replace("crop=1,2,3,4", "crop=1,2")
    )
    code, out = check(tmp_path, bad)
    w = sorted(o["warning"] for o in out)
    assert code == 1 and w == sorted(
        [
            'unknown anim "spin"',
            'unknown emph "wobble"',
            'unknown route "curvy"',
            'from "zz" is not an item of this slide',
            'path "nope" is not an item of this slide',
            'rotate "x" is not a number',
            "crop needs four numbers: l,t,r,b",
        ]
    )
