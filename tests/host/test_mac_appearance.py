"""The `appearance` event: the Mac's glass, transparency and accent, read through `defaults`.

The host runs on a planted machine whose `defaults` is a script reading the settings from files, so
a test changes a setting by writing a file. The accent table is the independent oracle.
"""

import sys

import pytest
import pytest_asyncio

from tests.harness.hostproc import HostProcess
from tests.harness.world import World

pytestmark = pytest.mark.skipif(sys.platform != "darwin", reason="the settings exist on macOS")

# the global AppleAccentColor values (absent means blue) and the colours macOS shows for them
ACCENTS = {
    "-1": "#8C8C8C",
    "0": "#FF5257",
    "1": "#F7821B",
    "2": "#FFC600",
    "3": "#62BA46",
    "4": "#007AFF",
    "5": "#953DFF",
    "6": "#F74F9E",
}
# `defaults read <domain> <key>` prints the file `prefs/<key>` of the home, fails without it, and
# hangs while the file `prefs/HANG` exists
FAKE_DEFAULTS = (
    '#!/bin/sh\n[ -e "$HOME/prefs/HANG" ] && sleep 30\ncat "$HOME/prefs/$3" 2>/dev/null\n'
)


class SystemHost(HostProcess):
    """A host that reads the appearance settings (the harness starts hosts with `off`)."""

    def argv(self):
        """The host's command line with `--appearance system`."""
        argv = super().argv()
        argv[argv.index("--appearance") + 1] = "system"
        return argv


class Machine:
    """A world with a fake `defaults`, a host reading it, and the settings it holds."""

    def __init__(self, world, host):
        """Keep the world and the host."""
        self.world, self.host = world, host
        self.defaults = world.path("../bin/defaults")

    def set(self, **settings):
        """Set `{key: value}` (a value of None unsets the key)."""
        for key, value in settings.items():
            path = self.world.path(f"prefs/{key}")
            if value is None:
                path.unlink(missing_ok=True)
            else:
                self.world.plant(f"prefs/{key}", value)

    async def page(self):
        """A page socket and the first `appearance` event it receives."""
        page = await self.host.socket(role="editor")
        return page, await page.wait("appearance")


@pytest_asyncio.fixture
async def machine(tmp_path):
    """A `Machine` with a tinted Glass and the default accent."""
    world = World(tmp_path / "world")
    world.defaults = world.path("../bin/defaults")
    world.defaults.write_text(FAKE_DEFAULTS)
    world.defaults.chmod(0o755)
    world.plant("deck.md", "# deck\n")
    world.plant("prefs/NSGlassDiffusionSetting", "1")
    async with SystemHost(world, world.path("deck.md")) as host:
        yield Machine(world, host)
    world.close()


async def test_the_settings_become_the_events_fields(machine):
    machine.set(NSGlassDiffusionSetting="0", reduceTransparency="1", AppleAccentColor="5")
    _, first = await machine.page()
    assert first == {
        "ev": "appearance",
        "glass": "clear",
        "reduce_transparency": True,
        "accent": "#953DFF",
    }
    machine.set(NSGlassDiffusionSetting="1", reduceTransparency="0")
    _, tinted = await machine.page()
    assert tinted["glass"] == "tinted" and tinted["reduce_transparency"] is False


async def test_unset_settings_are_null_except_the_accent_which_is_blue(machine):
    machine.set(NSGlassDiffusionSetting=None)
    _, mac = await machine.page()
    assert (mac["glass"], mac["reduce_transparency"], mac["accent"]) == (None, None, "#007AFF")


async def test_every_accent_code_has_a_colour(machine):
    for code, colour in ACCENTS.items():
        machine.set(AppleAccentColor=code)
        assert (await machine.page())[1]["accent"] == colour, code


async def test_a_page_gets_the_settings_on_connect_and_every_change_after(machine):
    machine.set(AppleAccentColor="4")
    page, first = await machine.page()
    assert (first["glass"], first["accent"]) == ("tinted", "#007AFF")
    machine.set(NSGlassDiffusionSetting="0")  # the user switches to Clear
    changed = await page.wait("appearance", timeout=10)
    assert changed["glass"] == "clear" and changed["accent"] == "#007AFF"
    await silent_for(page, 5)  # nothing changed since: nothing is sent


async def silent_for(page, seconds):
    """Assert that no `appearance` event reaches `page` for `seconds`."""
    from hosthelp import silent

    await silent(page, "appearance", seconds)


async def test_without_the_option_no_event_is_sent(hosted):
    _, page, _ = await hosted("local")  # the harness starts hosts with `--appearance off`
    await silent_for(page, 1)


async def test_a_setting_that_changed_before_a_page_connected_is_still_broadcast(machine):
    first, _ = await machine.page()  # the watcher holds the baseline: tinted
    machine.set(NSGlassDiffusionSetting="0")
    _, second = await machine.page()  # a new page connects before the next poll
    assert second["glass"] == "clear"
    assert (await first.wait("appearance", timeout=10))["glass"] == "clear"  # the open page too


async def test_a_failed_read_of_the_settings_does_not_end_the_watcher(machine):
    page, _ = await machine.page()
    machine.set(HANG="1")  # `defaults` hangs like a stuck system service: the polls time out
    await silent_for(page, 12)
    machine.set(HANG=None, NSGlassDiffusionSetting="0")
    assert (await page.wait("appearance", timeout=15))["glass"] == "clear"
    failures = [line for line in machine.host.log if "appearance settings cannot be read" in line]
    assert len(failures) == 1  # said once per outage, not every poll
