"""Reading files and folders through the host: listings, deck-relative paths and refusals."""

import hashlib
from pathlib import Path

import pytest

KINDS = ["local", "ssh"]


@pytest.mark.parametrize("kind", KINDS)
async def test_read_file_text_relative_tag_empty_and_odd_names(hosted, kind):
    world, page, target = await hosted(kind)
    world.plant("proj/sub/mod.py", "x = 'café'\nprint(x)\n")
    world.plant("proj/it's here.txt", "")
    home = str(world.home)
    at_proj = {**target, "cwd": f"{home}/proj"}
    # Not connected: the host reads through a temporary transport.
    await page.op(op="read_file", target=at_proj, path="sub/mod.py", tag="t1")
    assert await page.wait("file", tag="t1") == {
        "ev": "file",
        "root": "target",
        "host": target["host"],
        "path": "sub/mod.py",
        "text": "x = 'café'\nprint(x)\n",
        "size": 21,
        "hash": hashlib.sha256("x = 'café'\nprint(x)\n".encode()).hexdigest(),
        "truncated": False,
        "tag": "t1",
    }
    await page.op(op="read_file", target=at_proj, path="it's here.txt")
    empty = await page.wait("file", path="it's here.txt")
    assert empty["text"] == "" and empty["size"] == 0 and "tag" not in empty
    # An absolute path, with a `~` working folder.
    await page.op(
        op="read_file", target={**target, "cwd": "~/proj"}, path=f"{home}/proj/sub/mod.py"
    )
    assert (await page.wait("file", path=f"{home}/proj/sub/mod.py"))["size"] == 21
    await page.op(op="list_dir", target=at_proj, path=f"{home}/proj", tag="tree:x")
    assert (await page.wait("dir", tag="tree:x"))["tag"] == "tree:x"


@pytest.mark.parametrize("kind", KINDS)
async def test_read_file_cap_binary_and_missing(hosted, kind):
    world, page, target = await hosted(kind)
    world.plant("big.txt", "€" * 100000)  # 300000 bytes; the cap cuts a 3-byte character in half
    Path(world.path("blob.bin")).write_bytes(b"text first" + b"\0" + b"\1\2")
    await page.op(op="read_file", target=target, path="big.txt")
    ev = await page.wait("file", path="big.txt")
    assert (
        ev["truncated"] is True
        and ev["size"] == 300000
        and 87000 < len(ev["text"]) <= 87382
        and ev["text"].startswith("€€")
    )
    for path, message in [
        ("blob.bin", "not a text file: blob.bin"),
        ("nope.txt", "file not found on the host: nope.txt"),
        (".", "file not found on the host: ."),  # a folder is not a file
    ]:
        await page.op(op="read_file", target=target, path=path)
        assert message in (await page.wait("error", op="read_file", path=path))["msg"]
