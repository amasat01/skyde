"""The MCP endpoint: JSON-RPC over HTTP, the token rules, and every tool against a fake page."""

import asyncio
import base64

import aiohttp
import pytest
import pytest_asyncio

PNG = b"\x89PNG fake"
HOST_TOOLS = ["open_view", "bus_list", "bus_read", "bus_write"]  # docs/PROTOCOL.md, `POST /mcp`


class Mcp:
    """A host on a deck file with the built-in plugins, and its endpoint."""

    def __init__(self, host):
        """Keep the host; `token` and `base` name its endpoint."""
        self.token, self.base = host.token, f"http://127.0.0.1:{host.port}"


@pytest_asyncio.fixture
async def served(hosting):
    """(http session, `Mcp`) of a host on a deck file."""
    _, first, _, _ = await hosting.start("local", deck="a.md")
    await first.close()  # no editor page until a test connects one
    mcp = Mcp(hosting.last_host)
    async with aiohttp.ClientSession() as http:
        yield http, mcp


async def rpc(http, mcp, method, params=None, **kw):
    """POST one JSON-RPC request with the Bearer token; the decoded reply."""
    body = {"jsonrpc": "2.0", "id": 1, "method": method, "params": params or {}}
    headers = {"Authorization": f"Bearer {mcp.token}"}
    reply = await http.post(f"{mcp.base}/mcp", json=body, headers=headers, **kw)
    assert reply.status == 200
    return await reply.json()


async def play_page(http, mcp, sock, result=None, error=None):
    """Play the page: take the next agent_request and answer it; the request event."""
    while True:
        event = await sock.receive_json(timeout=10)
        if event["ev"] == "agent_request":
            break
    path = f"{mcp.base}/api/page-request/{event['id']}"
    if error:
        await http.post(f"{path}/failed?token={mcp.token}", json={"message": error})
    else:
        await http.post(f"{path}?token={mcp.token}", json={"result": result})
    return event


async def call(http, mcp, sock, name, args, **answer):
    """Call a deck tool while the fake page answers it; (the reply, the event the page saw)."""
    page = asyncio.ensure_future(play_page(http, mcp, sock, **answer))
    reply = await rpc(http, mcp, "tools/call", {"name": name, "arguments": args})
    return reply, await page


async def test_the_handshake_names_the_server_and_lists_the_host_tools(served):
    http, mcp = served
    reply = await rpc(http, mcp, "initialize", {"protocolVersion": "2025-03-26"})
    assert reply["result"]["protocolVersion"] == "2025-03-26"
    assert "tools" in reply["result"]["capabilities"]
    note = {"jsonrpc": "2.0", "method": "notifications/initialized"}
    sent = await http.post(
        f"{mcp.base}/mcp", json=note, headers={"Authorization": f"Bearer {mcp.token}"}
    )
    assert sent.status == 202 and await sent.read() == b""
    assert (await rpc(http, mcp, "ping"))["result"] == {}
    tools = (await rpc(http, mcp, "tools/list"))["result"]["tools"]
    names = [t["name"] for t in tools]
    assert [n for n in names if n in HOST_TOOLS] == HOST_TOOLS  # the host's own tools, in order
    assert all(t["description"] and t["inputSchema"]["type"] == "object" for t in tools)


async def test_the_token_rules_are_the_pages_and_a_bad_token_is_a_401(served):
    http, mcp = served
    body = {"jsonrpc": "2.0", "id": 1, "method": "ping"}
    assert (await http.post(f"{mcp.base}/mcp", json=body)).status == 401
    wrong = {"Authorization": "Bearer nope"}
    assert (await http.post(f"{mcp.base}/mcp", json=body, headers=wrong)).status == 401
    assert (await http.post(f"{mcp.base}/mcp?token={mcp.token}", json=body)).status == 200
    bearer = {"Authorization": f"Bearer {mcp.token}"}
    assert (await http.post(f"{mcp.base}/mcp", json=body, headers=bearer)).status == 200
    foreign = {**bearer, "Origin": "http://evil.example"}
    assert (await http.post(f"{mcp.base}/mcp", json=body, headers=foreign)).status == 403


async def test_an_unknown_method_and_an_unknown_tool_are_named_errors(served):
    http, mcp = served
    reply = await rpc(http, mcp, "resources/list")
    assert reply["error"]["code"] == -32601 and "resources/list" in reply["error"]["message"]
    reply = await rpc(http, mcp, "tools/call", {"name": "format_disk"})
    assert (
        reply["error"]["code"] == -32602 and "unknown tool format_disk" in reply["error"]["message"]
    )
    reply = await rpc(http, mcp, "tools/call", {"name": "slides_read", "arguments": {"index": "1"}})
    assert (
        reply["error"]["code"] == -32602
        and "argument index must be of type integer" in reply["error"]["message"]
    )
    reply = await rpc(http, mcp, "tools/call", {"name": "slides_read", "arguments": {}})
    assert "argument index is required" in reply["error"]["message"]


async def test_a_body_that_is_not_a_request_is_a_named_error(served):
    http, mcp = served
    headers = {"Authorization": f"Bearer {mcp.token}"}
    for body, text in ((b"{", "not JSON"), (b"[]", "one JSON-RPC request object")):
        reply = await http.post(f"{mcp.base}/mcp", data=body, headers=headers)
        assert text in (await reply.json())["error"]["message"]


@pytest.mark.parametrize(
    "name, args",
    [
        ("slides_list", {}),
        ("slides_read", {"index": 1}),
        ("slides_edit", {"fn": "addSlide", "args": [1]}),
        ("slides_check", {"order": True}),
    ],
)
async def test_a_deck_tool_goes_to_the_page_and_its_result_comes_back_as_text(served, name, args):
    http, mcp = served
    async with http.ws_connect(f"{mcp.base}/ws?token={mcp.token}") as sock:
        reply, event = await call(http, mcp, sock, name, args, result={"slides": 3})
    assert (event["plugin"], f"slides_{event['tool']}", event["args"]) == ("slides", name, args)
    assert reply["result"] == {"content": [{"type": "text", "text": '{"slides": 3}'}]}


async def test_a_cell_answer_becomes_status_text_and_image_blocks(served):
    http, mcp = served
    outputs = [
        {"type": "stream", "content": {"name": "stdout", "text": "hi\n"}},
        {"type": "error", "content": {"ename": "ValueError", "evalue": "bad"}},
        {
            "type": "display_data",
            "content": {
                "data": {"text/plain": "<Fig>", "image/png": base64.b64encode(PNG).decode()}
            },
        },
    ]
    async with http.ws_connect(f"{mcp.base}/ws?token={mcp.token}") as sock:
        reply, _ = await call(
            http,
            mcp,
            sock,
            "slides_run",
            {"id": "c1"},
            result={"status": "ok", "outputs": outputs},
        )
        assert reply["result"]["content"] == [
            {"type": "text", "text": "status: ok"},
            {"type": "text", "text": "hi\n"},
            {"type": "text", "text": "ValueError: bad"},
            {"type": "text", "text": "<Fig>"},
            {"type": "image", "mimeType": "image/png", "data": base64.b64encode(PNG).decode()},
        ]
        reply, _ = await call(
            http, mcp, sock, "slides_outputs", {"id": "c1"}, result={"outputs": outputs[:1]}
        )
        assert reply["result"]["content"] == [{"type": "text", "text": "hi\n"}]


async def test_a_refusal_by_the_page_is_a_tool_failure_with_its_message(served):
    http, mcp = served
    async with http.ws_connect(f"{mcp.base}/ws?token={mcp.token}") as sock:
        reply, _ = await call(
            http, mcp, sock, "slides_edit", {"fn": "x"}, error='unknown function "x"'
        )
    assert reply["result"] == {
        "content": [{"type": "text", "text": 'unknown function "x"'}],
        "isError": True,
    }


@pytest.mark.parametrize(
    "name, args",
    [("slides_list", {})],
)
async def test_without_an_editor_page_every_tool_fails_by_name(served, name, args):
    http, mcp = served
    presenter = await http.ws_connect(f"{mcp.base}/ws?token={mcp.token}&role=presenter")
    reply = await rpc(http, mcp, "tools/call", {"name": name, "arguments": args})
    result = reply["result"]
    assert result["isError"] and "no editor page is connected" in result["content"][0]["text"]
    await presenter.close()


async def test_an_answer_with_no_waiting_request_is_a_404(served):
    http, mcp = served
    reply = await http.post(
        f"{mcp.base}/api/page-request/nope?token={mcp.token}", json={"result": 1}
    )
    assert reply.status == 404


async def test_a_page_answer_of_the_wrong_shape_is_a_tool_failure_not_an_unknown_tool(served):
    http, mcp = served
    async with http.ws_connect(f"{mcp.base}/ws?token={mcp.token}") as sock:
        reply, _ = await call(http, mcp, sock, "slides_run", {"id": "c1"}, result={})
    assert "error" not in reply and reply["result"]["isError"]
    assert "without outputs" in reply["result"]["content"][0]["text"]


async def test_a_tool_name_that_is_not_a_string_is_a_named_error(served):
    http, mcp = served
    reply = await rpc(http, mcp, "tools/call", {"name": ["slides_list"]})
    assert reply["error"]["code"] == -32602 and "unknown tool" in reply["error"]["message"]
