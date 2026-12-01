"""The Kernel view's questions: `kernel_inspect` on a real kernel and its refusals."""

import os
import sys

from hosthelp import connect, run

# The listing's bounds: variables listed, characters of one short repr, import path entries.
MAX_VARIABLES = 100
MAX_REPR = 60
MAX_PATH = 12


async def inspected(page):
    """Ask the kernel for its listing and return the `kernel_inspect` event that answers."""
    await page.op(op="kernel_inspect")
    return await page.wait("kernel_inspect")


async def test_the_listing_names_the_user_variables_with_a_bounded_repr(hosted):
    _, page, target = await hosted("local")
    await connect(page, target)
    await run(
        page,
        "import os\n"
        "def helper(): pass\n"
        "class Odd:\n"
        "    def __repr__(self): raise ValueError('no repr')\n"
        "numbers, text, odd, _hidden = list(range(1000)), 'x' * 5000, Odd(), 1\n",
    )
    event = await inspected(page)
    shown = {v["name"]: v for v in event["variables"]}
    # modules, functions, classes, `_` names and IPython's own names are not variables
    assert sorted(shown) == ["numbers", "odd", "text"]
    assert shown["numbers"]["type"] == "list" and shown["numbers"]["repr"] == "[0, 1, 2, 3, ...]"
    assert 0 < len(shown["text"]["repr"]) <= MAX_REPR + 2  # the quotes
    assert shown["odd"]["type"] == "Odd" and "Odd" in shown["odd"]["repr"]  # a raising repr
    assert event["count"] == 3


async def test_the_listing_is_bounded_in_count_and_says_how_many_exist(hosted):
    _, page, target = await hosted("local")
    await connect(page, target)
    await run(page, "globals().update({f'v{i:03d}': i for i in range(300)})")
    event = await inspected(page)
    assert len(event["variables"]) == MAX_VARIABLES and event["count"] == 300
    assert [v["name"] for v in event["variables"]][:2] == ["v000", "v001"]


async def test_a_listing_leaves_no_trace_in_the_history_or_the_namespace(hosted):
    _, page, target = await hosted("local")
    await connect(page, target)
    _, first = await run(page, "keep = 1")
    await inspected(page)
    _, second = await run(page, "keep = 2")
    assert second["count"] == first["count"] + 1  # the listing took no execution count
    out, _ = await run(page, "sorted(n for n in globals() if not n.startswith('_'))")
    names = out[-1]["content"]["data"]["text/plain"]
    assert "keep" in names and "inspect" not in names


async def test_the_environment_is_what_the_kernel_reports(workspace_hosted):
    world, page, target, folder = await workspace_hosted()
    world.plant("proj/x.py", "")
    home = os.path.realpath(world.home)
    await connect(page, {**target, "cwd": "~/proj"})
    event = await inspected(page)
    assert event["executable"] == sys.executable
    assert event["python"] == sys.version.split()[0]
    assert (event["workspace"], event["target"]) == (folder, f"{home}/proj")
    assert event["path"][:2] == [folder, f"{home}/proj"]  # the workspace first
    assert len(event["path"]) <= MAX_PATH
    assert event["cwd"] == f"{home}/proj"
    await page.op(op="set_kernel_cwd", cwd="workspace")
    await page.wait("kernel_cwd", cwd="workspace")
    assert (await inspected(page))["cwd"] == folder


async def test_a_listing_asked_during_a_run_waits_for_it_and_the_run_still_ends_ok(hosted):
    _, page, target = await hosted("local")
    await connect(page, target)
    await page.op(op="execute", cell="slow", code="import time; time.sleep(1); result = 7")
    await page.op(op="kernel_inspect")  # sent while the cell runs
    event = await page.wait("kernel_inspect")
    done = next(e for e in page.events if e["ev"] == "done" and e["cell"] == "slow")
    assert done["status"] == "ok"  # the run finished before the listing was answered
    assert "result" in [v["name"] for v in event["variables"]]


async def test_inspect_without_a_kernel_is_refused_by_name(hosted):
    _, page, _ = await hosted("local")
    await page.op(op="kernel_inspect")
    assert "no kernel: connect first" in (await page.wait("error", op="kernel_inspect"))["msg"]


async def test_a_kernel_that_cannot_answer_gives_an_error_event_with_its_reason(hosted):
    _, page, target = await hosted("local")
    await connect(page, target)
    # the listing calls get_ipython() from the user's namespace: one that raises fails the listing
    await run(page, "def get_ipython():\n    raise RuntimeError('no listing here')\n")
    answer = await inspected(page)
    assert answer == {"ev": "kernel_inspect", "error": "no listing here"}
