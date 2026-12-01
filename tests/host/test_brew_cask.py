"""The Homebrew cask rendered by `make brew-cask` carries the zip's path and its sha256."""

import hashlib
import subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]


def test_the_cask_names_the_zip_and_its_sha256(tmp_path):
    """The oracle is hashlib over the same bytes; no brew is involved."""
    zip_path = tmp_path / "SkyDE.zip"
    zip_path.write_bytes(b"not really a zip")
    cask = tmp_path / "skyde.rb"
    subprocess.run(
        ["make", "-C", str(ROOT), "brew-cask", f"BREW_ZIP={zip_path}", f"BREW_CASK={cask}"],
        check=True,
        capture_output=True,
    )
    text = cask.read_text()
    assert f'url "file://{zip_path}"' in text
    assert f'sha256 "{hashlib.sha256(zip_path.read_bytes()).hexdigest()}"' in text
    assert not [mark for mark in ("@VERSION@", "@SHA256@", "@ZIP@") if mark in text]
