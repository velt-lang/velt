"""Trial only: per compiler, the longest chain of method calls that checks, and time and memory of a small check.
trial_depth.py <name>=<velt> ..."""
import importlib.util, os, statistics, subprocess, sys, time
from pathlib import Path
HERE = Path(__file__).resolve().parent
spec = importlib.util.spec_from_file_location("g", HERE / "guided-build.py")
g = importlib.util.module_from_spec(spec); spec.loader.exec_module(g)

def peak(p):
    """Peak resident memory and peak committed memory, MB, of an ended process."""
    if os.name != "nt":
        return os.wait4(p.pid, 0)[2].ru_maxrss / 1024, 0
    import ctypes
    from ctypes import wintypes
    class C(ctypes.Structure):
        _fields_ = [("cb", wintypes.DWORD), ("faults", wintypes.DWORD)] + [(n, ctypes.c_size_t) for n in
                    ("peak_ws", "ws", "pp", "p", "pn", "n", "pagefile", "peak_pagefile")]
    c = C(); c.cb = ctypes.sizeof(C)
    f = ctypes.windll.kernel32.K32GetProcessMemoryInfo
    f.argtypes = [wintypes.HANDLE, ctypes.POINTER(C), wintypes.DWORD]
    p.wait()
    if not f(int(p._handle), ctypes.byref(c), c.cb):
        raise ctypes.WinError()
    return c.peak_ws / 2**20, c.peak_pagefile / 2**20

print("| compiler | longest chain of method calls (to 14,000) | longest sum | small check ms | peak resident MB | peak committed MB |\n|---|---:|---:|---:|---:|---:|")
for a in sys.argv[1:]:
    name, exe = a.split("=", 1)
    v = g.Velt(exe, g.target_dir() / "trial" / name.replace(" ", "-"), [])
    v.run("cache", "warm")
    small = v.work / "small.velt"; g.write(small, "function main() {\n  console.log(1);\n}\n")
    rows = []
    for i in range(12):
        b = time.perf_counter()
        p = subprocess.Popen([str(v.exe), "check", str(small)], env=v.env, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        rows.append((*peak(p), (time.perf_counter() - b) * 1000))
    med = [statistics.median(r[k] for r in rows[1:]) for k in range(3)]
    print(f"| {name} | {v.longest(14000)} | {v.longest(14000, ' + s')} | {med[2]:.0f} | {med[0]:.1f} | {med[1]:.1f} |", flush=True)
