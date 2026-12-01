"""Helpers of the plugin tests: a copy of the echo fixture plugin that a test may edit."""

import json
import pathlib
import shutil

ECHO = pathlib.Path(__file__).resolve().parents[1] / "fixtures" / "plugins" / "echo"


def plugins_folder(tmp_path, edit=None, name="echo"):
    """A plugins folder holding a copy of the echo plugin as `name`.

    `edit(manifest)` changes the manifest dict before it is written. Returns the folder.
    """
    folder = tmp_path / "plugins"
    target = folder / name
    shutil.copytree(ECHO, target)
    manifest = json.loads((target / "manifest.json").read_text())
    if edit:
        edit(manifest)
    (target / "manifest.json").write_text(json.dumps(manifest))
    return str(folder)
