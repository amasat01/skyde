"""The deck calls of the host tests: the slides service reached through the generic route.

Each helper takes the session and the URL of the old route it replaces (host, port and token are
read from it), so a test says what it asks and the helper says how.
"""

import base64
import io
import json

from yarl import URL


def origin(url):
    """The Origin header of a page served at `url`."""
    return {"Origin": f"{url.scheme}://{url.host}:{url.port}"}


async def call(session, old, method, params=None, **kw):
    """POST `slides/<method>` for the open deck (`path` unless given); the Response.

    A refused `/api/open` read (a bad token, say) is returned as it is.
    """
    url = URL(str(old))
    token = url.query.get("token", "")
    opened = await session.get(url.with_path("/api/open").with_query(token=token))
    if not opened.ok:
        return opened
    documents = (await opened.json())["open"]
    params = {"path": documents[0] if documents else None, **(params or {})}
    target = url.with_path(f"/plugins/slides/api/{method}").with_query(token=token)
    headers = {**origin(url), "Content-Type": "application/json", **kw.pop("headers", {})}
    body = io.BytesIO(json.dumps(params).encode())  # a stream: aiohttp warns on a large raw body
    return await session.post(target, data=body, headers=headers, **kw)


async def get_deck(session, old):
    """The deck as the page assembles it: the open document, the deck and its theme keys' theme."""
    url = URL(str(old))
    token = url.query.get("token", "")
    info = await (await session.get(url.with_path("/api/open").with_query(token=token))).json()
    reply = await (await call(session, old, "deck")).json()
    if reply.get("frontmatter", {}).get("template"):
        keys = reply["frontmatter"]
        body = {
            "template": keys["template"],
            "mode": keys.get("template_mode", ""),
            "python": keys.get("template_python", ""),
        }
        reply.update(await (await call(session, old, "theme", body)).json())
    return {**reply, **{k: v for k, v in info.items() if k in ("workspace", "moved") and v}}


async def save_deck(session, old, body=None):
    """Save the open deck: `body` is the old PUT body {text, outputs, version}."""
    return await call(session, old, "save", body)


async def get_comments(session, old):
    """The comments of the open deck."""
    return await call(session, old, "comments")


async def put_comments(session, old, body=None, headers=None):
    """Save the comments of the open deck: `body` is {comments, version}."""
    return await call(session, old, "save_comments", body, headers=headers or {})


async def post_asset(session, old, data=b""):
    """Store `data` as the asset named in the old URL's `name` query."""
    name = URL(str(old)).query.get("name", "")
    params = {"name": name, "bytes": base64.b64encode(data).decode()}
    return await call(session, old, "asset", params)


async def open_deck(session, old, body=None):
    """Open another document: `body` is {path}."""
    url = URL(str(old))
    return await session.post(url, json=body, headers=origin(url))


async def list_decks(session, old):
    """The decks of the deck folder: the Response of `slides/decks`."""
    return await call(session, old, "decks")
