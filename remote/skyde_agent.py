"""Metrics agent: one JSON line per interval on stdout.

Linux or macOS, stdlib only.

cpu.pct is busy time over all cores (100 = every core busy); cpu.n is the core count. Linux: /proc +
one long-running `nvidia-smi -lms` (no NVIDIA driver -> "gpus": []). macOS: ctypes
(host_processor_info, host_statistics64, IOKit PerformanceStatistics for GPU memory, IOReport GPU
power-state residency for GPU activity), no per-tick processes; one `ioreg` at start for the GPU
model (unified memory, so vram_total is the machine's RAM). Linux readers are stopped with their
process group on exit.
"""

import argparse
import atexit
import json
import os
import re
import shutil
import signal
import stat
import subprocess
import sys
import threading
import time

GPU_FIELDS = "index,name,utilization.gpu,memory.used,memory.total"


def read_cpu(proc):
    """(busy ticks, idle ticks, core count) from /proc/stat of `proc`.

    `proc` is a directory: `/proc`, or a fixture in tests.
    """
    with open(os.path.join(proc, "stat")) as f:
        lines = f.read().splitlines()
    vals = [int(v) for v in lines[0].split()[1:]]
    idle = vals[3] + (vals[4] if len(vals) > 4 else 0)  # idle + iowait
    n = sum(1 for ln in lines[1:] if ln.startswith("cpu") and ln[3:4].isdigit())
    return sum(vals[:8]), idle, n  # user..steal; guest is already counted in user


def read_mem(proc):
    """(used bytes, total bytes) from /proc/meminfo; used = MemTotal - MemAvailable."""
    info = {}
    with open(os.path.join(proc, "meminfo")) as f:
        for ln in f:
            k, v = ln.split(":", 1)
            info[k] = int(v.split()[0]) * 1024
    return info["MemTotal"] - info["MemAvailable"], info["MemTotal"]


def cpu_pct(prev, cur):
    """CPU busy percent between two read_cpu samples; 0 when no time passed."""
    dt = cur[0] - prev[0]
    return 100.0 * (dt - (cur[1] - prev[1])) / dt if dt > 0 else 0.0


def parse_smi(ln):
    """Parse one nvidia-smi CSV line to (gpu index, gpu dict).

    It returns None for lines that are not a GPU row (headers, warnings).
    """
    f = [x.strip() for x in ln.split(",")]
    if len(f) == 5 and f[0].isdigit():
        return int(f[0]), {
            "i": int(f[0]),
            "name": f[1],
            "util": float(f[2]),
            "vram_used": int(float(f[3])) << 20,
            "vram_total": int(float(f[4])) << 20,
        }


class Stream:
    """A long-running command whose parsed lines update `latest` (key -> value)."""

    def __init__(self, cmd, parse):
        """Start `cmd` (if installed) and a thread that feeds `latest` from its output.

        `parse(line)` returns (key, value) or None. No command found: `latest` stays empty.
        """
        self.latest, self.parse = {}, parse
        if not shutil.which(cmd[0]):
            return
        self.p = subprocess.Popen(
            cmd,
            stdout=subprocess.PIPE,
            stderr=subprocess.DEVNULL,
            text=True,
            start_new_session=True,
        )
        atexit.register(self.stop)
        threading.Thread(target=self._pump, daemon=True).start()

    def _pump(self):
        """Thread body: parse each output line into `latest`."""
        for ln in self.p.stdout:
            kv = self.parse(ln)
            if kv:
                self.latest[kv[0]] = kv[1]

    def stop(self):
        """Terminate the command's whole process group (it is also registered with atexit)."""
        try:
            os.killpg(self.p.pid, signal.SIGTERM)
        except ProcessLookupError:
            pass
        self.p.wait()


def out(text):
    """Stdout of a short command."""
    return subprocess.run(text.split(), capture_output=True, text=True).stdout


def linux(a):
    """Generator of (cpu, (ram used, total), gpus) once per interval.

    It reads /proc and a streaming nvidia-smi.
    """
    gpus = Stream(
        a.nvidia_smi.split()
        + [
            f"--query-gpu={GPU_FIELDS}",
            "--format=csv,noheader,nounits",
            f"-lms={int(a.interval * 1000)}",
        ],
        parse_smi,
    )
    prev = read_cpu(a.proc)
    while True:
        time.sleep(a.interval)
        cur = read_cpu(a.proc)
        pct, prev = cpu_pct(prev, cur), cur
        yield (
            {"pct": round(pct, 1), "n": cur[2]},
            read_mem(a.proc),
            [gpus.latest[k] for k in sorted(gpus.latest)],
        )


def mac_readers():
    """Ctypes readers (no child processes).

    cpu() -> per-core tick counters, ram() -> used bytes, gpu_mem() -> GPU memory in use (bytes,
    first IOAccelerator; Apple silicon has one).
    """
    import ctypes  # local: only macOS readers use ctypes, and the agent also runs on Linux
    import ctypes.util as cu

    lib, iok, cf = (ctypes.CDLL(cu.find_library(n)) for n in ("System", "IOKit", "CoreFoundation"))
    u32, vp = ctypes.c_uint32, ctypes.c_void_p
    lib.mach_host_self.restype = u32
    lib.host_processor_info.argtypes = [
        u32,
        ctypes.c_int,
        ctypes.POINTER(u32),
        ctypes.POINTER(ctypes.POINTER(ctypes.c_int)),
        ctypes.POINTER(u32),
    ]
    lib.vm_deallocate.argtypes = [u32, vp, ctypes.c_size_t]
    lib.host_statistics64.argtypes = [u32, ctypes.c_int, vp, ctypes.POINTER(u32)]
    task = u32.in_dll(lib, "mach_task_self_")
    iok.IOServiceMatching.restype, iok.IOServiceMatching.argtypes = vp, [ctypes.c_char_p]
    iok.IOServiceGetMatchingServices.argtypes = [u32, vp, ctypes.POINTER(u32)]
    iok.IOIteratorNext.argtypes = iok.IOObjectRelease.argtypes = [u32]
    iok.IORegistryEntryCreateCFProperty.restype = vp
    iok.IORegistryEntryCreateCFProperty.argtypes = [u32, vp, vp, u32]
    cf.CFStringCreateWithCString.restype, cf.CFStringCreateWithCString.argtypes = (
        vp,
        [vp, ctypes.c_char_p, u32],
    )
    cf.CFDictionaryGetValue.restype, cf.CFDictionaryGetValue.argtypes = vp, [vp, vp]
    cf.CFNumberGetValue.argtypes, cf.CFRelease.argtypes = [vp, ctypes.c_int, vp], [vp]

    def key(s):
        return cf.CFStringCreateWithCString(None, s, 0x08000100)

    stats, mem = key(b"PerformanceStatistics"), key(b"In use system memory")
    page = os.sysconf("SC_PAGE_SIZE")

    def cpu():
        """Per-core tick counters (user, system, idle, nice) from host_processor_info.

        The kernel-allocated array is freed with vm_deallocate.
        """
        n, info, cnt = u32(), ctypes.POINTER(ctypes.c_int)(), u32()
        if lib.host_processor_info(
            lib.mach_host_self(), 2, ctypes.byref(n), ctypes.byref(info), ctypes.byref(cnt)
        ):
            raise OSError("host_processor_info failed")
        v = [info[i] & 0xFFFFFFFF for i in range(cnt.value)]  # per core: user, system, idle, nice
        lib.vm_deallocate(task.value, ctypes.cast(info, vp), cnt.value * 4)
        return v

    def ram():
        """Bytes in use: all pages minus free (incl. speculative) and inactive ones."""
        buf, cnt = (u32 * 40)(), u32(38)
        if lib.host_statistics64(lib.mach_host_self(), 4, buf, ctypes.byref(cnt)):
            raise OSError("host_statistics64 failed")
        return (
            os.sysconf("SC_PHYS_PAGES") - buf[0] - buf[2]
        ) * page  # free_count (incl. speculative) + inactive

    def num(d, k):
        """Integer value of key `k` in the CoreFoundation dictionary `d`; 0 when absent."""
        x, v = ctypes.c_int64(), cf.CFDictionaryGetValue(d, k)
        if v:
            cf.CFNumberGetValue(v, 4, ctypes.byref(x))
        return x.value

    def gpu_mem():
        """Bytes of memory the GPU has in use; 0 when none.

        The value is "In use system memory" of the first IOAccelerator.
        """
        it, found = u32(), []
        iok.IOServiceGetMatchingServices(
            0, iok.IOServiceMatching(b"IOAccelerator"), ctypes.byref(it)
        )
        while e := iok.IOIteratorNext(it.value):
            d = iok.IORegistryEntryCreateCFProperty(e, stats, None, 0)
            if d:
                found.append(num(d, mem))
                cf.CFRelease(d)
            iok.IOObjectRelease(e)
        iok.IOObjectRelease(it.value)
        return found[0] if found else 0

    return cpu, ram, gpu_mem


def gpu_activity():
    """A function that returns the GPU's active time.

    The value is in % of the time since its previous call (the first call: since this one). Source:
    IOReport "GPU Stats" / "GPU Performance States" / GPUPH, the cumulative time the GPU spent in
    each power state (OFF, P1..P15); active = not OFF. This is what `powermetrics` reports as "GPU
    HW active residency".

    Why not IOKit "Device Utilization %": it is the activity of the last few tens of ms, and reads
    by different processes disturb each other (measured on an M4 Pro with a Metal load of known
    duty: one read per second showed ~95 % for a ~22 % load, and two readers every 20 ms read 5-11 %
    vs 14-33 %). Residency counters only accumulate, so every bit of work in the interval counts and
    other readers cannot change what we see. They count the GPU as active while it stays powered
    between bursts (measured: a 30 % duty load of 30 ms bursts reads ~46 %), never less than the
    work done. Raises OSError when this macOS does not publish the channel.
    """
    import ctypes  # local: macOS only, as in mac_readers

    vp, u64 = ctypes.c_void_p, ctypes.c_uint64
    cf = ctypes.CDLL("/System/Library/Frameworks/CoreFoundation.framework/CoreFoundation")
    ior = ctypes.CDLL("/usr/lib/libIOReport.dylib")  # in the dyld shared cache, not on disk
    cf.CFStringCreateWithCString.restype = vp
    cf.CFStringCreateWithCString.argtypes = [vp, ctypes.c_char_p, ctypes.c_uint32]
    cf.CFStringGetCString.argtypes = [vp, ctypes.c_char_p, ctypes.c_long, ctypes.c_uint32]
    cf.CFDictionaryGetValue.restype, cf.CFDictionaryGetValue.argtypes = vp, [vp, vp]
    cf.CFDictionaryCreateMutableCopy.restype, cf.CFDictionaryCreateMutableCopy.argtypes = (
        vp,
        [vp, ctypes.c_long, vp],
    )
    cf.CFArrayGetCount.restype, cf.CFArrayGetCount.argtypes = ctypes.c_long, [vp]
    cf.CFArrayGetValueAtIndex.restype, cf.CFArrayGetValueAtIndex.argtypes = vp, [vp, ctypes.c_long]
    cf.CFRelease.argtypes = [vp]
    ior.IOReportCopyChannelsInGroup.restype = vp
    ior.IOReportCopyChannelsInGroup.argtypes = [vp, vp, u64, u64, u64]
    ior.IOReportCreateSubscription.restype = vp
    ior.IOReportCreateSubscription.argtypes = [vp, vp, ctypes.POINTER(vp), u64, vp]
    ior.IOReportCreateSamples.restype, ior.IOReportCreateSamples.argtypes = vp, [vp, vp, vp]
    ior.IOReportCreateSamplesDelta.restype, ior.IOReportCreateSamplesDelta.argtypes = (
        vp,
        [vp, vp, vp],
    )
    ior.IOReportChannelGetChannelName.restype, ior.IOReportChannelGetChannelName.argtypes = vp, [vp]
    ior.IOReportStateGetCount.restype, ior.IOReportStateGetCount.argtypes = ctypes.c_int, [vp]
    ior.IOReportStateGetNameForIndex.restype, ior.IOReportStateGetNameForIndex.argtypes = (
        vp,
        [vp, ctypes.c_int],
    )
    ior.IOReportStateGetResidency.restype, ior.IOReportStateGetResidency.argtypes = (
        ctypes.c_int64,
        [vp, ctypes.c_int],
    )

    def cfstr(text):
        return cf.CFStringCreateWithCString(None, text.encode(), 0x08000100)  # UTF-8

    def text(ref):
        buf = ctypes.create_string_buffer(64)
        return (
            buf.value.decode() if ref and cf.CFStringGetCString(ref, buf, 64, 0x08000100) else None
        )

    channels = ior.IOReportCopyChannelsInGroup(
        cfstr("GPU Stats"), cfstr("GPU Performance States"), 0, 0, 0
    )
    if not channels:
        raise OSError("IOReport has no GPU Performance States channel on this macOS")
    wanted, subscribed = cf.CFDictionaryCreateMutableCopy(None, 0, channels), vp()
    sub = ior.IOReportCreateSubscription(None, wanted, ctypes.byref(subscribed), 0, None)
    if not sub:
        raise OSError("IOReport subscription to the GPU Performance States failed")
    key = cfstr("IOReportChannels")

    def active(delta):
        """(active, total) residency of the GPUPH channel in a delta sample."""
        arr = cf.CFDictionaryGetValue(delta, key)
        for i in range(cf.CFArrayGetCount(arr) if arr else 0):
            ch = cf.CFArrayGetValueAtIndex(arr, i)
            if text(ior.IOReportChannelGetChannelName(ch)) == "GPUPH":
                states = [
                    (
                        text(ior.IOReportStateGetNameForIndex(ch, k)),
                        ior.IOReportStateGetResidency(ch, k),
                    )
                    for k in range(ior.IOReportStateGetCount(ch))
                ]
                total = sum(r for _, r in states)
                return total - sum(r for name, r in states if name == "OFF"), total
        raise OSError("IOReport sample has no GPUPH channel")

    last = [ior.IOReportCreateSamples(sub, subscribed, None)]

    def since_last():
        cur = ior.IOReportCreateSamples(sub, subscribed, None)
        delta = ior.IOReportCreateSamplesDelta(last[0], cur, None)
        try:
            busy, total = active(delta)
        finally:
            cf.CFRelease(delta)
            cf.CFRelease(last[0])
            last[0] = cur
        return 100.0 * busy / total if total else 0.0

    return since_last


def darwin(a):
    """Generator like `linux` for macOS.

    The GPU shares the machine's memory, so its vram_total is the RAM size.
    """
    total = os.sysconf("SC_PHYS_PAGES") * os.sysconf("SC_PAGE_SIZE")
    cpu, ram, gpu_mem = mac_readers()
    gpu_active = gpu_activity()
    model = re.search(
        r'"model" = "([^"]*)"', out("ioreg -r -d 1 -c IOAccelerator")
    )  # the only spawn, once
    name = model.group(1) if model else "Apple GPU"
    prev = cpu()
    while True:
        time.sleep(a.interval)
        cur = cpu()
        d = [(y - x) & 0xFFFFFFFF for x, y in zip(prev, cur)]
        busy, idle = sum(d) - sum(d[2::4]), sum(d[2::4])
        prev = cur
        yield (
            {
                "pct": round(100.0 * busy / (busy + idle), 1) if busy + idle else 0.0,
                "n": os.cpu_count(),
            },
            (ram(), total),
            [
                {
                    "i": 0,
                    "name": name,
                    "util": round(gpu_active(), 1),
                    "vram_used": gpu_mem(),
                    "vram_total": total,
                }
            ],
        )


MEDIA_EXT = {"png", "jpg", "jpeg", "gif", "svg", "webp", "mp4", "webm", "mov"}
MEDIA_MAX = 200 << 20
PRINT = threading.Lock()


def emit(obj):
    """Print one JSON line.

    The lock keeps lines from the metrics loop and the media watcher from interleaving.
    """
    with PRINT:
        print(json.dumps(obj), flush=True)


def watch(folder, every=1.0):
    """Poll `folder` and emit {"media": {name, size, mtime}} for each new or changed media file.

    A file is emitted once it has stopped changing (same size and mtime on two polls). Top-level
    files only; files over 200 MB are skipped.
    """
    sent, last = {}, {}
    while True:
        try:
            names = os.listdir(folder)
        except OSError:
            names = []
        for n in sorted(names):
            if n.startswith(".") or n.rpartition(".")[2].lower() not in MEDIA_EXT:
                continue
            try:
                st = os.stat(os.path.join(folder, n))
            except OSError:
                continue
            key = (st.st_size, st.st_mtime)
            is_regular_file = stat.S_ISREG(st.st_mode)
            unchanged_since_last_poll = (
                last.get(n) == key
            )  # a file still being written is announced once it settles
            if (
                is_regular_file
                and st.st_size <= MEDIA_MAX
                and unchanged_since_last_poll
                and sent.get(n) != key
            ):
                sent[n] = key
                emit({"media": {"name": n, "size": st.st_size, "mtime": st.st_mtime}})
            last[n] = key
        time.sleep(every)


def main():
    """Entry point: parse arguments.

    It starts the media watcher if asked, then prints one metrics line per interval until killed (or
    after --count lines).
    """
    ap = argparse.ArgumentParser()
    ap.add_argument("--interval", type=float, default=1.0)
    ap.add_argument("--count", type=int, default=0, help="stop after N lines (0 = forever)")
    ap.add_argument(
        "--os",
        choices=("linux", "darwin"),
        default="darwin" if sys.platform == "darwin" else "linux",
    )
    ap.add_argument("--proc", default="/proc")
    ap.add_argument("--nvidia-smi", default="nvidia-smi")
    ap.add_argument(
        "--watch", help="also emit a media line for each new image/video file in this directory"
    )
    a = ap.parse_args()
    if a.watch:
        threading.Thread(target=watch, args=(a.watch,), daemon=True).start()
    for sig in (signal.SIGTERM, signal.SIGHUP):  # exit through atexit so reader groups are stopped
        signal.signal(sig, lambda *_: sys.exit(0))
    for k, (cpu, (used, total), gpus) in enumerate((linux if a.os == "linux" else darwin)(a), 1):
        emit({"t": time.time(), "cpu": cpu, "ram": {"used": used, "total": total}, "gpus": gpus})
        if k == a.count:
            break


if __name__ == "__main__":
    main()
