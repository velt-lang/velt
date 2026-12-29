#!/usr/bin/env python3
"""Where a debug build after an edit touches memory, or spends time, with symbols. Linux, root, no perf.

    edit_samples.py faults|time <program> <toolchain dir> [<unstripped velt>]

`faults`: every page fault: by thread, by what was touched, by the code that touched it. `time`: a sample
each 0.2 ms: kernel and user, by thread, by function. Programs, WORK, VELT_ZIG: as edit_clock.py. The
unstripped velt is target/release/velt of the same packaging (its build id is compared); without it the
compiler's own functions have no names. In a stripped library (libc, ld-linux) a name is only the
nearest exported one, and mostly wrong. ENV="A=1 B=2" adds variables for the build looked at, such as
MIMALLOC_ALLOW_THP=0. One build is one sample of a scattering thing: take several.
"""
import bisect, collections, ctypes, mmap, os, re, struct, subprocess, sys, time

import edit_clock as clock

SIDE, PAGE, PAGES = "samples", 4096, 4096


def record(what, program, root):
    """Runs one build and gives its samples, its mappings by process and its threads' names."""
    path, out = f"{clock.WORK}/s-{SIDE}.velt", f"{clock.WORK}/s-{SIDE}.out"
    text = clock.text_of(program)
    at = text.rindex("\nconsole.log(") + 1 if "\nconsole.log(" in text else text.index("console.log(")
    with open(path, "w") as f:
        f.write(f'{text[:at]}console.log("{time.time()}"); {text[at:]}')
    more = dict(v.split("=", 1) for v in os.environ.get("ENV", "").split())
    go, started = os.pipe()
    pid = os.fork()
    if pid == 0:
        os.read(go, 1)
        null = os.open("/dev/null", os.O_WRONLY)
        os.dup2(null, 1)
        os.dup2(null, 2)
        os.chdir(clock.WORK)
        os.execve(root + "/bin/velt", ["velt", "build", path, "-o", out], clock.env(SIDE, **more))
    libc, rings = ctypes.CDLL(None, use_errno=True), []
    kind, config, period = (1, 2, 1) if what == "faults" else (1, 0, 200000)
    # Disabled until the exec, inherited by threads and children; with mappings and names.
    flags = 1 | 2 | 1 << 12 | 1 << 8 | 1 << 9 | 1 << 23
    for cpu in range(os.cpu_count()):
        a = bytearray(136)
        struct.pack_into("IIQQQQQ", a, 0, kind, 136, config, period, 0x1 | 0x2 | 0x4 | 0x8, 0, flags)
        fd = libc.syscall(298, (ctypes.c_char * 136).from_buffer(a), pid, cpu, -1, 0)
        if fd < 0:
            sys.exit(f"perf_event_open: {os.strerror(ctypes.get_errno())}")
        rings.append(mmap.mmap(fd, (PAGES + 1) * PAGE))
    os.write(started, b"x")
    if os.waitpid(pid, 0)[1]:
        sys.exit("the build fails")
    time.sleep(0.3)
    samples, maps, names = [], collections.defaultdict(list), {}
    for ring in rings:
        head, = struct.unpack_from("Q", ring, 1024)
        size, p = PAGES * PAGE, 0
        if head > size:
            print("some samples are lost:", head - size, "bytes")
        data = ring[PAGE:PAGE + size]
        while p < min(head, size):
            record_kind, _, length = struct.unpack_from("IHH", data, p)
            body = data[p + 8:p + length]
            if record_kind == 9:
                ip, process, thread, _, address = struct.unpack_from("QIIQQ", body)
                samples.append((ip, process, thread, address))
            elif record_kind == 10:
                process, _, address, size_, offset = struct.unpack_from("IIQQQ", body)
                maps[process].append((address, size_, offset, body[64:].split(b"\0")[0].decode(errors="replace")))
            elif record_kind == 3:
                process, thread = struct.unpack_from("II", body)
                names[thread] = body[8:].split(b"\0")[0].decode(errors="replace")
            if not length:
                break
            p += length
    return samples, maps, names


class Symbols:
    def __init__(self, compiler, unstripped):
        self.instead, self.files = {compiler: unstripped} if unstripped else {}, {}
        rows = [l.split() for l in open("/proc/kallsyms")]
        self.kernel = sorted((int(q[0], 16), q[2]) for q in rows if q[1] in "tT" and int(q[0], 16))

    def of(self, path):
        if path not in self.files:
            real = self.instead.get(path, path)
            said = subprocess.run(["nm", "-C", *(["-D"] if ".so" in real else []), real], capture_output=True, text=True).stdout
            rows = [l.split(" ", 2) for l in said.splitlines()]
            code = sorted((int(q[0], 16), q[2]) for q in rows if len(q) == 3 and q[0] and q[1] in "tTwW")
            said = subprocess.run(["readelf", "-lW", real], capture_output=True, text=True).stdout
            loads = [[int(q[i], 16) for i in (1, 2, 4)] for q in map(str.split, said.splitlines()) if q[:1] == ["LOAD"]]
            self.files[path] = code, loads
        return self.files[path]

    def name(self, maps, ip):
        if ip >> 63:
            i = bisect.bisect_right(self.kernel, (ip, "\x7f")) - 1
            return "kernel " + (self.kernel[i][1] if i >= 0 else "?")
        for address, size, offset, path in reversed(maps):
            if address <= ip < address + size:
                code, loads = self.of(path)
                at = ip - address + offset
                for off, virtual, length in loads:
                    if off <= at < off + length:
                        i = bisect.bisect_right(code, (at - off + virtual, "\x7f")) - 1
                        return os.path.basename(path) + " " + (code[i][1][:110] if i >= 0 else "?")
                return os.path.basename(path)
        return "?"


def main():
    if len(sys.argv) < 4 or sys.argv[1] not in ("faults", "time"):
        sys.exit(__doc__)
    what, program, root = sys.argv[1], sys.argv[2], os.path.realpath(sys.argv[3])
    unstripped = sys.argv[4] if len(sys.argv) > 4 else None
    compiler = root + "/bin/veltc"
    if unstripped and clock.build_id(compiler) != clock.build_id(unstripped):
        sys.exit(f"{unstripped} is not what {compiler} was made from")
    os.makedirs(clock.WORK + "/tmp", exist_ok=True)
    with open(clock.WORK + "/a.txt", "w") as f:
        f.write("a line\nanother\n")
    if not os.path.isdir(clock.env(SIDE)["HOME"]):
        clock.warm(SIDE, root)
    for _ in range(3):   # the first two are not looked at: they fill the caches
        samples, maps, names = record(what, program, root)
        clock.idle(root)
    symbols = Symbols(compiler, unstripped)
    thread = lambda s: re.sub(r"[-\d]+$", "", names.get(s[2], "?"))
    count = collections.Counter
    if what == "faults":
        area = lambda s: next((os.path.basename(p) for a, n, _, p in reversed(maps[s[1]]) if a <= s[3] < a + n), "memory")
        print(len(samples), "page faults")
        print("by thread:", *(f"{k} {v}," for k, v in count(map(thread, samples)).most_common(9)))
        print("by what was touched:", *(f"{k} {v}," for k, v in count(map(area, samples)).most_common(9)))
        for k, v in count(symbols.name(maps[s[1]], s[0]) for s in samples).most_common(30):
            print(f"{v:7} {k}")
    else:
        kernel = [s for s in samples if s[0] >> 63]
        print(f"kernel {len(kernel) * .2:.1f} ms, user {(len(samples) - len(kernel)) * .2:.1f} ms")
        print("kernel by thread:", *(f"{k} {v * .2:.1f}," for k, v in count(map(thread, kernel)).most_common(9)))
        for title, of in (("kernel", kernel), ("user", [s for s in samples if not s[0] >> 63])):
            print(title)
            for k, v in count(symbols.name(maps[s[1]], s[0]) for s in of).most_common(25):
                print(f"{v * .2:7.1f} ms {k}")


if __name__ == "__main__":
    main()
