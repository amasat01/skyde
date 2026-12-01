"""The deck questions the host asks: cells, files, sidecars and front matter."""

import json

import pytest
from halfproc import HalfError

DECK = """# One
```{code-cell} python
:id: setup
x = 41
```
Some text with a fence:
````python
not a cell
````
```{code-cell} python
print("hi")
x + 1
```

---

```{code-cell} python
:timeout: 1
import time
time.sleep(20)
```
```{web}
:port: 8051
:id: w
```
"""


def listed(half, tmp_path, text):
    """The `cells` the half answers for a deck holding `text` in the workspace `tmp_path`."""
    (tmp_path / "d.md").write_text(text)
    half.use_workspace(tmp_path)
    return half.call("slides/cells", {"path": "d.md"})["cells"]


def test_cell_ids_options_and_languages_are_read_and_other_fences_skipped(half, tmp_path):
    found = listed(half, tmp_path, DECK)
    assert [(c["id"], c["lang"], c["timeout"]) for c in found] == [
        ("setup", "python", None),
        ("c1", "python", None),
        ("c2", "python", 1.0),
    ]
    assert found[1]["code"] == 'print("hi")\nx + 1'
    assert (
        listed(half, tmp_path, "```{code-cell} r\n:id: a\n1\n```\n```{code-cell}\n2\n```")[0][
            "lang"
        ]
        == "r"
    )


def test_the_cells_answer_names_cells_web_items_and_the_outputs_file_beside_a_plain_deck(
    tmp_path, half
):
    (tmp_path / "talk.md").write_text(DECK)
    half.use_workspace(tmp_path)
    answer = half.call("slides/cells", {"path": "talk.md"})
    assert [c["id"] for c in answer["cells"]] == ["setup", "c1", "c2"]
    assert answer["web"] == [{"port": 8051, "base": False, "id": "w"}]
    assert answer["outputs"] == str(tmp_path.resolve() / "talk.md.outputs.json")


def test_a_workspace_deck_keeps_its_outputs_in_the_workspace_folder(tmp_path, half):
    (tmp_path / ".skyde").mkdir()
    (tmp_path / ".skyde" / "workspace.json").write_text(json.dumps({"deck": "talk.md"}))
    (tmp_path / "talk.md").write_text("# One\n")
    (tmp_path / "other.md").write_text("# Two\n")
    half.use_workspace(tmp_path)
    assert half.call("slides/cells", {"path": "talk.md"})["outputs"] == str(
        tmp_path.resolve() / ".skyde/outputs.json"
    )
    other = half.call("slides/cells", {"path": "other.md"})["outputs"]
    assert other.endswith("other.md.outputs.json")


@pytest.mark.parametrize("path", ["missing.md", "../outside.md"])
def test_a_document_outside_the_workspace_or_missing_is_a_404(tmp_path, half, path):
    (tmp_path.parent / "outside.md").write_text("# x\n")
    half.use_workspace(tmp_path)
    with pytest.raises(HalfError) as refused:
        half.call("slides/cells", {"path": path})
    assert refused.value.status == 404


def test_the_files_answer_lists_references_and_the_deck_text_the_workspace_copy_reads(
    tmp_path, half
):
    (tmp_path / "pic.png").write_bytes(b"png")
    (tmp_path / "talk.md").write_text("# One\n\n![p](pic.png)\n")
    half.use_workspace(tmp_path)
    answer = half.call("slides/files", {"path": "talk.md"})
    assert answer["files"] == [["pic.png", str(tmp_path.resolve() / "pic.png")]]
    assert answer["trees"] == [] and answer["history"] == []
    assert answer["text"] == "# One\n\n![p](pic.png)\n"
    assert answer["sidecars"]["comments"] == str(tmp_path.resolve() / "talk.md.comments.json")


def test_a_template_folder_is_a_tree_for_the_host_to_walk(tmp_path, half):
    (tmp_path / "tpl").mkdir()
    (tmp_path / "tpl" / "conf.py").write_text("x")
    (tmp_path / "talk.md").write_text("---\ntemplate: tpl\n---\n# One\n")
    half.use_workspace(tmp_path)
    answer = half.call("slides/files", {"path": "talk.md"})
    assert answer["trees"] == [["tpl", str(tmp_path.resolve() / "tpl")]] and answer["files"] == []


def test_the_front_matter_is_flat_key_value_pairs(half):
    assert half.call(
        "slides/frontmatter",
        {"text": "---\ntemplate: a\ntemplate_mode: dark\ntemplate_python: /x/py\n---\n"},
    ) == {"template": "a", "template_mode": "dark", "template_python": "/x/py"}
