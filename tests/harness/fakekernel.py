"""A Jupyter kernel that answers the scripted cell keywords and runs any other code for real.

It is ipykernel's wrapper-kernel pattern: the fake `python3` of a world starts this file where the
host asks for `-m ipykernel_launcher`. A cell whose code contains a keyword gets that script's
outputs and status; silent requests (the host's setup, `set_var` and inspection) and code without a
keyword run in the real kernel. This file imports nothing of the repository: it runs on its own.
"""

import asyncio
import threading

from ipykernel.ipkernel import IPythonKernel
from ipykernel.kernelapp import IPKernelApp

PNG = (
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGP4z8DwHwAFAAH/q842iQAAAABJRU5ErkJggg"
    "=="
)
TICK = 0.1  # seconds between the lines of `ticker`
KEYWORDS = "stream png html error clear update ticker progress flood sleep".split()


def text(content, name="stdout"):
    """The content of a stream message."""
    return {"name": name, "text": content}


class FakeKernel(IPythonKernel):
    """The kernel of a world: scripted by keyword, honouring `interrupt_request`."""

    def __init__(self, **kwargs):
        """Start with no interrupt pending."""
        super().__init__(**kwargs)
        self.interrupted = threading.Event()  # set from the control thread, read by the scripts
        self.scripted = False  # a script was asked for and has not ended: the interrupt is its own

    async def interrupt_request(self, stream, ident, parent):
        """Release a running `ticker` or `sleep`; any other code is interrupted as ipykernel does.

        A script waits on the event, so the signal ipykernel would send is not needed (and would
        end the kernel, which does not run user code at that moment).
        """
        if self.scripted:
            self.interrupted.set()
            self.session.send(stream, "interrupt_reply", {"status": "ok"}, parent, ident=ident)
        else:
            await super().interrupt_request(stream, ident, parent)

    def out(self, kind, content):
        """Publish one output message of the running cell."""
        self.send_response(self.iopub_socket, kind, content)

    def display(self, data, kind="display_data", display_id=None):
        """Publish a display message of `data`, as the update of `display_id` when given."""
        content = {"data": data, "metadata": {}}
        if display_id:
            content["transient"] = {"display_id": display_id}
        self.out(kind, content)

    def set_parent(self, ident, parent, channel="shell"):
        """Note a scripted request as the shell takes it, before the kernel reports busy.

        A page may interrupt as soon as it sees busy, so a note made later, when the request's
        handler starts, would send that interrupt down ipykernel's signal path instead.
        """
        super().set_parent(ident, parent, channel)
        content = parent.get("content", {})
        if channel == "shell" and parent.get("header", {}).get("msg_type") == "execute_request":
            code = content.get("code", "")
            if not content.get("silent") and any(word in code for word in KEYWORDS):
                self.scripted = True

    async def execute_request(self, stream, ident, parent):
        """Run the request; its script, if any, has ended when it returns."""
        try:
            await super().execute_request(stream, ident, parent)
        finally:
            self.scripted = False

    async def wait_for_interrupt(self, tick=None):
        """Wait until interrupted; `tick(n)` runs every TICK seconds meanwhile."""
        n = 0
        while not self.interrupted.is_set():
            n += 1
            if tick:
                tick(n)
            await asyncio.sleep(TICK)

    async def script(self, code):
        """Run the script `code` names; return the reply status."""
        status = "ok"
        if "stream" in code:
            self.out("stream", text("hello \x1b[31mred\x1b[0m\n"))
        elif "png" in code:
            self.display({"image/png": PNG, "text/plain": "<img>"})
            self.out(
                "execute_result",
                {"data": {"text/plain": "42"}, "execution_count": 1, "metadata": {}},
            )
        elif "html" in code:
            self.display({"text/html": "<b id=x>bold</b><script>window.__pwn=1</script>"})
        elif "error" in code:
            traceback = ["\x1b[31mValueError\x1b[0m: bad"]
            self.out("error", {"ename": "ValueError", "evalue": "bad", "traceback": traceback})
            status = "error"
        elif "clear" in code:
            self.out("stream", text("first\n"))
            self.out("clear_output", {"wait": False})
            self.out("stream", text("second\n"))
        elif "update" in code:
            self.display({"text/plain": "one"}, display_id="d1")
            self.display({"text/plain": "two"}, "update_display_data", "d1")
        elif "ticker" in code:
            await self.wait_for_interrupt(lambda n: self.out("stream", text(f"tick{n}\n")))
            status = "aborted"
        elif "progress" in code:
            for i in (10, 50, 100):
                self.out("stream", text(f"\r{i:3d}%|bar|", "stderr"))
            self.out("stream", text("\n", "stderr"))
            for i in (10, 100):
                self.out("stream", text(f"\r{i:3d}%|two|", "stderr"))
            self.out("stream", text("\n", "stderr"))
        elif "flood" in code:
            for k in range(0, 100000, 1000):
                self.out("stream", text("".join(f"line {i}\n" for i in range(k, k + 1000))))
                await asyncio.sleep(0)
        elif "sleep" in code:
            await self.wait_for_interrupt()
            self.out(
                "error",
                {"ename": "KeyboardInterrupt", "evalue": "", "traceback": ["KeyboardInterrupt"]},
            )
            status = "error"
        return status

    async def do_execute(self, code, silent, *args, **kwargs):
        """Run `code` for real when it is silent or names no script; else play the script."""
        if silent or not any(word in code for word in KEYWORDS):
            return await super().do_execute(code, silent, *args, **kwargs)
        try:
            status = await self.script(code)
        finally:
            self.scripted = False
            self.interrupted.clear()  # an interrupt belongs to the cell it ended
        self.shell.execution_count += 1
        reply = {"status": status, "execution_count": self.execution_count - 1}
        if status == "error":
            reply |= {"ename": "ValueError", "evalue": "bad", "traceback": []}
        return reply


if __name__ == "__main__":
    IPKernelApp.launch_instance(kernel_class=FakeKernel)
