"""The service's cell list (run-check's) must equal the page's parser (`tools/deck.mjs list`).

They compare ids, order and languages. Cells of an {include}d deck are skipped by both: the page
expands includes at load, deck.js and run-check see only the deck's own text.
"""

import json
import pathlib
import subprocess

import pytest

ROOT = pathlib.Path(__file__).resolve().parents[3]
FIXTURES = {
    ("anonymous and explicit ids"): (
        "# A\n```{code-cell} python\n1\n```\n```{code-cell} python\n:id: c1\n2\n```\n"
        "```{code-cell} python\n3\n```\n\n---\n\n```{code-cell} python\n4\n```\n"
    ),
    ("languages"): (
        "```{code-cell} r\n:id: a\n1\n```\n```{code-cell}\n2\n```\n```{code-cell} julia\n3\n```\n"
        "```{code-cell} bash\n:id: sh\necho hi\n```\n"
    ),
    ("frontmatter, regions and layouts"): (
        "---\ntitle: T\nlayout: two-cols\n---\n# One\n::left::\n```{code-cell} python\n:id: l\n1\n"
        "```\n::right::\n```{code-cell} python\n:id: r\n2\n```\n\n---\nlayout: code\n---\n\n"
        "```{code-cell} python\n3\n```\n"
    ),
    ("other fences, nested backticks and blocks"): (
        "# T\n````python\n```{code-cell} python\nnot a cell\n```\n````\n```{output} a\n```\n"
        "```{code-cell} python\n:id: real\nprint('```')\n```\n::: block {#b x=1}\ntext\n:::\n"
        "```{terminal}\n```\n```{code-cell} python\n:timeout: 3\n:show: none\nx\n```\n"
    ),
    ("include is skipped"): (
        "# A\n```{include} other.md\n```\n```{code-cell} python\n:id: mine\n1\n```\n"
    ),
    ("empty cells and tilde-free"): (
        "```{code-cell} python\n```\n```{code-cell} python\n:id: e\n```\n```{code-cell} python\n"
        ":id: x\n1\n```\n"
    ),
    ("tilde fences are not fences"): (
        "~~~{code-cell} python\n:id: t\n1\n~~~\n```{code-cell} python\n:id: k\n2\n```\n"
    ),
    ("crlf"): (
        "# A\r\n```{code-cell} python\r\n:id: a\r\n1\r\n```\r\n```{code-cell} r\r\n2\r\n```\r\n"
    ),
}


@pytest.mark.parametrize("name", FIXTURES)
def test_the_services_cell_list_matches_the_page_parser(name, tmp_path, half):
    deck = tmp_path / "d.md"
    deck.write_bytes(FIXTURES[name].encode())
    half.use_workspace(tmp_path)
    node = json.loads(
        subprocess.run(
            ["node", "tools/deck.mjs", "list", str(deck)],
            cwd=ROOT,
            capture_output=True,
            text=True,
            check=True,
        ).stdout
    )["cells"]
    ours = half.call("slides/cells", {"path": "d.md"})["cells"]
    assert [(c["id"], c["lang"]) for c in ours] == [(c["id"], c["lang"]) for c in node]


def test_web_items_match_the_page_parser_with_tilde_and_backtick_fences(tmp_path, half):
    text = (
        "# A\n~~~{web}\n:port: 8050\n~~~\n```{web}\n:port: 8051\n:id: w\n```\n````{web}\n:port: "
        "8052\n```\n:port: 8053\n````\n"
    )
    deck = tmp_path / "d.md"
    deck.write_text(text)
    half.use_workspace(tmp_path)
    out = subprocess.run(
        ["node", "tools/deck.mjs", "list", str(deck)],
        cwd=ROOT,
        capture_output=True,
        text=True,
        check=True,
    )
    page_ports = [
        int(i["attrs"]["port"])
        for s in json.loads(out.stdout)["slides"]
        for i in s["items"]
        if i["kind"] == "web"
    ]
    ours = half.call("slides/cells", {"path": "d.md"})["web"]
    assert [item["port"] for item in ours] == page_ports == [8051, 8052]
