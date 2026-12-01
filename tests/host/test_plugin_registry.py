"""The plugin registry through a host: manifest checks by name, skipped plugins, `GET /api/plugins`.

Each refusal starts a host over a plugins folder holding an edited copy of the echo plugin and
reads the skipped entry the host lists.
"""

import aiohttp
import pytest
import pytest_asyncio
from hosthelp import post
from pluginhelp import ECHO, plugins_folder


class Listing:
    """Starts hosts over plugins folders and reads what they list at `/api/plugins`."""

    def __init__(self, hosting, tmp_path):
        """Keep the hosting fixture and a folder per started host."""
        self.hosting, self.tmp_path, self.count = hosting, tmp_path, 0

    async def of(self, folder):
        """`/api/plugins` of a host over the plugins `folder`."""
        await self.hosting.start("local", plugins=folder, deck=False)
        host = self.hosting.last_host
        async with aiohttp.ClientSession() as http:
            route = f"http://127.0.0.1:{host.port}/api/plugins"
            assert (await http.get(route)).status == 403  # the token is required
            return await (await http.get(f"{route}?token={host.token}")).json()

    async def refusal(self, edit, name="echo"):
        """The one skipped entry's error of a registry whose echo manifest `edit` changed."""
        self.count += 1
        folder = plugins_folder(self.tmp_path / f"p{self.count}", edit, name)
        body = await self.of(folder)
        assert body["plugins"] == []
        (skipped,) = body["skipped"]
        return skipped["error"]


@pytest_asyncio.fixture
async def listing(hosting, tmp_path):
    """A `Listing`."""
    return Listing(hosting, tmp_path)


async def test_the_echo_fixture_loads_without_a_skip(listing):
    body = await listing.of(str(ECHO.parent))
    assert [m["id"] for m in body["plugins"]] == ["boom", "echo"] and body["skipped"] == []
    assert {m["id"]: m for m in body["plugins"]}["echo"]["service"]["placement"] == "local"


async def test_a_missing_plugins_folder_holds_no_plugin(listing, tmp_path):
    body = await listing.of(str(tmp_path / "nothing"))
    assert body["plugins"] == [] and body["skipped"] == []


@pytest.mark.parametrize("bad", ["Echo", "e", "has_underscore", "1abc", "x" * 17, 7])
async def test_a_bad_id_is_refused_by_name(listing, bad):
    error = await listing.refusal(lambda m: m.update(id=bad))
    assert "plugin echo" in error and "`id` must match" in error


async def test_an_id_that_differs_from_its_folder_is_refused(listing):
    assert "must equal the folder name" in await listing.refusal(lambda m: m.update(id="other"))


@pytest.mark.parametrize("bad", [2, 0, "1", True, None])
async def test_a_contract_other_than_one_is_refused_by_name(listing, bad):
    assert "`contract` must be 1" in await listing.refusal(lambda m: m.update(contract=bad))


async def test_a_missing_name_is_refused(listing):
    assert "`name` must be a non-empty string" in await listing.refusal(lambda m: m.pop("name"))


async def test_a_command_id_outside_the_plugin_is_refused(listing):
    edit = lambda m: m.update(commands=[{"id": "other.say", "label": "S"}])  # noqa: E731
    assert "must be echo.<name>" in await listing.refusal(edit)


async def test_an_entry_missing_a_required_member_or_with_an_unknown_one_is_refused(listing):
    missing = await listing.refusal(lambda m: m.update(views=[{"id": "v", "files": []}]))
    assert "views[0]: `label` is required" in missing
    unknown = await listing.refusal(
        lambda m: m.update(panes=[{"id": "p", "label": "P", "colour": 1}])
    )
    assert "unknown member `colour`" in unknown


async def test_a_service_tool_without_a_service_is_refused(listing):
    assert "service tool but there is no `service`" in await listing.refusal(
        lambda m: m.pop("service")
    )


async def test_a_bad_placement_a_bad_half_and_a_bad_tool_name_are_refused(listing):
    bad_service = await listing.refusal(
        lambda m: m.update(service={"placement": "moon", "command": ["python"]})
    )
    assert "`service` is" in bad_service
    assert "`half` must be one of" in await listing.refusal(
        lambda m: m["tools"][0].update(half="both")
    )
    assert "tool name 'bad name'" in await listing.refusal(
        lambda m: m["tools"][0].update(name="bad name")
    )


async def test_a_ribbon_control_must_name_a_defined_command(listing):
    ribbon = [
        {
            "tab": "T",
            "groups": [{"label": "G", "controls": [{"command": "echo.no", "kind": "button"}]}],
        }
    ]
    error = await listing.refusal(lambda m: m.update(ribbon=ribbon))
    assert "which `commands` does not define" in error


async def test_a_manifest_that_is_not_json_is_skipped_and_the_others_still_load(listing, tmp_path):
    folder = plugins_folder(tmp_path)
    broken = tmp_path / "plugins" / "broken"
    broken.mkdir()
    (broken / "manifest.json").write_text("{not json")
    body = await listing.of(folder)
    assert [m["id"] for m in body["plugins"]] == ["echo"]
    assert body["skipped"][0]["folder"] == "broken"
    assert "manifest.json cannot be read" in body["skipped"][0]["error"]


async def test_get_api_plugins_lists_manifests_and_skipped_folders(listing, tmp_path):
    folder = plugins_folder(tmp_path)
    (tmp_path / "plugins" / "broken").mkdir()
    (tmp_path / "plugins" / "broken" / "manifest.json").write_text("[]")
    body = await listing.of(folder)
    assert [m["id"] for m in body["plugins"]] == ["echo"]
    assert body["plugins"][0]["page"] is True
    assert body["skipped"][0]["folder"] == "broken" and "JSON object" in body["skipped"][0]["error"]


@pytest.mark.parametrize(
    ("change", "message"),
    [
        (lambda m: m.update(quickAccess=[{"label": "x"}]), "unknown member `label`"),
        (lambda m: m.update(quickAccess=[{}]), "names a `command` or a `slot`, not neither"),
        (
            lambda m: m.update(quickAccess=[{"command": "echo.say", "slot": "s"}]),
            "names a `command` or a `slot`, not both",
        ),
        (
            lambda m: m.update(quickAccess=[{"command": "echo.no"}]),
            "names command 'echo.no', which `commands` does not define",
        ),
        (lambda m: m.update(panels=[{"id": "Bad id", "label": "L"}]), "panels[0]: id"),
        (lambda m: m["panels"][0].pop("label"), "panels[0]: `label` is required"),
        (lambda m: m.update(backstage=[{"id": "p"}]), "backstage[0]: `label` is required"),
        (
            lambda m: m.update(windows=[{"id": "w", "view": "none"}]),
            "windows[0] names view 'none', which `views` does not define",
        ),
        (
            lambda m: m["ribbon"][0]["groups"][0]["controls"].append({"kind": "slot"}),
            "a `slot` control names its `slot`",
        ),
        (lambda m: m["ribbon"][0].pop("tab"), "names a `tab` or an `into`, not neither"),
        (lambda m: m["ribbon"][0].update(into="code"), "names a `tab` or an `into`, not both"),
        (
            lambda m: m.update(ribbon=[{"into": "home", "groups": []}]),
            "ribbon[0]: `into` is one of ('code', 'view')",
        ),
        (
            lambda m: m["ribbon"][0].update(before="home"),
            "ribbon[0]: `before` is one of ('code', 'view')",
        ),
        (
            lambda m: m.update(ribbon=[{"into": "code", "before": "view", "groups": []}]),
            "ribbon[0]: `before` places a `tab`, not an `into`",
        ),
        (
            lambda m: m["commands"][0].update(haspopup="true"),
            "commands[0]: `haspopup` is one of ('menu', 'dialog')",
        ),
        (
            lambda m: m["ribbon"][0]["groups"][0].update(when=1),
            "ribbon groups are {label, controls: [...], when?}",
        ),
        (
            lambda m: m["ribbon"][0]["groups"][0].update(colour="red"),
            "ribbon groups are {label, controls: [...], when?}",
        ),
        (lambda m: m["commands"][0].update(title=1), "`title` must be a str"),
        (lambda m: m["files"][0].update(sidecars="x"), "`sidecars` must be a list"),
        (lambda m: m["files"][0].update(sidecars=[1]), "`sidecars` must be a list of strings"),
        (lambda m: m["views"][0].update(home="yes"), "`home` must be a bool"),
        (
            lambda m: m["files"][0].update(claim="sometimes"),
            "files[0]: `claim` is one of ('automatic', 'explicit')",
        ),
        (
            lambda m: m.update(styles="a.css"),
            "`styles` is a list of paths of `.css` files inside `page/`",
        ),
        (
            lambda m: m.update(styles=["../a.css"]),
            "`styles` is a list of paths of `.css` files inside `page/`",
        ),
        (
            lambda m: m.update(styles=["/a.css"]),
            "`styles` is a list of paths of `.css` files inside `page/`",
        ),
        (
            lambda m: m.update(styles=["a.js"]),
            "`styles` is a list of paths of `.css` files inside `page/`",
        ),
        (
            lambda m: m.update(styles=[1]),
            "`styles` is a list of paths of `.css` files inside `page/`",
        ),
        (
            lambda m: m["views"].extend([{"id": "a", "label": "A", "files": [], "home": True}] * 2),
            "views[3] is a second `home` view",
        ),
    ],
)
async def test_a_manifest_1_1_member_that_does_not_fit_is_refused_by_name(listing, change, message):
    assert message in await listing.refusal(change)


async def test_a_plugin_without_page_index_js_is_listed_as_having_no_page(listing, tmp_path):
    folder = plugins_folder(tmp_path)
    (tmp_path / "plugins" / "echo" / "page" / "index.js").unlink()
    body = await listing.of(folder)
    assert [(m["id"], m["page"]) for m in body["plugins"]] == [("echo", False)]


async def test_a_plugins_stylesheets_are_served_from_its_page_folder(hosting):
    await hosting.start("local", plugins=str(ECHO.parent), deck=False)
    host = hosting.last_host
    async with aiohttp.ClientSession() as http:
        reply = await http.get(f"http://127.0.0.1:{host.port}/plugins/echo/page/echo.css")
        body = await reply.read()  # inside the session: its close ends a body still arriving
    assert reply.status == 200 and body == (ECHO / "page" / "echo.css").read_bytes()


async def test_the_owner_of_a_file_is_the_plugin_whose_glob_matches_its_name(hosting):
    world, _, _, _ = await hosting.start("local", plugins=str(ECHO.parent), deck="talk.md")
    world.plant("sub/a.echo", "x")
    world.plant("script.py", "1\n")
    host = hosting.last_host
    owned = await fetch_open(host, "sub/a.echo", "echo.echo")
    assert owned == 200
    assert await fetch_open(host, "script.py", "echo.echo") == 409  # no plugin's glob matches


async def fetch_open(host, path, kind):
    """The status of opening `path` as `kind` through POST /api/open."""
    status, _ = await post(host, "/api/open", path=path, **{"as": kind})
    return status


async def test_service_timeouts_are_a_map_of_method_to_positive_seconds(listing):
    def with_timeouts(value):
        return lambda m: m["service"].update(timeouts=value)

    for bad in ({"echo/slow": 0}, ["echo/slow"], {"echo/slow": "9"}):
        assert "`service.timeouts`" in await listing.refusal(with_timeouts(bad))


async def test_a_page_tool_names_its_result_kind_and_its_wait_in_positive_seconds(
    listing, tmp_path
):
    def peek_with(**fields):
        return lambda m: m["tools"][1].update(fields)

    assert "`result` must be one of" in await listing.refusal(peek_with(result="text"))
    for wait in (0, -1, True):
        assert "`timeout` is positive seconds" in await listing.refusal(peek_with(timeout=wait))
    ok = plugins_folder(tmp_path / "ok", peek_with(result="outputs", timeout=0.5))
    assert (await listing.of(ok))["skipped"] == []
