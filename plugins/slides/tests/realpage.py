"""A real browser page that answers the half's `sample` page requests, as the open page does.

The half asks the page (`host/page_request` kind `sample`) to run a script in a document and answer
what it returns. Here a browser loads that document (a `file:` page, or a site served from memory
under an address of the test's choosing) in the colour mode asked, runs the script and answers.

The half's host requests are answered on its reader thread, where a synchronous Playwright page
cannot be driven, so the browser runs in its own thread under its own event loop.
"""

import asyncio
import os
import threading

from playwright.async_api import ViewportSize, async_playwright

VIEWPORT: ViewportSize = {"width": 1440, "height": 900}  # the window the real page is sampled at
SETTLE_MS = 300  # what fonts and transitions get after the load
# the page's own way of taking a colour mode, as the sampler does
APPLY_MODE = """m => { const h = document.documentElement, b = document.body;
  if (h.hasAttribute('data-theme') || h.hasAttribute('data-mode')) { h.dataset.theme = m;
    h.dataset.mode = m; }
  if (b.hasAttribute('data-theme')) b.dataset.theme = m; }"""


class RealPage:
    """The answerer of `sample` requests; `served` maps an address to (body, content type)."""

    def __init__(self, served=None):
        """Start the browser (Chrome, or WebKit with SKYDE_BROWSER=webkit) in its own thread."""
        self.served = served or {}
        self.loop = asyncio.new_event_loop()
        self.thread = threading.Thread(target=self.loop.run_forever, daemon=True)
        self.thread.start()
        self.playwright = self._run(async_playwright().start())
        self.browser = self._run(self._launch())

    def _run(self, coroutine):
        return asyncio.run_coroutine_threadsafe(coroutine, self.loop).result(timeout=180)

    async def _launch(self):
        if os.environ.get("SKYDE_BROWSER", "chrome") == "webkit":
            return await self.playwright.webkit.launch(headless=True)
        return await self.playwright.chromium.launch(channel="chrome", headless=True)

    def __call__(self, params):
        """Answer one page request (the half's `host/page_request` params)."""
        assert params["kind"] == "sample", params
        return self._run(self._sample(params["params"]))

    async def _context(self, mode):
        context = await self.browser.new_context(viewport=VIEWPORT, color_scheme=mode)

        async def answer(route):
            served = self.served.get(route.request.url)
            if served is None:
                await route.abort()
            else:
                body, kind = served
                await route.fulfill(status=200, headers={"content-type": kind}, body=body)

        if self.served:
            await context.route("**/*", answer)
        return context

    async def _sample(self, ask):
        context = await self._context(ask["mode"])
        try:
            page = await context.new_page()
            if ask["url"] != "about:blank":
                await page.goto(ask["url"], wait_until="load")
                await page.add_style_tag(
                    content="*{transition:none!important;animation:none!important}"
                )
                await page.evaluate(APPLY_MODE, ask["mode"])
                await page.evaluate("document.fonts.ready")
                await page.wait_for_timeout(SETTLE_MS)
            return await page.evaluate(ask["script"], ask["args"])
        finally:
            await context.close()

    def computed(self, html, selector, property_name):
        """The computed `property_name` of the first `selector` in a page showing `html`."""
        return self._run(self._computed(html, selector, property_name))

    async def _computed(self, html, selector, property_name):
        context = await self._context("light")
        try:
            page = await context.new_page()
            await page.set_content(html)
            return await page.evaluate(
                "([s, p]) => getComputedStyle(document.querySelector(s), '::after')[p]",
                [selector, property_name],
            )
        finally:
            await context.close()

    def close(self):
        """Close the browser and stop its thread."""
        self._run(self.browser.close())
        self._run(self.playwright.stop())
        self.loop.call_soon_threadsafe(self.loop.stop)
        self.thread.join()
        self.loop.close()
