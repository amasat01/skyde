"""The bus through the page socket: namespaces, types, sequence numbers and reader modes."""

import asyncio
import base64
import json
import re
import struct

import pytest
import pytest_asyncio
from hosthelp import silent
from pluginhelp import plugins_folder


@pytest_asyncio.fixture
async def page(hosting, tmp_path):
    """An editor page on a host that has the echo plugin, which may write `echo/*` topics."""
    _, page, _, _ = await hosting.start("local", plugins=plugins_folder(tmp_path))
    return page


def f32(*numbers):
    """The `{dtype, shape, data}` form of little-endian float32 `numbers`."""
    raw = struct.pack(f"<{len(numbers)}f", *numbers)
    return {"dtype": "f32", "shape": [len(numbers)], "data": base64.b64encode(raw).decode()}


async def declare(page, topic, kind, plugin="echo"):
    """Declare `topic` as `kind` for `plugin`."""
    await page.op(op="bus_declare", plugin=plugin, topic=topic, type=kind)


async def publish(page, topic, value, plugin="echo"):
    """Publish `value` on `topic` as `plugin`."""
    await page.op(op="bus_publish", plugin=plugin, topic=topic, value=value)


async def refused(page, op, message):
    """The host answers the next failing `op` with an `error` whose `msg` contains `message`."""
    assert message in (await page.wait("error", op=op))["msg"]


def split_frame(data):
    """`(header text, header dict, raw bytes)` of a binary bus frame."""
    (length,) = struct.unpack("<I", data[:4])
    text = data[4 : 4 + length].decode()
    return text, json.loads(text), data[4 + length :]


async def next_frame(page, count=1, timeout=10):
    """Wait until the page holds `count` binary frames and return them all."""
    loop = asyncio.get_running_loop()
    end = loop.time() + timeout
    while len(page.frames) < count:
        assert loop.time() < end, f"{len(page.frames)} frames of {count}"
        try:
            await page.wait("nothing-ever", timeout=0.2)
        except AssertionError:
            pass
    return page.frames


async def test_only_the_writer_named_by_the_first_segment_may_write(page):
    await declare(page, "other/level", "scalar")
    await refused(page, "bus_declare", "writer 'echo' may not write 'other/level'")
    await publish(page, "echo/level", 1, plugin="nope")
    await refused(page, "bus_publish", "unknown plugin 'nope'")


@pytest.mark.parametrize("name", ["level", "Echo/level", "echo/", "echo/a b", "echo_x/level"])
async def test_a_malformed_topic_name_is_refused(page, name):
    await declare(page, name, "scalar")
    await refused(page, "bus_declare", "names are <writer>/<name>")


async def test_a_topic_type_is_fixed_by_its_declare_and_values_must_fit_it(page):
    await declare(page, "echo/level", "scalar")
    await declare(page, "echo/level", "scalar")  # the same type again is not a conflict
    await declare(page, "echo/level", "table")
    await refused(page, "bus_declare", "declared scalar, not table")
    await publish(page, "echo/level", [1])
    await refused(page, "bus_publish", "a scalar is")
    await publish(page, "echo/other", 1)
    await refused(page, "bus_publish", "not declared")
    await declare(page, "echo/grid", "table")
    await publish(page, "echo/grid", {"columns": ["a"], "rows": [[1, 2]]})
    await refused(page, "bus_publish", "one cell per column")
    await declare(page, "echo/wave", "array")
    short = {"dtype": "f32", "shape": [4], "data": base64.b64encode(bytes(8)).decode()}
    await publish(page, "echo/wave", short)
    await refused(page, "bus_publish", "is 8 bytes, expected 16")
    await publish(page, "echo/wave", {"dtype": "f16", "shape": [1], "data": "AAA="})
    await refused(page, "bus_publish", "dtype 'f16'")


async def test_sequence_numbers_start_at_one_per_topic_and_t_is_the_host_clock(page):
    await declare(page, "echo/a", "scalar")
    await declare(page, "echo/b", "scalar")
    for topic in ("echo/a", "echo/b"):
        await page.op(op="bus_subscribe", topic=topic, mode="since_last_render")
    for topic, value in (("echo/a", 1), ("echo/a", 2), ("echo/b", 3)):
        await publish(page, topic, value)
    first = await page.wait("bus", topic="echo/a", seq=1)
    second = await page.wait("bus", topic="echo/a", seq=2)
    other = await page.wait("bus", topic="echo/b", seq=1)
    assert (first["value"], second["value"], other["value"]) == (1, 2, 3)
    assert first["t"] <= second["t"] and all(isinstance(m["t"], int) for m in (first, other))
    await page.op(op="bus_overview")
    assert (await page.wait("bus_overview"))["now"] >= second["t"]  # one clock, in ms


@pytest.mark.parametrize("mode", ["latest", "since_last_render"])
async def test_a_new_reader_starts_from_the_latest_message_in_either_mode(page, mode):
    await declare(page, "echo/a", "scalar")
    for n in (1, 2, 3):
        await publish(page, "echo/a", n)
    await page.op(op="bus_subscribe", topic="echo/a", mode=mode)
    first = await page.wait("bus", topic="echo/a")
    assert (first["value"], first["seq"]) == (3, 3)


async def test_latest_mode_ends_on_the_newest_message_without_a_drop_count(page):
    await declare(page, "echo/a", "scalar")
    await page.op(op="bus_subscribe", topic="echo/a", mode="latest")
    for n in range(5):
        await publish(page, "echo/a", n)
    last = await page.wait("bus", topic="echo/a", seq=5)
    assert last["value"] == 4 and not last.get("dropped")
    assert not [e for e in page.events if e["ev"] == "bus" and e.get("dropped")]


def assert_gaps_are_reported(seqs_and_dropped):
    """Every gap in the sequence numbers is reported by the next message's `dropped`."""
    for (before, _), (seq, dropped) in zip(seqs_and_dropped, seqs_and_dropped[1:], strict=False):
        assert seq - before - 1 == dropped, seqs_and_dropped


async def test_since_last_render_reports_what_it_dropped_as_the_gap_in_the_sequence(page):
    await declare(page, "echo/a", "scalar")
    await page.op(op="bus_subscribe", topic="echo/a", mode="since_last_render")
    for n in range(300):
        await publish(page, "echo/a", n)
    await page.wait("bus", topic="echo/a", seq=300, timeout=20)
    seen = [(e["seq"], e.get("dropped", 0)) for e in page.events if e["ev"] == "bus"]
    assert seen[-1][0] == 300 and [s for s, _ in seen] == sorted({s for s, _ in seen})
    assert_gaps_are_reported(seen)


async def test_since_last_render_of_big_arrays_reports_its_drops_in_the_frames(page):
    await declare(page, "echo/big", "array")
    await page.op(op="bus_subscribe", topic="echo/big", mode="since_last_render")
    megabyte = {
        "dtype": "u8",
        "shape": [1 << 20],
        "data": base64.b64encode(bytes(1 << 20)).decode(),
    }
    for _ in range(10):
        await publish(page, "echo/big", megabyte)
    loop = asyncio.get_running_loop()
    end = loop.time() + 30
    while not page.frames or split_frame(page.frames[-1])[1]["seq"] < 10:
        assert loop.time() < end, "the last frame never came"
        try:
            await page.wait("nothing-ever", timeout=0.3)
        except AssertionError:
            pass
    headers = [split_frame(f)[1] for f in page.frames]
    assert_gaps_are_reported([(h["seq"], h.get("dropped", 0)) for h in headers])


async def test_unsubscribe_stops_delivery(page):
    for topic in ("echo/a", "echo/sentinel"):
        await declare(page, topic, "scalar")
    await page.op(op="bus_subscribe", topic="echo/a", mode="latest")
    await page.op(op="bus_subscribe", topic="echo/sentinel", mode="latest")
    await page.op(op="bus_unsubscribe", topic="echo/a")
    await publish(page, "echo/a", 1)
    await publish(page, "echo/sentinel", 2)
    await page.wait("bus", topic="echo/sentinel")
    assert not [e for e in page.events if e["ev"] == "bus" and e["topic"] == "echo/a"]


async def test_an_unknown_mode_is_refused_by_name(page):
    await page.op(op="bus_subscribe", topic="echo/a", mode="fast")
    await refused(page, "bus_subscribe", "mode 'fast' is none of latest, since_last_render")


async def test_the_binary_frame_of_an_array_event_is_laid_out_byte_for_byte(page):
    await declare(page, "echo/wave", "array")
    await page.op(op="bus_subscribe", topic="echo/wave", mode="since_last_render")
    await publish(page, "echo/wave", f32(0.0, 1.0))
    (data,) = await next_frame(page)
    text, header, raw = split_frame(data)
    pattern = r'\{"ev":"bus","topic":"echo/wave","seq":1,"t":\d+,"dtype":"f32","shape":\[2\]\}'
    assert re.fullmatch(pattern, text), text  # compact, in this order
    assert raw == struct.pack("<2f", 0.0, 1.0) and header["t"] > 0


async def test_a_scalar_event_is_json_and_an_array_event_is_one_binary_frame(page):
    await declare(page, "echo/a", "scalar")
    await page.op(op="bus_subscribe", topic="echo/a", mode="latest")
    await publish(page, "echo/a", 2.5)
    event = await page.wait("bus", topic="echo/a")
    assert set(event) == {"ev", "topic", "seq", "t", "value"} and event["value"] == 2.5
    await declare(page, "echo/wave", "array")
    await page.op(op="bus_subscribe", topic="echo/wave", mode="latest")
    await publish(page, "echo/wave", f32(1.0))
    (data,) = await next_frame(page)
    assert split_frame(data)[2] == struct.pack("<f", 1.0)
    assert not [e for e in page.events if e["ev"] == "bus" and e["topic"] == "echo/wave"]


async def test_the_overview_lists_writer_type_age_clock_and_a_short_preview(page):
    await declare(page, "echo/idle", "scalar")
    await declare(page, "echo/level", "scalar")
    await declare(page, "echo/grid", "table")
    await declare(page, "echo/wave", "array")
    await publish(page, "echo/level", 0.25)
    await publish(page, "echo/grid", {"columns": ["a", "b"], "rows": [[1, 2], [3, 4]]})
    await publish(page, "echo/wave", f32(0.0, 1.0))
    await page.op(op="bus_overview")
    overview = await page.wait("bus_overview", timeout=10)
    rows = {t["topic"]: t for t in overview["topics"]}
    assert list(rows) == ["echo/grid", "echo/idle", "echo/level", "echo/wave"]  # by name
    level = rows["echo/level"]
    assert (level["writer"], level["type"], level["seq"], level["preview"]) == (
        "echo",
        "scalar",
        1,
        "0.25",
    )
    assert level["t"] <= overview["now"]  # the host clock: the page computes ages from it
    assert rows["echo/grid"]["preview"] == "2 rows: a, b"
    assert rows["echo/wave"]["preview"] == "f32 [2]"
    assert (rows["echo/idle"]["t"], rows["echo/idle"]["preview"]) == (None, None)  # not published


async def test_a_reader_that_follows_the_overview_is_told_of_new_topics_and_values_only(
    hosting, page
):
    other = await hosting.last_host.socket(role="editor")  # a page that does not follow
    await page.op(op="bus_overview", follow=True)
    await page.wait("bus_overview")
    await declare(page, "echo/level", "scalar")  # a new topic, no value yet
    assert (await page.wait("bus_topic", topic="echo/level"))["seq"] == 0
    await publish(page, "echo/level", 1)
    news = await page.wait("bus_topic", topic="echo/level", seq=1)
    assert news["preview"] == "1" and isinstance(news["t"], int)
    await declare(page, "echo/level", "scalar")  # declaring a known topic again is no news
    await silent(page, "bus_topic", 1)
    assert not [e for e in other.events if e["ev"] == "bus_topic"]
