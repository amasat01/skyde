"""Contract 1.1 on the host.

The generic plugin route, service requests to the host, image results of tools and the command
line a manifest names.
"""

import asyncio
import base64
import hashlib
import json
import os
import stat
import sys

import aiohttp
import pytest_asyncio
from aiohttp import WSMsgType
from hosthelp import post
from pluginhelp import plugins_folder
from test_mcp_endpoint import Mcp, rpc

PNG = b"\x89PNG\r\n\x1a\nfixture"


class Site(Mcp):
    """A host and where it keeps its state: the endpoint (`base`, `token`) and `state` folder."""

    def __init__(self, host, world):
        """Keep the host; the state folder is the world's `.cache/skyde`."""
        super().__init__(host)
        self.host, self.world = host, world
        self.state = world.path(".cache/skyde")


@pytest_asyncio.fixture
async def served(hosting, tmp_path):
    """(http, `Site`, workspace folder) of a host over a new workspace and the echo plugin."""
    world, first, _, folder = await hosting.start(
        "local", workspace=True, plugins=plugins_folder(tmp_path)
    )
    await first.close()  # no editor page until a test connects one
    site = Site(hosting.last_host, world)
    async with aiohttp.ClientSession(headers={"Origin": site.base}) as http:
        yield http, site, folder


@pytest_asyncio.fixture
async def plain(hosting, tmp_path):
    """(http session, `Site`, deck folder) of a host over a plain deck and the echo plugin."""
    world, first, _, _ = await hosting.start(
        "local", deck="decks/a.md", plugins=plugins_folder(tmp_path)
    )
    await first.close()
    world.plant("decks/a.md", "# A\n")
    world.plant("decks/b.md", "# B\n")
    site = Site(hosting.last_host, world)
    async with aiohttp.ClientSession(headers={"Origin": site.base}) as http:
        yield http, site, world.path("decks")


async def test_the_generic_route_answers_a_get_with_a_tail_and_refuses_a_get_without_one(served):
    http, site, _ = served
    reply = await http.get(f"{site.base}/plugins/echo/api/ping/a/b.txt?token={site.token}")
    assert reply.status == 200 and await reply.json() == {"pong": {"path": "a/b.txt"}}
    refused = await http.get(f"{site.base}/plugins/echo/api/ping?a=1&token={site.token}")
    # not served by GET without a tail (USER 2026-11-24: all findings fixed): 405, POST allowed
    assert refused.status == 405 and refused.headers["Allow"] == "POST"


async def test_the_generic_route_passes_a_post_body_as_the_params(served):
    http, site, _ = served
    reply = await http.post(
        f"{site.base}/plugins/echo/api/ping?token={site.token}", json={"n": [1, 2]}
    )
    assert await reply.json() == {"pong": {"n": [1, 2]}}


async def test_a_result_of_bytes_and_type_is_answered_as_that_body(served):
    http, site, _ = served
    reply = await http.get(f"{site.base}/plugins/echo/api/blob/x?token={site.token}")
    assert reply.content_type == "image/png" and await reply.read() == PNG


async def test_the_generic_route_needs_the_token_and_names_a_missing_plugin_or_method(served):
    http, site, _ = served
    assert (await http.get(f"{site.base}/plugins/echo/api/ping/x")).status == 403
    assert (await http.get(f"{site.base}/plugins/nope/api/ping/x?token={site.token}")).status == 404
    refused = await http.post(f"{site.base}/plugins/echo/api/nope?token={site.token}", json={})
    assert refused.status == 502
    assert "plugin echo: unknown method echo/nope" in (await refused.json())["error"]


async def test_a_post_to_the_generic_route_without_an_origin_is_refused(served):
    _, site, _ = served
    async with aiohttp.ClientSession() as bare:
        reply = await bare.post(f"{site.base}/plugins/echo/api/ping?token={site.token}", json={})
        assert reply.status == 403 and await reply.text() == "origin required"


async def test_a_service_writes_a_workspace_file_with_host_write_file(served):
    http, site, folder = served
    first = await http.post(
        f"{site.base}/plugins/echo/api/save?token={site.token}",
        json={"path": "n.txt", "text": "one\n"},
    )
    digest = (await first.json())["hash"]
    assert digest == hashlib.sha256(b"one\n").hexdigest()
    with open(f"{folder}/n.txt", "rb") as f:
        assert f.read() == b"one\n"
    data = base64.b64encode(b"\x00\x01").decode()
    second = await http.post(
        f"{site.base}/plugins/echo/api/save?token={site.token}",
        json={"path": "n.txt", "bytes": data, "base": digest},
    )
    assert second.status == 200
    with open(f"{folder}/n.txt", "rb") as f:
        assert f.read() == b"\x00\x01"


async def test_host_write_file_refuses_a_stale_base_and_a_path_outside_the_workspace(served):
    http, site, folder = served
    stale = await http.post(
        f"{site.base}/plugins/echo/api/save?token={site.token}",
        json={"path": "n.txt", "text": "x", "base": "0" * 64},
    )
    assert stale.status == 502 and "changed on disk" in await stale.text()
    outside = await http.post(
        f"{site.base}/plugins/echo/api/save?token={site.token}",
        json={"path": "../x.txt", "text": "x"},
    )
    assert outside.status == 502 and "outside the workspace folder" in await outside.text()


async def test_a_service_asks_the_page_with_host_page_request_and_gets_its_answer(served):
    http, site, _ = served
    async with http.ws_connect(f"{site.base}/ws?token={site.token}") as page:
        asked = asyncio.ensure_future(
            http.post(
                f"{site.base}/plugins/echo/api/ask?token={site.token}",
                json={"kind": "draw", "params": {"n": 3}},
            )
        )
        while True:
            message = await page.receive(timeout=10)
            if message.type == WSMsgType.TEXT and json.loads(message.data)["ev"] == "page_request":
                event = json.loads(message.data)
                break
        assert (event["plugin"], event["kind"], event["params"]) == ("echo", "draw", {"n": 3})
        answer = await http.post(
            f"{site.base}/api/page-request/{event['id']}?token={site.token}",
            json={"result": {"drawn": 3}},
        )
        assert answer.status == 200
        assert await (await asked).json() == {"drawn": 3}


async def test_host_page_request_names_the_missing_page(served):
    http, site, _ = served
    reply = await http.post(
        f"{site.base}/plugins/echo/api/ask?token={site.token}", json={"kind": "draw", "params": {}}
    )
    assert reply.status == 502 and "no editor page is connected" in await reply.text()


async def test_a_service_tool_result_of_an_image_becomes_mcp_image_content(served):
    http, site, _ = served
    reply = await rpc(http, site, "tools/call", {"name": "echo_say", "arguments": {"text": "snap"}})
    (block,) = reply["result"]["content"]
    assert block == {
        "type": "image",
        "mimeType": "image/png",
        "data": base64.b64encode(PNG).decode(),
    }


async def test_a_service_is_told_the_workspace_folder_at_its_handshake(served):
    http, site, folder = served
    reply = await http.post(f"{site.base}/plugins/echo/api/handshake?token={site.token}", json={})
    assert (await reply.json())["workspace"] == folder


async def test_opening_another_workspace_restarts_the_services_in_it(served):
    http, site, folder = served
    await http.post(
        f"{site.base}/plugins/echo/api/handshake?token={site.token}", json={}
    )  # starts the service
    other = os.path.realpath(site.world.path("other"))
    status, _ = await post(site.host, "/api/workspace", path=other)  # makes it the open one
    assert status == 200
    reply = await http.post(f"{site.base}/plugins/echo/api/handshake?token={site.token}", json={})
    assert (await reply.json())["workspace"] == other


async def test_a_refusal_with_a_status_is_answered_with_that_status(served):
    http, site, _ = served
    reply = await http.post(
        f"{site.base}/plugins/echo/api/refuse?token={site.token}",
        json={"message": "stale", "status": 409},
    )
    assert reply.status == 409 and "stale" in (await reply.json())["error"]


async def test_a_refusal_without_a_status_is_a_502(served):
    http, site, _ = served
    reply = await http.post(
        f"{site.base}/plugins/echo/api/refuse?token={site.token}", json={"message": "plain"}
    )
    assert reply.status == 502 and "plain" in (await reply.json())["error"]


async def test_a_refusal_is_answered_as_json_with_an_error_member(served):
    http, site, _ = served
    reply = await http.post(
        f"{site.base}/plugins/echo/api/refuse?token={site.token}",
        json={"message": "stale", "status": 409},
    )
    assert reply.content_type == "application/json"
    assert await reply.json() == {"error": "plugin echo: stale"}


async def test_open_names_the_open_documents_the_workspace_and_where_a_deck_moved(served):
    http, site, _ = served
    answer = await (await http.get(f"{site.base}/api/open?token={site.token}")).json()
    assert answer["open"] == ["talk.md"] and "kernel_cwd" in answer["workspace"]
    assert answer["moved"] is None


async def test_open_of_a_plain_deck_names_it_relative_to_its_folder(plain):
    http, site, _ = plain
    answer = await (await http.get(f"{site.base}/api/open?token={site.token}")).json()
    assert answer == {"open": ["a.md"], "workspace": None, "moved": None}


async def test_the_generic_plugin_route_needs_the_token_and_this_page_as_origin(plain):
    http, site, _ = plain
    call = f"{site.base}/plugins/echo/api/ping"
    assert (await http.post(f"{call}?token=bad", json={})).status == 403
    odd = await http.post(
        f"{call}?token={site.token}", json={}, headers={"Origin": "http://evil.example"}
    )
    assert odd.status == 403
    assert (await http.post(f"{call}?token={site.token}", json={})).status == 200


async def test_a_service_writes_a_file_of_a_plain_deck_folder_under_the_same_guard(plain):
    http, site, folder = plain
    written = await http.post(
        f"{site.base}/plugins/echo/api/save?token={site.token}",
        json={"path": "c.md", "text": "# C\n"},
    )
    assert written.status == 200 and (folder / "c.md").read_text() == "# C\n"
    stale = await http.post(
        f"{site.base}/plugins/echo/api/save?token={site.token}",
        json={"path": "c.md", "text": "x", "base": "0" * 64},
    )
    outside = await http.post(
        f"{site.base}/plugins/echo/api/save?token={site.token}",
        json={"path": "../x.md", "text": "x"},
    )
    assert stale.status == outside.status == 502
    assert "changed on disk" in (await stale.json())["error"]
    assert "outside the workspace folder" in (await outside.json())["error"]


async def test_a_route_with_a_tail_passes_it_as_path_beside_the_query(served):
    http, site, _ = served
    reply = await http.get(f"{site.base}/plugins/echo/api/ping/ab/c.css?x=1&token={site.token}")
    assert await reply.json() == {"pong": {"x": "1", "path": "ab/c.css"}}
    assert (
        await http.get(f"{site.base}/plugins/echo/api/ping/ab/c.css")
    ).status == 403  # the token


async def test_a_local_service_is_told_its_own_state_folder_under_the_app_state(served):
    http, site, folder = served
    reply = await http.post(f"{site.base}/plugins/echo/api/handshake?token={site.token}", json={})
    state = site.state / "plugins" / "echo"
    assert (await reply.json())["state"] == str(state)


async def host_request(http, site, method, params):
    """The answer of the host to a `host/...` request sent by the echo service."""
    reply = await http.post(
        f"{site.base}/plugins/echo/api/host?token={site.token}",
        json={"method": method, "params": params},
    )
    return reply.status, await reply.json()


def trust_params(template_root):
    """A `host/trust_*` request for the deck `d.md` of the workspace and a template folder."""
    return {"deck": "d.md", "template": "tpl", "python": sys.executable, "root": template_root}


async def test_the_host_keeps_a_trust_per_deck_template_python_and_folder_hash_in_a_0600_file(
    served, tmp_path
):
    http, site, folder = served
    root = tmp_path / "tpl"
    root.mkdir()
    (root / "conf.py").write_text("x = 1\n")
    params = trust_params(str(root))
    assert await host_request(http, site, "host/trust_check", params) == (200, {"trusted": False})
    assert await host_request(http, site, "host/trust_grant", params) == (200, {})
    assert await host_request(http, site, "host/trust_check", params) == (200, {"trusted": True})
    other = {**params, "template": "other"}
    assert (await host_request(http, site, "host/trust_check", other))[1] == {"trusted": False}
    store = site.state / "trust.json"
    assert stat.S_IMODE(store.stat().st_mode) == 0o600
    assert os.path.realpath(os.path.join(folder, "d.md")) in store.read_text()


async def test_a_change_in_the_template_folder_asks_again_but_a_skipped_folder_does_not(
    served, tmp_path
):
    http, site, folder = served
    root = tmp_path / "tpl"
    (root / "_ext").mkdir(parents=True)
    (root / "conf.py").write_text("x = 1\n")
    (root / "_ext" / "helper.py").write_text("X = 1\n")  # code conf.py may import
    params = trust_params(str(root))
    await host_request(http, site, "host/trust_grant", params)
    (root / "node_modules").mkdir()
    (root / "node_modules" / "p.js").write_text("1")
    assert (await host_request(http, site, "host/trust_check", params))[1] == {"trusted": True}
    (root / "_ext" / "helper.py").write_text("X = 2\n")
    assert (await host_request(http, site, "host/trust_check", params))[1] == {"trusted": False}


async def test_a_template_with_no_folder_is_trusted_by_its_value_alone(served):
    http, site, folder = served
    params = {**trust_params(""), "template": "https://docs.example.test/"}
    await host_request(http, site, "host/trust_grant", params)
    assert (await host_request(http, site, "host/trust_check", params))[1] == {"trusted": True}


async def test_the_host_lists_the_interpreters_it_allows(served):
    http, site, _ = served
    status, answer = await host_request(http, site, "host/pythons", {})
    assert status == 200 and sys.executable in answer["pythons"]


async def test_a_service_reads_the_private_hosts_the_user_allowed_which_only_the_route_writes(
    served,
):
    http, site, _ = served
    assert await host_request(http, site, "host/private_sites", {}) == (200, {"hosts": []})
    # the service has no request that grants; the user's answer arrives by the guarded route
    assert (await host_request(http, site, "host/private_sites_grant", {}))[0] != 200
    async with aiohttp.ClientSession() as bare:  # no Origin header
        refused = await bare.post(
            f"{site.base}/api/private-sites?token={site.token}", json={"host": "nas.example"}
        )
    assert refused.status == 403
    granted = await http.post(
        f"{site.base}/api/private-sites?token={site.token}", json={"host": "NAS.example"}
    )
    assert (granted.status, await granted.json()) == (200, {"ok": True})
    assert await host_request(http, site, "host/private_sites", {}) == (
        200,
        {"hosts": ["nas.example"]},
    )
    store = site.state / "private_sites.json"
    assert stat.S_IMODE(store.stat().st_mode) == 0o600


async def test_a_service_answer_reaches_the_page_with_its_keys_in_the_services_order(served):
    http, site, _ = served
    # a theme's layouts are listed in the order the theme names them: the host must not sort
    reply = await http.post(
        f"{site.base}/plugins/echo/api/ping?token={site.token}", json={"zeta": 1, "alpha": 2}
    )
    answer = json.loads(await reply.text())
    assert list(answer["pong"]) == ["zeta", "alpha"]


async def test_a_local_python_listing_extends_the_interpreters_a_deck_may_name(served):
    http, site, _ = served
    env = site.world.path("envs/talk")
    os.makedirs(f"{env}/bin")
    os.symlink(sys.executable, f"{env}/bin/python")
    os.makedirs(site.world.path(".venvs"), exist_ok=True)
    os.symlink(env, site.world.path(".venvs/talk"))
    page = await site.host.socket(role="editor")
    await page.op(op="list_pythons", target={"kind": "local", "host": ""})
    listed = {item["path"] for item in (await page.wait("pythons", timeout=60))["items"]}
    assert listed  # the planted environment at least
    _, answer = await host_request(http, site, "host/pythons", {})
    assert listed <= set(answer["pythons"]) and answer["pythons"] == sorted(answer["pythons"])
    await page.close()


async def test_the_host_lists_a_tree_with_its_one_skip_list_and_the_callers_extra_folders(
    served, tmp_path
):
    http, site, _ = served
    for rel in ("a.py", "src/b.py", "node_modules/x.js", "_build/y.html", ".git/HEAD"):
        (tmp_path / "t" / rel).parent.mkdir(parents=True, exist_ok=True)
        (tmp_path / "t" / rel).write_text("1")
    _, plain = await host_request(http, site, "host/tree_files", {"root": str(tmp_path / "t")})
    assert sorted(plain["files"]) == ["_build/y.html", "a.py", "src/b.py"]
    _, extra = await host_request(
        http, site, "host/tree_files", {"root": str(tmp_path / "t"), "skip": ["_build"]}
    )
    assert sorted(extra["files"]) == ["a.py", "src/b.py"]


async def ask_host(http, site, method, params):
    """A host request made by the echo service (`echo/host`); (status, answer)."""
    reply = await http.post(
        f"{site.base}/plugins/echo/api/host?token={site.token}",
        json={"method": method, "params": params},
    )
    return reply.status, await reply.json()


async def test_host_run_local_runs_the_default_interpreter_in_the_folder_with_the_env(served):
    http, site, folder = served
    script = "import os, sys; print(os.getcwd()); print(os.environ['MARK']); sys.exit(3)"
    status, ran = await ask_host(
        http,
        site,
        "host/run_local",
        {
            "python": "",
            "args": ["-c", script],
            "cwd": folder,
            "timeout": 30,
            "env": {"MARK": "x y"},
        },
    )
    assert status == 200, ran
    assert ran["code"] == 3
    assert ran["stdout"].splitlines() == [os.path.realpath(folder), "x y"]


async def test_host_run_local_refuses_an_unlisted_interpreter_and_a_bad_variable_name(served):
    # the echo service ends on a host refusal, so the refusal is read in the error it reports
    http, site, folder = served
    asks = [
        (
            {"python": "/bin/sh", "args": ["-c", "true"], "cwd": folder},
            "/bin/sh is not an interpreter the app lists",
        ),
        (
            {"python": "", "args": ["-c", "pass"], "cwd": folder, "env": {"A;B": "1"}},
            '"A;B" is not an environment variable name',
        ),
    ]
    for params, refusal in asks:
        _, answer = await ask_host(http, site, "host/run_local", params)
        assert refusal in answer["error"], answer
