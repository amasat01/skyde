"""A host process on a folder of a planted world, for service tests that go through its routes.

The tests of the slides service's HTTP calls reach it the way a page does: over the host's port
with the token, behind the host's guards. Nothing here imports the host's code.
"""

import contextlib
import pathlib

import aiohttp
import yarl

from tests.harness.hostproc import HostProcess
from tests.harness.world import World


class Base(str):
    """The host's base URL (`http://127.0.0.1:<port>`) that also knows its token."""

    token: str

    def make_url(self, path):
        """The URL of `path` on the host, as a `yarl.URL` (so a query can be added)."""
        return yarl.URL(str(self) + path)


@contextlib.asynccontextmanager
async def serving(tmp_path, prepare=None, deck="talk.md", workspace=False):
    """Run a host in a new world under `tmp_path`; yield (http session, base URL, folder).

    `folder` is the world's `deck` folder; `prepare(folder)` fills it before the host starts. The
    host opens `folder/deck` (a deck of that name must then exist), no deck when `deck` is None,
    or, with `workspace`, a new workspace made in `folder/talk` through the host's own route.
    """
    with World(pathlib.Path(tmp_path)) as world:
        folder = world.path("deck")
        folder.mkdir()
        if prepare:
            prepare(folder)
        async with HostProcess(
            world, str(folder / deck) if deck and not workspace else None
        ) as host:
            base = Base(f"http://127.0.0.1:{host.port}")
            base.token = host.token
            async with aiohttp.ClientSession() as http:
                if workspace:
                    folder = folder / "talk"
                    reply = await http.post(
                        f"{base}/api/workspace?token={base.token}",
                        json={"path": str(folder)},
                        headers={"Origin": str(base)},
                    )
                    assert reply.status == 200, await reply.text()
                yield http, base, folder
