"""`skyde_publish` on a real ipykernel reaches the bus through Jupyter comms.

The array test runs with numpy in the kernel (the kernel is this venv's python); scalars and tables
need no numpy.
"""

import json
import struct

import pytest
from hosthelp import connect, run


async def test_skyde_publish_sends_a_scalar_and_a_table_to_kernel_topics(hosted):
    _, page, target = await hosted("local")
    await connect(page, target)
    await run(page, "skyde_publish('level', 0.25)")
    await run(page, "skyde_publish('grid', {'columns': ['a', 'b'], 'rows': [[1, 2], [3, 4]]})")
    for topic in ("kernel/level", "kernel/grid"):
        await page.op(op="bus_subscribe", topic=topic, mode="latest")
    level = await page.wait("bus", topic="kernel/level")
    grid = await page.wait("bus", topic="kernel/grid")
    assert (level["value"], level["seq"]) == (0.25, 1)
    assert grid["value"] == {"columns": ["a", "b"], "rows": [[1, 2], [3, 4]]}
    await page.op(op="bus_overview")
    topics = {t["topic"]: t for t in (await page.wait("bus_overview"))["topics"]}
    assert (topics["kernel/level"]["type"], topics["kernel/level"]["writer"]) == (
        "scalar",
        "kernel",
    )
    # the same comm carries the next message
    await page.op(op="execute", cell="again", code="skyde_publish('level', 0.5)")
    assert (await page.wait("bus", topic="kernel/level", seq=2))["value"] == 0.5


async def test_skyde_publish_carries_a_numpy_array_as_a_comm_buffer(hosted):
    pytest.importorskip("numpy")
    _, page, target = await hosted("local")
    await connect(page, target)
    code = "import numpy as np; skyde_publish('wave/x', np.arange(6, dtype='<f4').reshape(2, 3))"
    await run(page, code)
    await page.op(op="bus_subscribe", topic="kernel/wave/x", mode="latest")
    header, raw = await frame(page, 0)
    assert (header["dtype"], header["shape"]) == ("f32", [2, 3])
    assert raw == struct.pack("<6f", *range(6))
    await run(page, "import numpy as np; skyde_publish('big', np.arange(3, dtype='>i8'))")
    await page.op(op="bus_subscribe", topic="kernel/big", mode="latest")
    header, raw = await frame(page, 1)
    assert (header["dtype"], header["shape"]) == ("i64", [3])
    assert raw == b"".join(n.to_bytes(8, "little") for n in range(3))  # little-endian on the wire


async def frame(page, index):
    """The header and raw bytes of the page's binary frame number `index`, waited for."""
    while len(page.frames) <= index:
        try:
            await page.wait("nothing-ever", timeout=0.2)
        except AssertionError:
            pass
    data = page.frames[index]
    (length,) = struct.unpack("<I", data[:4])
    return json.loads(data[4 : 4 + length]), data[4 + length :]


async def test_a_value_the_bus_refuses_comes_back_as_an_error_event(hosted):
    _, page, target = await hosted("local")
    await connect(page, target)
    await page.op(op="execute", cell="bad", code="skyde_publish('Bad Name', 1)")
    error = await page.wait("error")
    assert "skyde_publish:" in error["msg"] and "kernel/Bad Name" in error["msg"]
    await page.op(op="bus_overview")
    assert (await page.wait("bus_overview"))["topics"] == []
