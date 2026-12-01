"""Runs the node tests (`*.test.mjs`) of tests/js and of each plugin's tests/ in one call.

A new test file needs no edit here. Every node test runs in milliseconds; the per-test limit turns a
test that never settles into a named failure instead of a gate that waits forever.
"""

import pathlib
import subprocess

ROOT = pathlib.Path(__file__).resolve().parents[2]
TEST_TIMEOUT_MS = 30_000


def test_the_node_suite_passes():
    r = subprocess.run(
        [
            "node",
            "--test",
            f"--test-timeout={TEST_TIMEOUT_MS}",
            "tests/js/*.test.mjs",
            "plugins/*/tests/*.test.mjs",
        ],
        cwd=ROOT,
        capture_output=True,
        text=True,
    )
    assert r.returncode == 0, r.stdout[-3000:] + r.stderr[-1000:]
