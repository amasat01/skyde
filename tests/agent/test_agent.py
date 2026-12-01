"""The host metrics agent.

It covers CPU and RAM sampling, GPU lines from nvidia-smi, and settled-media announcements.
"""

import ctypes
import json
import os
import pathlib
import subprocess
import sys
import threading
import time

import pytest
import skyde_agent

STAT = (
    "cpu  {u} 0 {s} {i} {w} 0 0 0 0 0\ncpu0 1 0 1 1 0 0 0 0 0 0\ncpu1 1 0 1 1 0 0 0 0 0 0\nintr 1\n"
)
MEM = "MemTotal:  1000 kB\nMemFree:  100 kB\nMemAvailable:  400 kB\n"


def proc(tmp, **kw):
    (tmp / "stat").write_text(STAT.format(**kw))
    (tmp / "meminfo").write_text(MEM)
    return str(tmp)


def test_cpu_pct_counts_iowait_as_idle(tmp_path):
    a = skyde_agent.read_cpu(proc(tmp_path, u=100, s=0, i=100, w=0))
    b = skyde_agent.read_cpu(proc(tmp_path, u=130, s=20, i=140, w=10))  # 50 busy, 50 idle+iowait
    assert b[2] == 2 and skyde_agent.cpu_pct(a, b) == 50.0
    assert skyde_agent.cpu_pct(b, b) == 0.0


def test_mem_used_is_total_minus_available(tmp_path):
    assert skyde_agent.read_mem(proc(tmp_path, u=1, s=1, i=1, w=1)) == (600 * 1024, 1000 * 1024)


def test_agent_line_with_fake_nvidia_smi(tmp_path):
    fake = tmp_path / "fake-smi"
    fake.write_text("#!/bin/sh\necho '0, Quadro P2000, 37, 1024, 5120'\nsleep 30\n")
    fake.chmod(0o755)
    root = tmp_path / "proc"
    root.mkdir()
    # macOS vets a freshly written script on first exec (can take ~1 s under load): stream lines and
    # stop at the first one carrying GPU data instead of betting on a fixed number of lines.
    p = subprocess.Popen(
        [
            sys.executable,
            skyde_agent.__file__,
            "--os",
            "linux",
            "--interval",
            "0.1",
            "--proc",
            proc(root, u=1, s=1, i=1, w=0),
            "--nvidia-smi",
            str(fake),
        ],
        stdout=subprocess.PIPE,
        text=True,
    )
    try:
        deadline, line = time.monotonic() + 10, None
        while time.monotonic() < deadline:
            line = json.loads(p.stdout.readline())
            assert line["cpu"] == {"pct": 0.0, "n": 2} and line["ram"]["total"] == 1024000
            if line["gpus"]:
                break
    finally:
        p.terminate()
        p.wait()
        p.stdout.close()
    assert line["gpus"] == [
        {
            "i": 0,
            "name": "Quadro P2000",
            "util": 37.0,
            "vram_used": 1024 << 20,
            "vram_total": 5120 << 20,
        }
    ]
    deadline = (
        time.monotonic() + 10
    )  # the reader is reaped some time after SIGTERM: poll, and say who is left if it never goes
    while (
        left := subprocess.run(
            ["pgrep", "-f", str(fake)], capture_output=True, text=True
        ).stdout.split()
    ) and time.monotonic() < deadline:
        time.sleep(0.05)
    assert not left, f"GPU reader left running after SIGTERM: {left}"


def test_agent_without_gpu_driver(tmp_path):
    out = subprocess.run(
        [
            sys.executable,
            skyde_agent.__file__,
            "--os",
            "linux",
            "--count",
            "1",
            "--interval",
            "0.05",
            "--proc",
            proc(tmp_path, u=1, s=1, i=1, w=0),
            "--nvidia-smi",
            "no-such-smi",
        ],
        capture_output=True,
        text=True,
        timeout=20,
        check=True,
    )
    assert json.loads(out.stdout)["gpus"] == []


def sh(cmd):
    return subprocess.run(cmd.split(), capture_output=True, text=True).stdout


class Sampler(threading.Thread):
    """Call `read()` every `period` seconds on a thread and keep (monotonic time, value).

    The oracle the agent's tick is bracketed by.
    """

    def __init__(self, read, period=0.1):
        super().__init__(daemon=True)
        self.read, self.period, self.samples, self.halt = read, period, [], threading.Event()

    def run(self):
        while not self.halt.is_set():
            self.samples.append((time.monotonic(), self.read()))
            self.halt.wait(self.period)

    def between(self, t0, t1):
        return [v for t, v in self.samples if t0 <= t <= t1]


class VmStatistics64(ctypes.Structure):
    """The head of `struct vm_statistics64` as <mach/vm_statistics.h> names it.

    It is written from the SDK header, not from the agent's reader; `tail` is room for the fields
    this test does not read.
    """

    _fields_ = [
        ("free_count", ctypes.c_uint32),  # includes the speculative pages
        ("active_count", ctypes.c_uint32),
        ("inactive_count", ctypes.c_uint32),
        ("wire_count", ctypes.c_uint32),
        ("counters", ctypes.c_uint64 * 9),  # zero_fill_count .. purges
        ("purgeable_count", ctypes.c_uint32),
        ("speculative_count", ctypes.c_uint32),
        ("tail", ctypes.c_uint64 * 32),
    ]


def ram_reader(total):
    """A reader of the bytes in use (all memory minus free and inactive pages), in-process.

    The oracle samples every 0.1 s even while every core is busy (spawning `vm_stat` then takes up
    to 1.4 s, longer than a whole tick).
    """
    libc = ctypes.CDLL("/usr/lib/libSystem.B.dylib")
    libc.mach_host_self.restype = ctypes.c_uint32
    page = os.sysconf("SC_PAGE_SIZE")

    def read():
        stats, count = VmStatistics64(), ctypes.c_uint32(ctypes.sizeof(VmStatistics64) // 4)
        host_vm_info64 = 4
        rc = libc.host_statistics64(
            libc.mach_host_self(), host_vm_info64, ctypes.byref(stats), ctypes.byref(count)
        )
        assert rc == 0, f"host_statistics64 failed with kern_return_t {rc}"
        return total - (stats.free_count + stats.inactive_count) * page

    return read


class GpuLoad(threading.Thread):
    """Our own GPU work as the oracle.

    gpu_load.swift runs Metal command buffers of a known duty cycle and reports each one's GPU
    start/end time on the time.monotonic clock. Other work on the GPU (the user's) can only add to
    the system-wide utilisation, so over any window the agent must report at least our share of it.
    """

    def __init__(self, exe, busy_ms, period_ms, seconds):
        super().__init__(daemon=True)
        self.p = subprocess.Popen(
            [exe, str(busy_ms), str(period_ms), str(seconds)], stdout=subprocess.PIPE, text=True
        )
        assert "calibrated" in self.p.stdout.readline()
        self.spans = []

    def run(self):
        for line in self.p.stdout:
            if '"s"' in line:
                x = json.loads(line)
                self.spans.append((x["s"], x["e"]))

    def share(self, t0, t1):
        """Percent of [t0, t1] during which our command buffers kept the GPU busy."""
        return 100 * sum(max(0.0, min(e, t1) - max(s, t0)) for s, e in list(self.spans)) / (t1 - t0)


@pytest.mark.live
@pytest.mark.skipif(sys.platform != "darwin", reason="live macOS readers")
def test_the_macos_cpu_and_ram_samples_follow_a_known_load(tmp_path):
    # Runs in the serial step (`make gate`: -m live). Each agent tick is bracketed by independent
    # oracles over the SAME window (the previous line's read time to this line's): RAM sampled on a
    # thread, CPU by a burn of every core through the second tick, GPU by our own Metal load running
    # through all ticks (150 ms of work every 700 ms: bursty, and a period that is not a multiple of
    # the tick).
    exe = tmp_path / "gpu_load"
    subprocess.run(
        ["swiftc", "-O", str(pathlib.Path(__file__).with_name("gpu_load.swift")), "-o", str(exe)],
        check=True,
    )
    total = int(sh("sysctl -n hw.memsize"))
    ram = Sampler(ram_reader(total))
    # the load runs until the ticks are read and the test ends it; 120 s only bounds a load whose
    # test died, as a slow start of the agent (a busy machine) must not outlast it
    load = GpuLoad(str(exe), 150, 700, 120)
    load.start()
    # our own IOReport subscription, opened before the agent runs: opening it takes tens of ms, and
    # each tick's window must start when the agent's line arrives, not that much later (a GPU burst
    # in the gap is counted by the agent and missed here)
    residency, own = skyde_agent.gpu_activity(), []
    burn, lines, reads, burn_alive, p = [], [], [], None, None
    try:
        # the burn is up before the agent starts, so the second tick's window lies inside it; two
        # burners per core, as one per core leaves the cores idle about 10 % of the time (measured
        # on an M4 Pro: 88-92 % with one per core, 100 % with two)
        burners = 2 * os.cpu_count()
        burn = [subprocess.Popen(["yes"], stdout=subprocess.DEVNULL) for _ in range(burners)]
        p = subprocess.Popen(
            [sys.executable, skyde_agent.__file__, "--count", "3", "--interval", "1"],
            stdout=subprocess.PIPE,
            text=True,
        )
        t_start = time.monotonic()
        ram.start()
        lines.append(json.loads(p.stdout.readline()))
        reads.append(time.monotonic())
        # this window starts at the agent's first sample, as the agent's own next one does
        residency()
        lines.append(json.loads(p.stdout.readline()))
        reads.append(time.monotonic())
        own.append(residency())
        burn_alive = all(
            b.poll() is None for b in burn
        )  # the burn was running when the second tick was read
        for b in burn:
            b.kill()
        lines.append(json.loads(p.stdout.readline()))
        reads.append(time.monotonic())
        own.append(residency())
        assert p.wait(timeout=30) == 0
        kids = subprocess.run(
            ["pgrep", "-P", str(p.pid)], capture_output=True, text=True
        ).stdout.split()
    finally:
        ram.halt.set()
        for b in burn:
            b.kill()
            b.wait()
        if p is not None:
            if p.poll() is None:
                p.kill()
                p.wait()
            p.stdout.close()
        load.p.terminate()
        load.p.wait(timeout=30)
        load.join(5)
        load.p.stdout.close()
    windows = list(zip([t_start, *reads[:-1]], reads))
    assert all(x["cpu"]["n"] == os.cpu_count() and 0 <= x["cpu"]["pct"] <= 100 for x in lines)
    assert all(x["ram"]["total"] == total for x in lines)
    for x, (t0, t1) in zip(lines, windows):
        seen_ram = ram.between(t0, t1)
        assert seen_ram, "the oracle took no sample in this tick's window"
        assert min(seen_ram) - 0.02 * total <= x["ram"]["used"] <= max(seen_ram) + 0.02 * total, (
            x["ram"],
            seen_ram,
        )
    # GPU, ticks 2 and 3 (tick 1's window starts before the agent runs). Two oracles over each
    # tick's window:
    # (1) our own Metal load: the GPU work we know we did, so the agent must show at least that
    # much, whatever else
    #     runs on the GPU (2 points of slack: the agent's window starts a few ms off ours);
    # (2) this test's own IOReport subscription over the same window: counters that only accumulate,
    # so the two
    # readers cannot disturb each other and must agree (one IOKit read per tick shows ~95 % for this
    # load).
    got = [x["gpus"][0]["util"] for x in lines[1:]]
    ours = [load.share(t0, t1) for t0, t1 in windows[1:]]
    assert all(s >= 10 for s in ours), ("our load did not run through the ticks", ours)
    assert all(s - 2 <= g <= 100 for g, s in zip(got, ours)), (
        "the gauge missed GPU work",
        got,
        ours,
    )
    assert all(abs(g - r) <= 5 for g, r in zip(got, own)), (
        "the gauge disagrees with the residency counters",
        got,
        own,
    )
    assert burn_alive, (
        "the CPU burn was not running when the second tick was read: the CPU check would prove "
        "nothing"
    )
    assert lines[1]["cpu"]["pct"] >= 85, [
        x["cpu"]["pct"] for x in lines
    ]  # every core was busy for that whole tick
    assert not kids, f"agent left child processes: {kids}"


def test_watch_emits_settled_media_only(tmp_path):
    d = tmp_path / "out"
    d.mkdir()
    root = tmp_path / "proc"
    root.mkdir()
    (d / "a.png").write_bytes(b"12345")
    (d / "a.txt").write_text("ignored ext")
    (d / ".hidden.png").write_bytes(b"x")
    (d / "sub.png").mkdir()
    with open(d / "huge.mp4", "wb") as f:
        f.truncate(skyde_agent.MEDIA_MAX + 1)
    p = subprocess.Popen(
        [
            sys.executable,
            skyde_agent.__file__,
            "--os",
            "linux",
            "--interval",
            "0.1",
            "--watch",
            str(d),
            "--proc",
            proc(root, u=1, s=1, i=1, w=0),
            "--nvidia-smi",
            "no-such-smi",
        ],
        stdout=subprocess.PIPE,
        text=True,
    )
    try:
        media, deadline = [], time.monotonic() + 15
        while time.monotonic() < deadline and not media:
            line = json.loads(p.stdout.readline())
            media += [line["media"]] if "media" in line else []
        (d / "b.webm").write_bytes(b"1")
        while time.monotonic() < deadline and len(media) < 2:
            line = json.loads(p.stdout.readline())
            media += [line["media"]] if "media" in line else []
    finally:
        p.terminate()
        p.wait()
        p.stdout.close()
    assert [(m["name"], m["size"]) for m in media] == [("a.png", 5), ("b.webm", 1)]
    assert isinstance(media[0]["mtime"], float)


def test_the_agent_announces_the_media_types_and_cap_the_docs_state():
    """The agent is standalone (stdlib only); docs/FORMATS.md names the types and the cap."""
    documented = {"png", "jpg", "jpeg", "gif", "svg", "webp", "mp4", "webm", "mov"}
    assert skyde_agent.MEDIA_EXT == documented
    assert skyde_agent.MEDIA_MAX == 200 << 20
