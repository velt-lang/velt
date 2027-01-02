"""Debug builds of a packaged toolchain against an older release, by the clock, on any system.

    rows.py <old archive> <new archive> <work dir> [rounds]

Each side is unpacked and installed into a root of its own by scripts/install.{sh,ps1}'s layout (a launcher in
bin/, the toolchain in toolchains/<version>), warmed once, and its home is put back to that state before each
first build. Programs: hello, readfile, app.py 5000 and 20000. Sides in turn; the median and, of the rounds'
differences, the median and the quarters. The old release runs twice in each round: what lies between is noise."""
import os, random, shutil, statistics as st, subprocess, sys, tarfile, time, zipfile
from pathlib import Path

WIN = os.name == "nt"
EXE = ".exe" if WIN else ""
REPO = Path(__file__).resolve().parents[2]
OLD, NEW, WORK = (Path(a).resolve() for a in sys.argv[1:4])
ROUNDS = int(sys.argv[4]) if len(sys.argv) > 4 else 9
SIDES = {"old": OLD, "again": OLD, "new": NEW}
SMALL = {
    "hello": 'console.log("Hello, world!");\n',
    "readfile": 'import { readFile } from "velt/fs";\nconst text = await readFile("text.txt");\nconsole.log(text);\n',
    "wordfreq": (REPO / "examples/wordfreq.velt").read_text(encoding="utf-8"),
}


def unpack(archive, to):
    to.mkdir(parents=True)
    if archive.suffix == ".zip":
        zipfile.ZipFile(archive).extractall(to)
    else:
        tarfile.open(archive).extractall(to)
    return next(to.iterdir())


def install(side, archive):
    top = unpack(archive, WORK / side / "unpacked")
    version = top.name.split("-")[1]
    root = WORK / side / "root"
    (root / "toolchains").mkdir(parents=True)
    (root / "bin").mkdir()
    shutil.move(top, root / "toolchains" / version)
    shutil.copy2(root / "toolchains" / version / "bin" / f"velt-launcher{EXE}", root / "bin" / f"velt{EXE}")
    (root / "default").write_text(version + "\n")


def env(side):
    e = {k: v for k, v in os.environ.items() if not k.startswith("VELT_") or k == "VELT_ZIG"}
    home = WORK / side / "root"
    e.update(VELT_HOME=str(home), GIT_CONFIG_GLOBAL=os.devnull)
    return e


def running():
    """Processes of velt that go on in the background (the unit's maker, a warm-up)."""
    if WIN:
        listed = subprocess.run(["tasklist", "/FO", "CSV", "/NH"], capture_output=True, text=True).stdout
    else:
        listed = subprocess.run(["ps", "-axo", "comm="], capture_output=True, text=True).stdout
    return any(f'"{n}{EXE}"' in listed if WIN else f"/{n}\n" in listed + "\n" or f"\n{n}\n" in listed for n in ("veltc", "velt"))


def settle():
    began = time.time()
    while running() and time.time() - began < 300:
        time.sleep(0.2)


def run(side, args, cwd):
    velt = WORK / side / "root" / "bin" / f"velt{EXE}"
    began = time.perf_counter()
    p = subprocess.Popen([str(velt), *args], cwd=cwd, env=env(side), stdout=subprocess.PIPE, stderr=subprocess.STDOUT, stdin=subprocess.DEVNULL)
    out = p.communicate()[0]
    took = (time.perf_counter() - began) * 1000
    if p.returncode:
        sys.exit(f"{side} {args}: {p.returncode}\n{out.decode(errors='replace')[-3000:]}")
    return took


def fresh(dir):
    shutil.rmtree(dir, ignore_errors=True)
    dir.mkdir()
    return dir


def listing(top):
    found = {}
    for dir, _, files in os.walk(top):
        if "toolchains" in Path(dir).relative_to(top).parts:
            continue
        for f in files:
            path = Path(dir) / f
            s = path.stat()
            found[path.relative_to(top)] = (s.st_size, s.st_mtime_ns)
    return found


def restore(side):
    home, keep = WORK / side / "root", WORK / side / "keep"
    now, then = listing(home), listing(keep)
    for f in now.keys() - then.keys():
        (home / f).unlink()
    for f, stat in then.items():
        if now.get(f) != stat:
            (home / f).parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(keep / f, home / f)


def main():
    if WORK.exists():
        sys.exit(f"{WORK} is there already")
    for side, archive in SIDES.items():
        install(side, archive)
        src = WORK / side / "src"
        for name, text in SMALL.items():
            (src / name).mkdir(parents=True)
            (src / name / "main.velt").write_bytes(text.encode())
            (src / name / "text.txt").write_text("a text\n" * 20)
        for name, lines in (("app5k", "5000"), ("app20k", "20000")):
            subprocess.run([sys.executable, REPO / "bench/compile/scale/app.py", lines, src / name], check=True, stdout=subprocess.DEVNULL)
        run(side, ["cache", "warm"], src)
        settle()
        shutil.copytree(WORK / side / "root", WORK / side / "keep", ignore=shutil.ignore_patterns("toolchains"))
    took = {}
    for name in [*SMALL, "app5k", "app20k"]:
        for r in range(-1, ROUNDS):
            order = list(SIDES)
            random.Random(r).shuffle(order)
            for side in order:
                src = WORK / side / "src" / name
                edited = src / ("f3.velt" if name.startswith("app") else "main.velt")
                text = edited.read_bytes()
                shutil.rmtree(src / "target", ignore_errors=True)
                restore(side)
                out = fresh(WORK / side / "out")
                build = ["build", "main.velt", "-o", str(out / f"program{EXE}")]
                for what in ("cold", "after an edit", "unchanged"):
                    if what == "after an edit":
                        edited.write_bytes(text + f'console.log("round {r}");\n'.encode())
                    ms = run(side, build, src)
                    settle()
                    if r >= 0:
                        took.setdefault((name, what), {s: [] for s in SIDES})[side].append(ms)
                edited.write_bytes(text)
    print(f"{OLD.name} against {NEW.name}, {ROUNDS} rounds, {os.cpu_count()} cores\n")
    print("| program | build | old | old again | new | new against old (quarters) |\n|---|---|---:|---:|---:|---:|")
    for (name, what), t in took.items():
        d = sorted(n / o - 1 for n, o in zip(t["new"], t["old"]))
        a, b, n = (st.median(t[s]) for s in SIDES)
        print(f"| {name} | {what} | {a:.0f} | {b:.0f} | {n:.0f} | {st.median(d):+.1%} ({d[len(d) // 4]:+.1%} .. {d[3 * len(d) // 4]:+.1%}) |", flush=True)


main()
