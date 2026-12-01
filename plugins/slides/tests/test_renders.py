"""Slide renders: a tool or the menu asks, a page draws one slide at a time, the service keeps them.

The page answers the host's generic page request `render {slide}` with `{number, total, png}`
(`png` is base64); the service writes `.skyde/renders/` and answers MCP image content for the tool.
"""

import asyncio
import base64
import os
import subprocess

import pytest
from halfproc import HalfError, HostRefusedError
from hosted import serving


@pytest.fixture
async def served(tmp_path):
    """(http session, base url, workspace folder) of a host opened on a new workspace."""
    async with serving(tmp_path, workspace=True) as site:
        yield site


async def play_page(http, base, sock, pngs, seen, total=None, fail=None):
    """Play the page: answer each `render` page request with its slide's picture, or `fail`."""
    while True:
        event = await sock.receive_json(timeout=10)
        if event["ev"] != "page_request":
            continue
        seen.append(event)
        url = f"{base}/api/page-request/{event['id']}"
        if fail:
            await http.post(f"{url}/failed?token={base.token}", json={"message": fail})
            continue
        number = event["params"]["slide"]
        result = {
            "number": number,
            "total": total or len(pngs),
            "png": base64.b64encode(pngs[number]).decode(),
        }
        await http.post(f"{url}?token={base.token}", json={"result": result})


async def render(http, base, sock, pngs, slides=None, **kw):
    """Ask for renders and let the fake page answer; (reply, the page requests it saw)."""
    seen = []
    page = asyncio.ensure_future(play_page(http, base, sock, pngs, seen, **kw))
    body = {} if slides is None else {"slides": slides}
    try:
        reply = await http.post(
            f"{base}/plugins/slides/api/render?token={base.token}",
            json=body,
            headers={"Origin": base},
        )
        return reply, seen
    finally:
        page.cancel()


def listing(folder):
    """The picture file names under `.skyde/renders/`."""
    return sorted(os.listdir(os.path.join(folder, ".skyde", "renders")))


async def test_a_render_of_every_slide_writes_one_file_each_and_replaces_the_set(served):
    http, base, folder = served
    async with http.ws_connect(f"{base}/ws?token={base.token}") as sock:
        reply, seen = await render(http, base, sock, {1: b"one", 2: b"two", 3: b"three"})
        assert reply.status == 200
        assert [e["params"]["slide"] for e in seen] == [1, 2, 3]
        assert (await reply.json())["written"] == [f".skyde/renders/{n}.png" for n in (1, 2, 3)]
        assert listing(folder) == ["1.png", "2.png", "3.png"]
        reply, _ = await render(http, base, sock, {1: b"new one", 2: b"new two"})  # a shorter deck
        assert reply.status == 200
        assert listing(folder) == ["1.png", "2.png"]  # no stale number 3
        with open(f"{folder}/.skyde/renders/1.png", "rb") as f:
            assert f.read() == b"new one"
    status = subprocess.run(
        ["git", "-C", folder, "status", "--porcelain"], capture_output=True, text=True
    ).stdout
    assert status == ""  # the renders are git-ignored
    assert not [
        f for f in os.listdir(f"{folder}/.skyde") if f.startswith("renders.")
    ]  # no leftovers


async def test_a_render_of_chosen_slides_replaces_only_those(served):
    http, base, folder = served
    async with http.ws_connect(f"{base}/ws?token={base.token}") as sock:
        await render(http, base, sock, {1: b"a", 2: b"b"})
        reply, seen = await render(http, base, sock, {2: b"B"}, slides=[2], total=2)
        assert reply.status == 200 and [e["params"]["slide"] for e in seen] == [2]
        assert listing(folder) == ["1.png", "2.png"]
        with (
            open(f"{folder}/.skyde/renders/1.png", "rb") as f1,
            open(f"{folder}/.skyde/renders/2.png", "rb") as f2,
        ):
            assert (f1.read(), f2.read()) == (b"a", b"B")


async def test_a_page_that_cannot_draw_ends_the_request_with_its_message(served):
    http, base, _ = served
    async with http.ws_connect(f"{base}/ws?token={base.token}") as sock:
        reply, _ = await render(http, base, sock, {}, fail="the browser could not draw a slide")
        assert reply.status == 409 and "could not draw a slide" in await reply.text()


async def test_without_a_connected_page_the_request_fails_by_name(served):
    http, base, _ = served
    reply = await http.post(
        f"{base}/plugins/slides/api/render?token={base.token}", json={}, headers={"Origin": base}
    )
    assert reply.status == 409 and "no editor page is connected" in await reply.text()


async def test_only_the_newest_editor_page_is_asked_never_a_presenter_window(served):
    http, base, _ = served
    older = await http.ws_connect(f"{base}/ws?token={base.token}&role=editor")
    newer = await http.ws_connect(f"{base}/ws?token={base.token}&role=editor")
    presenter = await http.ws_connect(f"{base}/ws?token={base.token}&role=presenter")
    reply, _ = await render(http, base, newer, {1: b"png"})
    assert reply.status == 200
    for sock in (older, presenter):  # each saw its hello and nothing after it
        seen = []
        with pytest.raises(asyncio.TimeoutError):
            while True:
                seen.append((await sock.receive_json(timeout=0.5))["ev"])
        assert "page_request" not in seen
    await newer.close()
    await older.close()
    await presenter.close()


async def test_a_presenter_window_alone_is_not_asked_to_render(served):
    http, base, _ = served
    presenter = await http.ws_connect(f"{base}/ws?token={base.token}&role=presenter")
    reply = await http.post(
        f"{base}/plugins/slides/api/render?token={base.token}", json={}, headers={"Origin": base}
    )
    assert reply.status == 409 and "no editor page is connected" in await reply.text()
    await presenter.close()


async def test_only_a_workspace_keeps_renders(tmp_path):
    def plant(folder):
        (folder / "a.md").write_text("# A\n")

    async with serving(tmp_path, plant, deck="a.md") as (http, base, _):
        r = await http.post(
            f"{base}/plugins/slides/api/render?token={base.token}",
            json={},
            headers={"Origin": base},
        )
        assert r.status == 409 and "only a workspace" in await r.text()


def mcp(http, base, name, args):
    """POST a `tools/call` to the agent endpoint; the awaitable of the JSON-RPC reply."""

    async def call():
        reply = await http.post(
            f"{base}/mcp",
            json={
                "jsonrpc": "2.0",
                "id": 1,
                "method": "tools/call",
                "params": {"name": name, "arguments": args},
            },
            headers={"Authorization": f"Bearer {base.token}"},
        )
        return await reply.json()

    return asyncio.ensure_future(call())


async def test_slides_render_answers_a_png_drawn_by_the_pages_renderer(served):
    http, base, _ = served
    png = b"\x89PNG\r\n\x1a\nslide two"
    async with http.ws_connect(f"{base}/ws?token={base.token}") as sock:
        seen = []
        page = asyncio.ensure_future(play_page(http, base, sock, {2: png}, seen, total=3))
        reply = await mcp(http, base, "slides_render", {"index": 1})
        page.cancel()
    assert seen[0]["plugin"] == "slides" and seen[0]["params"] == {"slide": 2}
    assert reply["result"]["content"] == [
        {"type": "image", "mimeType": "image/png", "data": base64.b64encode(png).decode()}
    ]


async def test_without_an_editor_page_slides_render_fails_by_name(served):
    http, base, _ = served
    presenter = await http.ws_connect(f"{base}/ws?token={base.token}&role=presenter")
    result = (await mcp(http, base, "slides_render", {"index": 0}))["result"]
    assert result["isError"] and "no editor page is connected" in result["content"][0]["text"]
    await presenter.close()


def ask_for_slide_one(half):
    """The agent tool `render` for the first slide, as the half answers it."""
    return half.call("tools/call", {"name": "render", "arguments": {"index": 0}})


def test_a_picture_over_the_size_limit_is_refused_by_name(half):
    big = base64.b64encode(b"x" * ((20 << 20) + 1)).decode()
    half.stub.page = lambda params: {"number": 1, "total": 1, "png": big}
    with pytest.raises(HalfError, match="slide 1's render is over the 20 MB limit") as refused:
        ask_for_slide_one(half)
    assert refused.value.status == 409


def test_a_page_that_does_not_answer_is_a_conflict_naming_why(half):
    def silent(params):
        raise HostRefusedError("the page did not answer slides render within 30 s")

    half.stub.page = silent
    with pytest.raises(HalfError, match="did not answer slides render") as refused:
        ask_for_slide_one(half)
    assert refused.value.status == 409


def test_a_leftover_old_render_set_does_not_block_the_next_swap(tmp_path, half):
    (tmp_path / ".skyde").mkdir()
    (tmp_path / ".skyde" / "workspace.json").write_text("{}")
    folder = str(tmp_path / ".skyde" / "renders")
    os.makedirs(folder)  # the set of the last render
    os.makedirs(f"{folder}.old/deeper")
    open(f"{folder}.old/deeper/1.png", "wb").close()
    half.stub.page = lambda params: {
        "number": 1,
        "total": 1,
        "png": base64.b64encode(b"one").decode(),
    }
    half.use_workspace(tmp_path)
    half.call("slides/render", {})
    assert os.listdir(folder) == ["1.png"] and not os.path.exists(f"{folder}.old")
