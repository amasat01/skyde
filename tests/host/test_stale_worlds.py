"""A world's tmux server ends with the world, and a killed run's servers end in the next run."""

import os
import pathlib
import shutil
import subprocess
import sys
import tempfile

from tests.harness.world import World, sweep_stale_worlds


def start_server(folder):
    """Start a tmux server on its own socket folder, holding one session; return its env."""
    env = {**os.environ, "TMUX_TMPDIR": str(folder)}
    subprocess.run(["tmux", "new-session", "-d", "-s", "probe", "sleep", "60"], env=env, check=True)
    return env


def server_is_up(env):
    """Whether the tmux server of `env` answers (tmux's own view, not a file check)."""
    return subprocess.run(["tmux", "has-session", "-t", "=probe"], env=env).returncode == 0


def dead_pid():
    """The pid of a process that has finished."""
    done = subprocess.Popen([sys.executable, "-c", "pass"])
    done.wait()
    return done.pid


def short_root():
    """A folder to plant worlds in: short, because a unix socket path must fit 104 bytes."""
    return tempfile.mkdtemp(prefix="r", dir="/tmp")


def planted_folder(owner_pid, root):
    """A redirect-style tmux folder in `root` owned by `owner_pid`, with a live server in it."""
    folder = tempfile.mkdtemp(prefix="skyde", dir=root)
    pathlib.Path(folder, ".owner").write_text(str(owner_pid))
    return folder, start_server(folder)


def test_closing_a_world_ends_its_tmux_server_and_removes_its_folder(tmp_path):
    world = World(tmp_path)
    start_server(world.tmux_dir)
    assert server_is_up(world.env)
    world.close()
    assert not server_is_up(world.env)
    assert not os.path.exists(world.tmux_dir)


def test_the_sweep_ends_the_server_of_a_dead_owner_and_removes_its_folder():
    root = short_root()
    folder, env = planted_folder(dead_pid(), root)
    try:
        assert server_is_up(env)
        assert sweep_stale_worlds(root) == 1
        assert not server_is_up(env)
        assert not os.path.exists(folder)
    finally:
        subprocess.run(["tmux", "kill-server"], env=env, capture_output=True)
        shutil.rmtree(root, ignore_errors=True)


def test_the_sweep_leaves_a_folder_owned_by_a_live_process_alone():
    root = short_root()
    folder, env = planted_folder(os.getpid(), root)
    try:
        assert sweep_stale_worlds(root) == 0
        assert server_is_up(env)
        assert os.path.exists(folder)
    finally:
        subprocess.run(["tmux", "kill-server"], env=env, capture_output=True)
        shutil.rmtree(root, ignore_errors=True)


def test_the_sweep_removes_a_dead_redirect_folder_with_the_world_it_holds():
    root = short_root()
    outer = tempfile.mkdtemp(prefix="skyde", dir=root)
    pathlib.Path(outer, ".owner").write_text(str(dead_pid()))
    inner = tempfile.mkdtemp(prefix="", dir=outer)
    env = start_server(inner)
    try:
        assert sweep_stale_worlds(root) == 1
        assert not server_is_up(env)
        assert not os.path.exists(outer)
    finally:
        subprocess.run(["tmux", "kill-server"], env=env, capture_output=True)
        shutil.rmtree(root, ignore_errors=True)
