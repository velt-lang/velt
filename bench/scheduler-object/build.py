"""Run from a prepared directory. D, S, OLD and VELT_ZIG as for prepare.sh.
Use 29f2f84732's prebuilt.rs change on the base for the base and B arms.
Call with warm, then rows [repetitions] [comma separated programs] [arms].
"""
import os
from pathlib import Path
import shutil
import statistics
import subprocess
import sys
import time

root = Path(os.environ["D"])
old = Path(os.environ["OLD"]) / "bin/velt"
new = root / "install/bin/veltc"
inputs = dict(readfile="small/readfile.velt", wordfreq="small/wordfreq.velt",
              hello="small/hello.velt", http_hello="examples/http_hello.velt",
              chat="bench/chat/velt/server.velt")


def env(arm, home, ir=None):
    trial = "B" if arm in ("B", "split", "auto", "fast", "hot", "wide", "solo") else "base"
    e = dict(os.environ, VELT_HOME=str(home), VELT_BUILD_CACHE=str(home / "cache"),
             VELT_BUILD_STAMP="off", VELT_CACHE_WARM="off", VELT_NATIVE_FROM_SOURCE="1",
             VELT_CLANG=str(root / "clang.sh"), VELT_TRIAL=trial)
    if arm == "auto":
        e.update(VELT_UNITS="auto")
    if arm in ("hot", "wide", "solo"):
        e.update(HOT_IN=str(root / ("hooks-" + arm)))
    if ir:
        ir.mkdir(parents=True, exist_ok=True)
        e.update(IR_DIR=str(ir), VELT_STD_OBJECT_STATS="1", VELT_UNITS_SAY="1")
    return e


def run(cmd, e, cwd, log):
    start = time.perf_counter()
    p = subprocess.run(["timeout", "-k5", "600", *cmd], cwd=cwd, env=e,
                       capture_output=True, text=True)
    ms = (time.perf_counter() - start) * 1000
    output = p.stdout + p.stderr
    log.write_text(output)
    if p.returncode or "linked a debug build" in output or "can't be used" in output:
        raise RuntimeError((cmd, log, p.returncode, output[-1500:]))
    return ms


def warm(split=False):
    dest_root = root / ("split" if split else "install")
    exe = dest_root / "bin/veltc"
    h = root / ("split-warm" if split else "warm")
    prefix = "split-" if split else ""
    h.mkdir(exist_ok=True)
    e = env("B", h)
    for action in ("hooks", "generator-host", "std-snapshot", "std-unit"):
        dest = "generate-host" if action == "generator-host" else action
        run([exe, "cache", action, "--out", dest_root / "lib" / dest],
            dict(e, VELT_BUILD_CACHE="off", IR_DIR=str(root / "hooks")),
            root, root / (prefix + action + ".log"))
    run([exe, "cache", "warm"], dict(e, VELT_CACHE_WARM="on"), root, root / (prefix + "warm.log"))
    if split:
        return
    cli = new.with_name("velt")
    run([new, "build", "--release", "-o", cli], env("base", root / "cli-home"),
        Path(os.environ["S"]) / "packages/velt-cli", root / "cli.log")
    run([cli, "install"], e, root / "new/bench/chat/velt", root / "install.log")
    run([cli, "install"], e, root / "new/examples", root / "http-install.log")


def row(name, arms, n):
    if "solo" in arms:
        import facts
        facts.verify(name)
    results = {a: ([], []) for a in arms}
    for i in range(-1, n):
        for a in arms[i % len(arms):] + arms[:i % len(arms)]:
            is_old = a == "old"
            tree = root / ("old" if is_old else "new")
            f = tree / inputs[name]
            src = f.read_text()
            home = root / "row-home"
            if home.exists():
                shutil.rmtree(home)
            template = warmed(a)
            subprocess.run(["cp", "-a", "--reflink=auto", template, home], check=True)
            out = root / f"{name}-{a}"
            ir = root / f"ir-{name}-{a}" if i < 0 else None
            if ir and ir.exists():
                shutil.rmtree(ir)
            e = env(a, home, ir)
            exe = compiler(a)
            cmd = [exe, "build", "--release", f, "-o", out]
            if i < 0:
                cmd += ["--timings", "-v"]
            try:
                for k, kind in enumerate(("first", "edit")):
                    if k:
                        f.write_text(src.replace("console.log(", f'console.log("edit{i}"); console.log(', 1))
                        assert f.read_text() != src
                    build_log = root / f"{name}-{a}-{i}-{kind}.log"
                    ms = run(cmd, e, f.parent, build_log)
                    if name == "chat" and k == 0:
                        # The CLI builds SQLite at link time. Preserve just that native bundle
                        # across repetitions, as the 0.6.0 path dependency already does.
                        native = home / "cache/git-native"
                        kept = template / "cache/git-native"
                        if i < 0 and native.is_dir() and not kept.exists():
                            shutil.copytree(native, kept)
                        if i >= 0:
                            assert "Building native library" not in build_log.read_text(), build_log
                    if i < 0:
                        target = ir / kind
                        target.mkdir()
                        for file in ir.glob("*.*"):
                            file.rename(target / file.name)
                        ll = [file.read_bytes() for file in target.glob("*.ll")
                              if "-Wno-override-module" in file.with_suffix(".args").read_text()]
                        subprocess.run(["strip", "-o", str(out)+".stripped", out], check=True)
                        print(name, a, kind, "units", len(ll), "IR", sum(x.count(b'\n') for x in ll),
                              sum(x.count(b'\ndefine ') for x in ll), "size",
                              os.stat(str(out)+".stripped").st_size, flush=True)
                    else:
                        results[a][k].append(ms)
                    if name in ("hello", "wordfreq", "readfile"):
                        log = root / f"{name}-{a}-{i}-{kind}.out"
                        run([out], e, tree, log)
                        assert (f"edit{i}" in log.read_text()) == bool(k)
            finally:
                f.write_text(src)
    if n:
        for a, times in results.items():
            print(name, a, *(f"{min(t):.1f}/{statistics.median(t):.1f}" for t in times), flush=True)


def warmed(arm):
    if arm == "old":
        return root / "old-warm"
    return root / ("split-warm" if arm in ("split", "auto") else "warm")


def compiler(arm):
    if arm in ("fast", "hot", "wide", "solo"):
        return root / arm / "bin/veltc"
    if arm == "old":
        return old
    if arm in ("split", "auto"):
        return root / "split/bin/veltc"
    return new


if __name__ == "__main__":
    if sys.argv[1] == "old-warm":
        h = root / "old-warm"
        h.mkdir(exist_ok=True)
        run([old, "cache", "warm"], dict(env("old", h), VELT_CACHE_WARM="on"),
            root, root / "old-warm.log")
    elif sys.argv[1] == "split-warm":
        shutil.copytree(root / "install", root / "split", symlinks=True)
        shutil.copy2(Path(os.environ["CARGO_TARGET_DIR"]) / "release/velt", compiler("split"))
        warm(split=True)
    elif sys.argv[1] == "warm":
        (root / "hooks").mkdir(exist_ok=True)
        warm()
    else:
        for name in (sys.argv[3].split(",") if len(sys.argv) > 3 else inputs):
            row(name, (sys.argv[4] if len(sys.argv) > 4 else "old,base,B").split(","),
                int(sys.argv[2]) if len(sys.argv) > 2 else 3)
