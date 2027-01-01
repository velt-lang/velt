"""Read-only std file cost for Velt #7066. Run python3 -B std-key-reads.py /path/to/std .
No compiler or package required. Use the same checkout (68ad4c4373 or
42c0680c63) on each OS, with LF files. A separate command per machine.
The first read pass follows a directory listing. The OS caches are not flushed.
This measures file work only, without hashing, decoding, or a Velt build.
"""
import os
import platform
import random
import statistics
import sys
import time

root = os.path.abspath(sys.argv[1])
flags = os.O_RDONLY | getattr(os, "O_BINARY", 0)

def listing(path):
    names = []
    with os.scandir(path) as entries:
        for entry in sorted(entries, key=lambda e: e.name):
            if entry.is_symlink() or entry.name.startswith("."):
                raise RuntimeError("expected an unmodified std tree: " + entry.path)
            if entry.is_dir():
                names.extend(listing(entry.path))
            elif entry.name.endswith(".velt") and not entry.name.endswith(".test.velt"):
                if entry.path != os.path.join(root, "imports.velt"):
                    st = entry.stat()
                    names.append((entry.path, st.st_size, st.st_mtime_ns))
    return names

def read_all(stats=False):
    for path, size, stamp in files:
        if stats:
            before = os.stat(path)
        fd = os.open(path, flags)
        try:
            data = os.read(fd, size + 1)
        finally:
            os.close(fd)
        if len(data) != size:
            raise OSError("file length changed or short read")
        if stats:
            after = os.stat(path)
            if not before.st_mtime_ns == stamp == after.st_mtime_ns or not before.st_size == size == after.st_size:
                raise OSError("changed: " + path)

def timed(f):
    start = time.perf_counter_ns()
    result = f()
    return (time.perf_counter_ns() - start) / 1e6, result

ms, files = timed(lambda: listing(root))
if not files:
    raise RuntimeError("no std files under " + root)
print(platform.system(), platform.machine(), platform.python_version(),
      "sources", len(files), "bytes", sum(f[1] for f in files))
print("first listing ms %.3f, first open/read/close ms %.3f" % (ms, timed(read_all)[0]))
runs = dict(listing=lambda: listing(root), read=read_all, copy=read_all,
            stat_read_stat=lambda: read_all(True))
rows = {k: [] for k in runs}
rng = random.Random(7066)
for i in range(15):
    for k in rng.sample(list(runs), len(runs)):
        ms, value = timed(runs[k])
        if k == "listing" and files != value:
            raise OSError("std changed")
        rows[k].append(ms)
for name, row in rows.items():
    print("%s ms best %.3f median %.3f max %.3f" % (name, min(row), statistics.median(row), max(row)))

# On Windows compare the CRT loop to native read-only opens with shared access.
if os.name == "nt":
    import ctypes as c
    from ctypes import wintypes as w
    k = c.WinDLL("kernel32", use_last_error=True)
    k.CreateFileW.argtypes = [w.LPCWSTR,w.DWORD,w.DWORD,c.c_void_p,w.DWORD,w.DWORD,w.HANDLE]
    k.CreateFileW.restype = w.HANDLE
    k.ReadFile.argtypes = [w.HANDLE,c.c_void_p,w.DWORD,c.POINTER(w.DWORD),c.c_void_p]
    k.ReadFile.restype = w.BOOL
    k.CloseHandle.argtypes = [w.HANDLE]
    k.CloseHandle.restype = w.BOOL
    buf = c.create_string_buffer(1 + max(a[1] for a in files))
    n = w.DWORD()
    def native():
        for path, size, stamp in files:
            h = k.CreateFileW(path,0x80000000,7,None,3,0x80,None)
            if h == c.c_void_p(-1).value:
                raise c.WinError(c.get_last_error())
            try:
                if not k.ReadFile(h,buf,size+1,c.byref(n),None):
                    raise c.WinError(c.get_last_error())
                if n.value != size:
                    raise OSError("file length changed or short read")
            finally:
                k.CloseHandle(h)
    sample = [timed(native)[0] for i in range(15)]
    print("native (after the above) ms best %.3f median %.3f max %.3f" %
          (min(sample), statistics.median(sample), max(sample)))
