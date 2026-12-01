"""The page socket's service ops: a call answers with a `service_result` for the asking page only.

The bus ops of the socket are tested in test_bus.py.
"""

import pytest_asyncio
from pluginhelp import plugins_folder


@pytest_asyncio.fixture
async def pages(hosting, tmp_path):
    """Two editor pages on a host that has the echo plugin."""
    _, page, _, _ = await hosting.start("local", plugins=plugins_folder(tmp_path))
    return page, await hosting.last_host.socket(role="editor")


async def test_service_call_answers_with_a_service_result_event(pages):
    page, _ = pages
    await page.op(op="service_call", id="r1", method="echo/ping", params={"n": 1})
    assert await page.wait("service_result", id="r1") == {
        "ev": "service_result",
        "id": "r1",
        "result": {"pong": {"n": 1}},
    }
    await page.op(op="service_call", id="r2", method="echo/nope", params={})
    assert "unknown method echo/nope" in (await page.wait("service_result", id="r2"))["error"]
    await page.op(op="service_call", id="r3", method="nope/x", params={})
    refusal = await page.wait("service_result", id="r3")
    assert "plugin 'nope' has no service half" in refusal["error"]


async def test_a_service_result_reaches_only_the_page_that_asked(pages):
    page, other = pages
    await page.op(op="service_call", id="r1", method="echo/ping", params={})
    await page.wait("service_result", id="r1")
    await other.op(op="service_call", id="r2", method="echo/ping", params={})
    await other.wait("service_result", id="r2")
    assert [e["id"] for e in page.events if e["ev"] == "service_result"] == ["r1"]
    assert [e["id"] for e in other.events if e["ev"] == "service_result"] == ["r2"]
