"""The deck methods of the service: reading, saving under a base version, comments, assets."""

import base64
import hashlib
import os

import pytest
from halfproc import HalfError, HostRefusedError


def sha(data):
    """The version the service gives a file: the SHA-256 of its bytes (the host's file hash)."""
    return hashlib.sha256(data).hexdigest()


@pytest.fixture
def served(half, tmp_path):
    """The half on `tmp_path`, its host standing in for `host/write_file` under the base rule.

    Returns (half, the `host/write_file` requests in order); the other requests are only logged.
    """
    calls = []
    other = half.stub.request

    def request(method, params):
        if method != "host/write_file":
            return other(method, params)
        calls.append((method, params))
        full = tmp_path / params["path"]
        current = sha(full.read_bytes()) if full.is_file() else None
        if current != params.get("base"):
            raise HostRefusedError(f"{params['path']}: changed on disk", 409)
        data = base64.b64decode(params["bytes"]) if "bytes" in params else params["text"].encode()
        full.write_bytes(data)
        return {"hash": sha(data)}

    half.stub.request = request
    half.use_workspace(tmp_path)
    return half, calls


def test_the_deck_answer_carries_text_outputs_version_and_front_matter(tmp_path, served):
    half, _ = served
    text = "---\ntemplate: ocean\n---\n# One\r\n"
    (tmp_path / "talk.md").write_bytes(text.encode())
    (tmp_path / "talk.md.outputs.json").write_text('{"c1": []}')
    answer = half.call("slides/deck", {"path": "talk.md"})
    assert answer["text"] == text and answer["outputs"] == {"c1": []}
    assert answer["version"] == sha(text.encode())
    assert (answer["path"], answer["dir"]) == ("talk.md", ".")
    assert answer["frontmatter"] == {"template": "ocean"}


def test_a_broken_outputs_file_only_warns(tmp_path, served):
    half, _ = served
    (tmp_path / "talk.md").write_text("# One\n")
    (tmp_path / "talk.md.outputs.json").write_text("{nope")
    answer = half.call("slides/deck", {"path": "talk.md"})
    assert answer["outputs"] == {} and "outputs file unreadable" in answer["warning"]


def test_a_save_writes_the_outputs_then_the_deck_and_answers_the_new_version(tmp_path, served):
    half, calls = served
    (tmp_path / "talk.md").write_text("# One\n")
    version = half.call("slides/deck", {"path": "talk.md"})["version"]
    saved = half.call(
        "slides/save",
        {"path": "talk.md", "text": "# Two\n", "outputs": {"a": 1}, "version": version},
    )
    assert saved["version"] == sha(b"# Two\n")
    assert (tmp_path / "talk.md").read_text() == "# Two\n"
    assert [c[1]["path"] for c in calls] == ["talk.md.outputs.json", "talk.md"]
    assert (tmp_path / "talk.md.outputs.json").read_text() == '{"a": 1}'


def test_a_save_over_a_changed_file_is_a_409_and_writes_the_deck_not(tmp_path, served):
    half, _ = served
    (tmp_path / "talk.md").write_text("# One\n")
    version = half.call("slides/deck", {"path": "talk.md"})["version"]
    (tmp_path / "talk.md").write_text("# Theirs\n")
    with pytest.raises(HalfError) as refused:
        half.call(
            "slides/save",
            {"path": "talk.md", "text": "# Mine\n", "outputs": {}, "version": version},
        )
    assert (refused.value.status, str(refused.value)) == (409, "changed on disk")
    assert (tmp_path / "talk.md").read_text() == "# Theirs\n"


def test_the_version_of_one_deck_is_refused_for_another_even_with_equal_mtimes(tmp_path, served):
    half, _ = served
    (tmp_path / "a.md").write_text("# A\n")
    (tmp_path / "b.md").write_text("# B\n")
    stamp = os.stat(tmp_path / "a.md").st_mtime_ns
    os.utime(tmp_path / "b.md", ns=(stamp, stamp))
    version_a = half.call("slides/deck", {"path": "a.md"})["version"]
    assert version_a != half.call("slides/deck", {"path": "b.md"})["version"]
    with pytest.raises(HalfError) as refused:
        half.call(
            "slides/save",
            {"path": "b.md", "text": "# from A\n", "outputs": {}, "version": version_a},
        )
    assert refused.value.status == 409 and (tmp_path / "b.md").read_text() == "# B\n"


def test_a_save_without_a_version_is_a_409_and_a_malformed_one_a_400(tmp_path, served):
    half, _ = served
    (tmp_path / "talk.md").write_text("# One\n")
    with pytest.raises(HalfError) as refused:
        half.call("slides/save", {"path": "talk.md", "text": "x", "outputs": {}})
    assert (refused.value.status, str(refused.value)) == (409, "version required")
    with pytest.raises(HalfError) as bad:
        half.call("slides/save", {"path": "talk.md", "text": 1, "outputs": {}, "version": "x"})
    assert bad.value.status == 400


def test_comments_are_read_and_saved_under_the_same_version_rule(tmp_path, served):
    half, _ = served
    (tmp_path / "talk.md").write_text("# One\n")
    assert half.call("slides/comments", {"path": "talk.md"}) == {"comments": {}, "version": None}
    first = half.call(
        "slides/save_comments",
        {"path": "talk.md", "comments": {"s1": [{"id": 1}]}, "version": "new"},
    )
    assert half.call("slides/comments", {"path": "talk.md"})["version"] == first["version"]
    with pytest.raises(HalfError) as stale:
        half.call("slides/save_comments", {"path": "talk.md", "comments": {}, "version": "new"})
    assert stale.value.status == 409
    assert (
        tmp_path / "talk.md.comments.json"
    ).read_text() == '{\n "s1": [\n  {\n   "id": 1\n  }\n ]\n}'


def asset(half, name, data=b"png"):
    """The `asset` answer for `data` stored as `name` next to talk.md."""
    return half.call(
        "slides/asset",
        {"path": "talk.md", "name": name, "bytes": base64.b64encode(data).decode()},
    )


def test_an_asset_gets_a_safe_name_and_never_overwrites(tmp_path, served):
    half, _ = served
    (tmp_path / "talk.md").write_text("# One\n")
    assert asset(half, "my pic!.PNG") == {"path": "assets/my-pic.png"}
    assert asset(half, "my pic!.PNG", b"other") == {"path": "assets/my-pic-1.png"}
    assert (tmp_path / "assets" / "my-pic.png").read_bytes() == b"png"


def test_an_asset_of_another_kind_or_through_a_link_out_is_refused(tmp_path, served):
    half, _ = served
    (tmp_path / "talk.md").write_text("# One\n")
    with pytest.raises(HalfError) as kind:
        asset(half, "x.exe")
    assert kind.value.status == 400
    outside = tmp_path.parent / "elsewhere"
    outside.mkdir()
    os.symlink(outside, tmp_path / "assets")
    with pytest.raises(HalfError) as link:
        asset(half, "x.png")
    assert link.value.status == 400 and not list(outside.iterdir())


def test_an_include_is_a_markdown_file_of_the_deck_folder_up_to_one_megabyte(tmp_path, served):
    half, _ = served
    (tmp_path / "talk.md").write_text("# One\n")
    (tmp_path / "more.md").write_text("# More\n")
    ask = {"path": "talk.md", "file": "more.md"}
    assert half.call("slides/include", ask) == {"text": "# More\n"}
    for refused in ("talk.md", "../x.md", "more.txt", "/etc/passwd.md", "none.md"):
        with pytest.raises(HalfError) as e:
            half.call("slides/include", {"path": "talk.md", "file": refused})
        assert e.value.status == 404


def test_the_decks_are_the_markdown_files_one_folder_deep_without_hidden_or_sidecars(
    tmp_path, half
):
    (tmp_path / "a.md").write_text("")
    (tmp_path / ".h.md").write_text("")
    (tmp_path / "a.md.outputs.json").write_text("{}")
    (tmp_path / "sub").mkdir()
    (tmp_path / "sub" / "b.md").write_text("")
    (tmp_path / "assets").mkdir()
    (tmp_path / "assets" / "c.md").write_text("")
    half.use_workspace(tmp_path)
    assert half.call("slides/decks", {}) == {"decks": ["a.md", "sub/b.md"]}


def test_a_start_with_nothing_open_lists_no_decks_and_is_no_error(half):
    half.use_workspace("")  # nothing open yet: the host's handshake sends ""
    assert half.call("slides/decks", {}) == {"decks": []}
