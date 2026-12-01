"""The command line: the help text of the run-check sub-command, and what the host prints.

How the page is opened (a browser or the app window) is the shell's business, not the host's: the
host's own contract is `--no-browser` and the URL it prints, which every host start of the suite
relies on.
"""

import subprocess

from tests.harness.hostproc import HOST_CMD, ROOT


def test_help_names_the_run_check_sub_command_and_how_to_get_its_help():
    done = subprocess.run(
        [*HOST_CMD, "--help"], cwd=ROOT, capture_output=True, text=True, timeout=60
    )
    assert done.returncode == 0
    assert "run-check <deck>" in done.stdout and "run-check --help" in done.stdout
    sub = subprocess.run(
        [*HOST_CMD, "run-check", "--help"], cwd=ROOT, capture_output=True, text=True, timeout=60
    )
    assert sub.returncode == 0 and "--target" in sub.stdout and "--save" in sub.stdout
