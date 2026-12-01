"""Helpers shared by the host tests.

They are the one polling wait, a session rig's home folder and a tiny PNG.
"""

import asyncio
import itertools
import json
import os
import struct
import zlib

import aiohttp


async def until(pred, t=8):
    """Poll `pred` until it returns something truthy and return that; fail after `t` seconds."""
    end = asyncio.get_running_loop().time() + t
    while not (value := pred()):
        assert asyncio.get_running_loop().time() < end, "timeout"
        await asyncio.sleep(0.02)
    return value


def home_of(rig, kind):
    """The real path of the host home a `make(kind)` rig works in."""
    return os.path.realpath(rig.server.home if kind == "ssh" else rig.s.factory({}, None).home)


def png_bytes(w=1, h=1):
    """A valid `w` x `h` PNG of solid red."""

    def chunk(kind, data):
        return (
            struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))
        )

    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0))
        + chunk(b"IDAT", zlib.compress(b"".join(b"\x00" + b"\xff\x00\x00" * w for _ in range(h))))
        + chunk(b"IEND", b"")
    )


def started(cell):
    """Predicate for `Rig.until`.

    It is true once the cell has printed output, so its code is running (the code prints first).
    """
    return lambda events: any(e["ev"] == "output" and e["cell"] == cell for e in events)


async def silent(page, ev, seconds):
    """Assert that no `ev` event reaches `page` within `seconds`."""
    try:
        await page.wait(ev, timeout=seconds)
    except AssertionError as refusal:
        assert str(refusal).startswith(f"no {ev}"), refusal
    else:
        raise AssertionError(f"a {ev} event arrived")


def put(path, data):
    """Write `data` (text or bytes) to `path` atomically, creating its folder.

    A temporary file renamed into place, so a watch polling meanwhile never reads a half-written
    (e.g. still empty) file.
    """
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path + ".put-tmp", "wb") as f:
        f.write(data if isinstance(data, bytes) else data.encode())
    os.replace(path + ".put-tmp", path)


def read(path):
    """The bytes of `path`."""
    with open(path, "rb") as f:
        return f.read()


def files_under(folder):
    """Relative paths of every file under `folder`."""
    return sorted(
        os.path.relpath(os.path.join(d, n), folder)
        for d, _, names in os.walk(folder)
        for n in names
    )


_cells = itertools.count(1)


async def run(page, code):
    """Execute `code` as a new cell on `page`'s host; return `(outputs, done)` of that cell."""
    cell = f"c{next(_cells)}"
    await page.op(op="execute", cell=cell, code=code)
    done = await page.wait("done", cell=cell, timeout=40)
    return [e for e in page.events if e["ev"] == "output" and e["cell"] == cell], done


async def connect(page, target):
    """Connect `target`; return the `state` event of its idle kernel.

    The wait starts at the connect's own first `state` (`connecting`), so an idle state left from
    an earlier connection is never taken for the new one.
    """
    await page.op(op="connect", target=target)
    await page.wait("state", conn="connecting")
    return await page.wait("state", conn="connected", kernel="idle", timeout=40)


async def see(page, needle, timeout=20):
    """Wait until the terminal output the page received contains `needle`."""
    while needle not in "".join(e["data"] for e in page.events if e["ev"] == "term_output"):
        await page.wait("term_output", timeout=timeout)


async def text(page, code):
    """The plain-text result of `code` run as a cell; the cell must end ok."""
    out, done = await run(page, code)
    assert done["status"] == "ok", out
    return out[-1]["content"]["data"]["text/plain"]


async def post(host, route, **body):
    """POST `body` to `route` of `host` as its page would, with the token and the Origin.

    Returns `(status, reply)`: the reply parsed as JSON, or its text when it is not JSON (the host
    explains a refusal in plain text).
    """
    origin = f"http://127.0.0.1:{host.port}"
    async with aiohttp.ClientSession() as http:
        reply = await http.post(
            f"{origin}{route}?token={host.token}", json=body, headers={"Origin": origin}
        )
        text = await reply.text()
    try:
        return reply.status, json.loads(text)
    except ValueError:
        return reply.status, text


async def fetch(host, route):
    """GET `route` of `host` as its page would, with the token; returns `(status, body bytes)`."""
    origin = f"http://127.0.0.1:{host.port}"
    sep = "&" if "?" in route else "?"
    async with aiohttp.ClientSession() as http:
        reply = await http.get(f"{origin}{route}{sep}token={host.token}")
        return reply.status, await reply.read()
