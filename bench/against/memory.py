"""The most memory a compiler uses for a check and a debug build: memory.py <program> <work dir> <name>=<compiler> ...

The largest working set (resident set) and, on Windows, the most committed: a stack that is only reserved is in
neither. Each is run three times; the least is shown, as what another run adds is not the compiler's."""
import os, subprocess, sys
from pathlib import Path

PROGRAM, WORK = Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve()


def peaks(args):
    p = subprocess.Popen(args, cwd=PROGRAM.parent, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, env={**os.environ, "VELT_CACHE_WARM": "off", "VELT_BUILD_STAMP": "off", "VELT_CHECK_KEEP": "never"})
    if os.name != "nt":
        err = p.stderr.read()
        _, code, used = os.wait4(p.pid, 0)
        assert code == 0, err
        return used.ru_maxrss // (1024 if sys.platform != "darwin" else 1 << 20), 0
    import ctypes
    from ctypes import wintypes

    class Counters(ctypes.Structure):
        _fields_ = [("cb", wintypes.DWORD), ("PageFaultCount", wintypes.DWORD)] + [
            (n, ctypes.c_size_t)
            for n in ("PeakWorkingSetSize", "WorkingSetSize", "QuotaPeakPagedPoolUsage", "QuotaPagedPoolUsage", "QuotaPeakNonPagedPoolUsage", "QuotaNonPagedPoolUsage", "PagefileUsage", "PeakPagefileUsage")
        ]

    err = p.stderr.read()
    assert p.wait() == 0, err
    c = Counters()
    c.cb = ctypes.sizeof(c)
    ask = ctypes.WinDLL("kernel32").K32GetProcessMemoryInfo
    ask.argtypes = [wintypes.HANDLE, ctypes.POINTER(Counters), wintypes.DWORD]
    assert ask(int(p._handle), ctypes.byref(c), c.cb)
    return c.PeakWorkingSetSize >> 20, c.PeakPagefileUsage >> 20


WORK.mkdir(parents=True, exist_ok=True)
print("| compiler | | most in use, MB | most committed, MB |\n|---|---|---:|---:|")
for name, velt in (a.split("=", 1) for a in sys.argv[3:]):
    for command in ("check", "build"):
        args = [str(Path(velt).resolve()), command, PROGRAM.name] + (["-o", str(WORK / "program.exe")] if command == "build" else [])
        runs = [peaks(args) for _ in range(3)]
        print(f"| {name} | {command} | {min(r[0] for r in runs)} | {min(r[1] for r in runs) or '-'} |", flush=True)
