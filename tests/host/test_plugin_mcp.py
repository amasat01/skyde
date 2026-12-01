"""MCP over plugins: tool listing, service and page tools, the bus tools and named errors."""

import re

import aiohttp
import pytest_asyncio
from pluginhelp import plugins_folder
from test_mcp_endpoint import Mcp, call, rpc


@pytest_asyncio.fixture
async def start(hosting, tmp_path):
    """Factory `(edit)` of `(http, Mcp)` over the echo plugin; `edit` changes its manifest."""
    sessions = []

    async def build(edit=None):
        folder = plugins_folder(tmp_path / f"p{len(sessions)}", edit)
        _, first, _, _ = await hosting.start("local", plugins=folder)
        await first.close()  # no editor page until a test connects one
        http = aiohttp.ClientSession()
        sessions.append(http)
        return http, Mcp(hosting.last_host)

    yield build
    for http in sessions:
        await http.close()


@pytest_asyncio.fixture
async def served(start):
    """(http session, `Mcp`) of a host over a copy of the echo plugin."""
    return await start()


async def tool(http, mcp, name, args):
    """The `result` of a tools/call; the reply when it is an error."""
    reply = await rpc(http, mcp, "tools/call", {"name": name, "arguments": args})
    return reply.get("result", reply)


async def test_tools_list_names_plugin_tools_with_the_plugin_id_and_adds_the_bus_tools(served):
    http, mcp = served
    tools = (await rpc(http, mcp, "tools/list"))["result"]["tools"]
    names = [t["name"] for t in tools]
    assert {"echo_say", "echo_peek", "bus_list", "bus_read", "bus_write", "open_view"} <= set(names)
    assert all(re.fullmatch(r"[A-Za-z0-9_-]+", n) for n in names)
    say = next(t for t in tools if t["name"] == "echo_say")
    assert say["inputSchema"]["required"] == ["text"] and "echo/count" in say["description"]


async def test_a_service_tool_call_round_trips_through_the_service_half(served):
    http, mcp = served
    result = await tool(http, mcp, "echo_say", {"text": "ab", "times": 2})
    assert result == {"content": [{"type": "text", "text": "abab"}]}


async def test_schema_errors_of_a_plugin_tool_are_named(served):
    http, mcp = served
    for args, text in (
        ({}, "echo_say: argument text is required"),
        ({"text": 1}, "echo_say: argument text must be of type string"),
        ({"text": "a", "times": 0}, "echo_say: argument times is at least 1"),
        ({"text": "a", "volume": 1}, "echo_say: unknown argument volume"),
    ):
        reply = await rpc(http, mcp, "tools/call", {"name": "echo_say", "arguments": args})
        assert reply["error"]["code"] == -32602 and text in reply["error"]["message"]
    reply = await rpc(http, mcp, "tools/call", {"name": "echo_nope", "arguments": {}})
    assert "unknown tool echo_nope" in reply["error"]["message"]


async def test_a_crashing_service_is_a_tool_failure_and_the_next_call_restarts_it(served):
    http, mcp = served
    result = await tool(http, mcp, "echo_say", {"text": "crash"})
    assert result["isError"] and "exited with code 3" in result["content"][0]["text"]
    assert (await tool(http, mcp, "echo_say", {"text": "x"}))["content"][0]["text"] == "x"


async def test_a_page_tool_goes_to_the_page_with_plugin_tool_and_args(served):
    http, mcp = served
    async with http.ws_connect(f"{mcp.base}/ws?token={mcp.token}") as sock:
        reply, event = await call(http, mcp, sock, "echo_peek", {"key": "k"}, result={"v": 1})
    assert (event["plugin"], event["tool"], event["args"]) == ("echo", "peek", {"key": "k"})
    assert reply["result"] == {"content": [{"type": "text", "text": '{"v": 1}'}]}


async def test_a_page_tool_without_an_open_page_names_the_plugin(served):
    http, mcp = served
    result = await tool(http, mcp, "echo_peek", {})
    assert result["isError"] and "plugin echo" in result["content"][0]["text"]


async def test_bus_write_read_and_list_use_the_agent_namespace(served):
    http, mcp = served
    written = await tool(
        http, mcp, "bus_write", {"topic": "agent/note", "type": "scalar", "value": "hi"}
    )
    assert '"seq": 1' in written["content"][0]["text"]
    read = await tool(http, mcp, "bus_read", {"topic": "agent/note"})
    assert '"value": "hi"' in read["content"][0]["text"]
    listing = await tool(http, mcp, "bus_list", {})
    assert '"topic": "agent/note"' in listing["content"][0]["text"]
    await tool(http, mcp, "echo_say", {"text": "x"})
    read = await tool(http, mcp, "bus_read", {"topic": "echo/count"})  # a service's topic
    assert '"value": 1' in read["content"][0]["text"]


async def test_bus_tool_refusals_are_results_that_name_the_rule(served):
    http, mcp = served
    wrong = await tool(http, mcp, "bus_write", {"topic": "echo/x", "type": "scalar", "value": 1})
    assert (
        wrong["isError"] and "writer 'agent' may not write 'echo/x'" in wrong["content"][0]["text"]
    )
    empty = await tool(http, mcp, "bus_read", {"topic": "agent/none"})
    assert empty["isError"] and "has no message" in empty["content"][0]["text"]
    kind = await tool(http, mcp, "bus_write", {"topic": "agent/a", "type": "blob", "value": 1})
    assert kind["isError"] and "type 'blob' is none of" in kind["content"][0]["text"]
    reply = await rpc(http, mcp, "tools/call", {"name": "bus_read", "arguments": {}})
    assert "bus_read: argument topic is required" in reply["error"]["message"]


def with_peek(**fields):
    """A manifest edit: the page tool `peek` gets `fields` and a `timeout` argument."""

    def edit(manifest):
        peek = manifest["tools"][1]
        peek.update(fields)
        peek["inputSchema"]["properties"]["timeout"] = {"type": "number", "minimum": 0}

    return edit


async def test_a_page_tool_waits_its_manifest_timeout_unless_the_call_names_its_own(start):
    http, mcp = await start(with_peek(timeout=0.2))
    async with http.ws_connect(f"{mcp.base}/ws?token={mcp.token}"):  # a page that never answers
        assert "within 0.2 s" in (await tool(http, mcp, "echo_peek", {}))["content"][0]["text"]
        own = await tool(http, mcp, "echo_peek", {"timeout": 0.3})
    assert own["isError"] and "did not answer echo_peek within 0.3 s" in own["content"][0]["text"]


async def test_a_page_tool_with_outputs_as_its_result_answers_a_status_and_one_block_each(start):
    http, mcp = await start(with_peek(result="outputs"))
    outputs = [{"type": "stream", "content": {"name": "stdout", "text": "hi\n"}}]
    async with http.ws_connect(f"{mcp.base}/ws?token={mcp.token}") as sock:
        reply, _ = await call(
            http, mcp, sock, "echo_peek", {}, result={"status": "ok", "outputs": outputs}
        )
    assert reply["result"]["content"] == [
        {"type": "text", "text": "status: ok"},
        {"type": "text", "text": "hi\n"},
    ]
