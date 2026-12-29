#!/usr/bin/env python3
"""A debug build by the clock, installed toolchains side by side: the whole, by stage, by function.

    edit_clock.py clock  <rounds> <programs> <name>=<toolchain dir>...
    edit_clock.py stages <rounds> <programs> <name>=<toolchain dir>...
    edit_clock.py probes <rounds> <program>  <name>=<toolchain dir> <unstripped velt> <functions.txt>

A toolchain is what `scripts/package.sh` makes, a release's package or an installed one. Programs:
readFile, regex, hello, or paths, with commas between. STATE says what is there before each build:
edit (the default: warmed, built before, one line changed), warm (just warmed), cold (an empty home).
Name the first toolchain twice (a=dir a2=dir): the two rows' difference is what the clock can't tell.

- `clock`: median (best) wall ms, user and system ms, peak memory; the sides in random order.
- `stages`: what `-v` and VELT_SEMA_TIMINGS print, each side's trimmed mean (median): the means of the
  stages, "not in a stage" and "outside total" add up to "WALL -v". "WALL plain" is a build without
  the two switches, right before.
- `probes` (Linux, root): when functions of the compiler are entered and left, by uprobes. The
  unstripped velt is target/release/velt of the same packaging (the same build id is checked);
  functions.txt has one demangled name a line, as `nm -C` shows them; inlined ones are named and left
  out. Probes cost time: read shares, not sums.

Needs a machine that does nothing else. WORK (default /tmp/velt-clock) holds homes, programs, outputs.
What a toolchain starts in the background is waited for before the next build.
"""
import collections, ctypes, glob, mmap, os, random, re, shutil, statistics as st, struct, subprocess, sys, time

WORK = os.environ.get("WORK", "/tmp/velt-clock")
STATE = os.environ.get("STATE", "edit")
PROGRAMS = {
    "readFile": 'import { readFile } from "velt/fs";\nconst text = await readFile("a.txt");\nconsole.log(text);\n',
    "regex": 'const text = "the year 2024 and 1999";\nconst years = text.match(/\\d{4}/g);\n'
             'console.log(years);\nconsole.log(text.replace(/\\d+/g, "N"));\n',
    "hello": 'console.log("hello");\n',
}


def text_of(program):
    return PROGRAMS[program] if program in PROGRAMS else open(program).read()


def env(side, **more):
    home = f"{WORK}/home-{side}"
    kept = {k: os.environ[k] for k in ("VELT_ZIG",) if k in os.environ}
    return {"PATH": "/usr/bin:/bin", "LANG": "C.UTF-8", "HOME": home, "VELT_HOME": home + "/velt",
            "TMPDIR": WORK + "/tmp", **kept, **more}


def idle(root):
    """Waits until no process of the toolchain runs."""
    end = time.time() + 600
    while True:
        busy = False
        for p in filter(str.isdigit, os.listdir("/proc")):
            try:
                busy |= os.readlink(f"/proc/{p}/exe").startswith(root + "/")
            except OSError:
                pass
        if not busy:
            return
        if time.time() > end:
            sys.exit(f"{root}: still running after ten minutes")
        time.sleep(0.05)


def warm(side, root):
    """A warmed home; a copy of it is kept for STATE=warm."""
    home = env(side)["HOME"]
    shutil.rmtree(home, ignore_errors=True)
    os.makedirs(home)
    ran = subprocess.run([root + "/bin/velt", "cache", "warm"], env=env(side), capture_output=True, text=True)
    if ran.returncode:
        sys.exit(f"{side}: velt cache warm: {ran.stderr}")
    idle(root)
    shutil.rmtree(home + ".kept", ignore_errors=True)
    shutil.copytree(home, home + ".kept", symlinks=True)


def build(side, root, program, mark, flags=(), **more):
    """One build after an edit: wall ms, user ms, system ms, peak MB, what it printed."""
    name = os.path.basename(program).removesuffix(".velt")
    path, out = f"{WORK}/{name}-{side}.velt", f"{WORK}/{name}-{side}.out"
    if STATE != "edit":
        home = env(side)["HOME"]
        shutil.rmtree(home, ignore_errors=True)
        if STATE == "warm":
            shutil.copytree(home + ".kept", home, symlinks=True)
        else:
            os.makedirs(home)
        for f in glob.glob(glob.escape(out) + "*"):
            (shutil.rmtree if os.path.isdir(f) else os.remove)(f)
    text = text_of(program)
    at = text.rindex("\nconsole.log(") + 1 if "\nconsole.log(" in text else text.index("console.log(")
    with open(path, "w") as f:
        f.write(f'{text[:at]}console.log("{mark}"); {text[at:]}')
    with open(f"{WORK}/said", "w+") as said:
        start = time.perf_counter()
        p = subprocess.Popen([root + "/bin/velt", "build", *flags, path, "-o", out], cwd=WORK,
                             env=env(side, **more), stdout=said, stderr=said)
        _, status, used = os.wait4(p.pid, 0)
        ms = (time.perf_counter() - start) * 1000
        p.returncode = status
        said.seek(0)
        words = said.read()
    if status:
        sys.exit(f"{side}: {program}: {words[-2000:]}")
    return ms, used.ru_utime * 1000, used.ru_stime * 1000, used.ru_maxrss / 1024, words


def in_random_order(sides, rounds):
    """Two rounds that don't count when what is built before matters, then `rounds`."""
    for r in range(-2 if STATE == "edit" else 0, rounds):
        for side in random.sample(list(sides), len(sides)):
            yield r, side


def clock(sides, rounds, program):
    rows = {s: [] for s in sides}
    for r, s in in_random_order(sides, rounds):
        v = build(s, sides[s], program, f"{r} {time.time()}")
        if r >= 0:
            rows[s].append(v[:4])
    first = st.median(v[0] for v in rows[next(iter(sides))])
    for s in sides:
        ms, user, system, peak = (st.median(v[i] for v in rows[s]) for i in range(4))
        print(f"{STATE} {program:10} {s:10} {ms:7.1f} ({min(v[0] for v in rows[s]):.0f}) {(ms / first - 1) * 100:+5.0f} %"
              f"  user {user:6.1f}  system {system:5.1f}  peak {peak:4.0f} MB", flush=True)


STAGES = ("stamp", "parse", "sema", "lower", "verify", "std cache", "optimize", "function keys", "compile",
          "codegen", "write", "link")


def trimmed(v):
    v = sorted(v)
    k = len(v) // 5
    return st.mean(v[k:len(v) - k])


def stages(sides, rounds, program):
    seen = {s: collections.defaultdict(list) for s in sides}
    for r, s in in_random_order(sides, rounds):
        plain = build(s, sides[s], program, f"a{r} {time.time()}")[0]
        ms, *_, said = build(s, sides[s], program, f"b{r} {time.time()}", ("-v",), VELT_SEMA_TIMINGS="1")
        start = time.perf_counter()
        subprocess.run([sides[s] + "/bin/velt", "--version"], env=env(s), capture_output=True)
        start = (time.perf_counter() - start) * 1000
        if r < 0:
            continue
        one = collections.Counter()
        for n, v in re.findall(r"^velt: ([a-z][a-z ()/-]*?)\s+([\d.]+) ms", said, re.M):
            one[n] += float(v)
        total = one.pop("total")
        # The passes are printed twice: in order, and summed.
        for n, v in re.findall(r"^velt-sema:\s+([^\n]*?)\s+([\d.]+) ms", said.split("velt-sema: totals", 1)[1], re.M):
            one["  in sema: " + n] += float(v)
        one["  in sema: outside its round"] = one["  in sema: check"] - one["  in sema: round: first"]
        one["not in a stage"] = total - sum(one[n] for n in STAGES)
        one["outside total"] = ms - total
        one["WALL -v"], one["WALL plain"], one["velt --version"] = ms, plain, start
        for n, v in one.items():
            seen[s][n].append(v)
    print(f"{STATE} {program}: trimmed mean (median), ms: {' | '.join(sides)}")
    for n in dict.fromkeys(n for s in sides for n in seen[s]):
        row = [seen[s][n] + [0] * (rounds - len(seen[s][n])) for s in sides]
        means = [trimmed(v) for v in row]
        if max(means) >= 0.4:
            print(f"  {n:46}" + "".join(f"{m:8.1f} ({st.median(v):.1f})" for m, v in zip(means, row))
                  + f"   {means[-1] - means[0]:+.1f}", flush=True)


def build_id(path):
    said = subprocess.run(["readelf", "-n", path], capture_output=True, text=True).stdout
    return re.search(r"Build ID: (\w+)", said)[1]


def probes(sides, rounds, program, unstripped, wanted):
    (side, root), = sides.items()
    binary = root + "/bin/veltc"
    if build_id(binary) != build_id(unstripped):
        sys.exit(f"{unstripped} is not what {binary} was made from")
    said = subprocess.run(["readelf", "-lW", binary], capture_output=True, text=True).stdout
    loads = [[int(q[i], 16) for i in (1, 2, 4)] for q in map(str.split, said.splitlines()) if q[:1] == ["LOAD"]]
    names = list(dict.fromkeys(l.strip() for l in open(wanted) if l.strip()))
    at = {}
    for line in subprocess.run(["nm", "-C", unstripped], capture_output=True, text=True).stdout.splitlines():
        q = line.split(" ", 2)
        if len(q) == 3 and q[0] and q[1] in "tT" and q[2] in names:
            v = int(q[0], 16)
            at[q[2]] = next(v - addr + off for off, addr, size in loads if addr <= v < addr + size)
    print("inlined, no probe:", ", ".join(n for n in names if n not in at) or "none")
    libc, path, pages = ctypes.CDLL(None, use_errno=True), ctypes.create_string_buffer(binary.encode()), 256
    kind = int(open("/sys/bus/event_source/devices/uprobe/type").read())
    rings, who, read_to = [], {}, []
    # Of every process, one ring a processor: a probe that threads inherit reads its path in the
    # child's memory, and the build fails to start a thread.
    for cpu in range(os.cpu_count()):
        lead = None
        for n in at:
            for leaves in (0, 1):
                a = bytearray(136)   # size, type, config: leaving; every hit; sample TID, TIME, ID; read ID
                struct.pack_into("IIQQQQQ", a, 0, kind, 136, leaves, 1, 0x2 | 0x4 | 0x40, 0x4, 0)
                struct.pack_into("QQ", a, 56, ctypes.addressof(path), at[n])
                fd = libc.syscall(298, (ctypes.c_char * 136).from_buffer(a), -1, cpu, -1, 0)
                if fd < 0:
                    sys.exit(f"{n}: {os.strerror(ctypes.get_errno())}")
                ident = ctypes.c_uint64()
                libc.ioctl(fd, 0x80082407, ctypes.byref(ident))
                who[ident.value] = (n, leaves)
                if lead is None:
                    lead = fd
                    rings.append(mmap.mmap(fd, (pages + 1) * 4096))
                    read_to.append(0)
                elif libc.ioctl(fd, 0x2405, lead):
                    sys.exit("the probes can't share a ring")
    size, runs = pages * 4096, []
    for r in range(-2, rounds):
        ms = build(side, root, program, f"{r} {time.time()}")[0]
        events = []
        for i, ring in enumerate(rings):
            head, = struct.unpack_from("Q", ring, 1024)
            if head - read_to[i] > size:
                sys.exit("more hits than the ring holds: leave out what is called most")
            data = ring[4096:4096 + size] * 2
            while read_to[i] < head:
                p = read_to[i] % size
                what, _, length = struct.unpack_from("IHH", data, p)
                if what == 9:
                    pid, _, when, ident = struct.unpack_from("IIQQ", data, p + 8)
                    events.append((when, *who[ident], pid))
                read_to[i] += length
            struct.pack_into("Q", ring, 1032, head)
        events.sort()
        if r < 0:
            continue
        zero, build_pid = events[0][0], events[0][3]   # not what the build starts in the background
        one = {"(the whole build)": (0, ms, ms, 1)}
        for n in at:
            enter = [e[0] for e in events if e[1] == n and not e[2] and e[3] == build_pid]
            leave = [e[0] for e in events if e[1] == n and e[2] and e[3] == build_pid]
            if enter and len(enter) == len(leave):
                one[n] = ((enter[0] - zero) / 1e6, (leave[-1] - zero) / 1e6, (sum(leave) - sum(enter)) / 1e6, len(enter))
        runs.append(one)
    rows = [(n, *(st.median(o[n][i] for o in runs if n in o) for i in range(4))) for n in dict.fromkeys(n for o in runs for n in o)]
    print("first entered .. last left, ms inside, times (a function that calls itself counts its inner calls again)")
    for n, a, b, inside, times in sorted(rows, key=lambda row: row[1]):
        print(f"{a:7.1f} .. {b:7.1f} {inside:7.1f}  x{times:<6.0f} {n}")


def main():
    if len(sys.argv) < 5 or sys.argv[1] not in ("clock", "stages", "probes") or STATE not in ("edit", "warm", "cold"):
        sys.exit(__doc__)
    what, rounds, programs, *rest = sys.argv[1:]
    sides = {n: os.path.realpath(d) for n, d in (a.split("=", 1) for a in rest if "=" in a)}
    os.makedirs(WORK + "/tmp", exist_ok=True)
    with open(WORK + "/a.txt", "w") as f:
        f.write("a line\nanother\n")
    random.seed(7)
    for side, root in sides.items():
        warm(side, root)
    for program in programs.split(","):
        if what == "probes":
            probes(sides, int(rounds), program, *[a for a in rest if "=" not in a])
        else:
            (clock if what == "clock" else stages)(sides, int(rounds), program)


if __name__ == "__main__":
    main()
