#!/usr/bin/env python3
"""The release compiler, built guided by a profile (#2591): `velt` is built instrumented, run on the
training programs of scripts/guided-build.txt, and built again with what those runs counted.

    python3 scripts/guided-build.py profile <out.profdata>
        builds the instrumented compiler, trains it and writes the profile, and beside it
        <out.profdata>.source, which says what it is a profile of
    python3 scripts/guided-build.py build <in.profdata> [-- <arguments for rustc>]
        builds <target directory>/guided/<host>/release/velt with it
    python3 scripts/guided-build.py measure <plain velt> <guided velt> [--rounds <n>]
        times both on the programs marked `measure`, none of which is a training program
    python3 scripts/guided-build.py list
        checks the list and prints it

scripts/package.sh --profile <file> and package.ps1 -ProfileData <file> package what `build` makes.
Runs on Python 3.9 and later: the Linux releases are built in Debian 11, which has that.

There is no way back to a plain build in here. The script ends with an error when a training command
fails, or when the profile is empty, doesn't reach a part of the compiler, was made from other
sources or by another rustc, or has counts that don't fit a function's code. So it does when the
guided compiler has too little stack. A profile is only for the system and processor it was made on.

The profile is not the same file twice (the compiler's threads take their work in another order each
time), so two guided builds of one commit differ; two builds with one profile file don't have to.
"""

import argparse
import hashlib
import json
import os
import re
import shutil
import statistics
import subprocess
import sys
import time
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
LIST = REPO / "scripts" / "guided-build.txt"
STEPS = ("check", "debug", "release", "edit", "packages", "editor", "measure")
# The trees the listed programs are in: training edits copies of them, never the checkout.
TREES = ("examples", "packages")
EXE = ".exe" if os.name == "nt" else ""
# Every one of these has to have run, or the training no longer covers what `velt` does.
CRATES = (
    "velt_syntax", "velt_loader", "velt_sema", "velt_vir", "velt_opt", "velt_codegen_cl",
    "velt_codegen_llvm", "velt_link", "velt_build_cache", "velt_lsp", "cranelift_codegen",
)
# Where `edit` changes a program: before a statement `console.log(...)` inside a function.
EDITED = re.compile(r"(?<=[{;}])[ \t]*\n[ \t]+(?=console\.log\()")
# A chain of as many method calls has to check (0.6.0 took it): what is inlined by the profile makes
# the frames of the recursive passes larger, and a compiler that overflows its stack where a plain
# one doesn't is refused (crates/velt_sema/src/sema_stack.rs has the stack's size).
TERMS = 10000
PACKAGES = {"VELT_UNITS_PACKAGES": "all"}
# What a check says that finds std's unit, and none with the program's packages.
NO_PACKAGES = "no unit on disk with the program's packages"
# One command of the training or the measurement; the slowest takes well under a minute.
LIMIT = 900


def fail(text):
    sys.exit(f"error: guided build: {text}")


def rustc(*args):
    return subprocess.run(["rustc", *args], cwd=REPO, check=True, capture_output=True, text=True).stdout


def host():
    return re.search(r"^host: *(\S+)", rustc("-vV"), re.M)[1]


def target_dir():
    return Path(os.environ.get("CARGO_TARGET_DIR") or REPO / "target").resolve() / "guided"


def programs(step=None):
    """The list's programs with their steps, or those with `step`."""
    found = []
    for n, line in enumerate(LIST.read_text(encoding="utf-8").splitlines(), 1):
        line = line.split("#")[0].split()
        if not line:
            continue
        steps, path = line[0].split(","), line[-1]
        if len(line) != 2 or any(s not in STEPS for s in steps):
            fail(f"{LIST.name}:{n}: expected <step>,<step>... <program>, steps {', '.join(STEPS)}")
        if "measure" in steps and set(steps) - {"measure", "packages"}:
            fail(f"{LIST.name}:{n}: {path} can't be measured and trained on")
        if not (REPO / path).is_file():
            fail(f"{LIST.name}:{n}: no program {path}")
        text = (REPO / path).read_text(encoding="utf-8")
        if {"edit", "packages", "measure"} & set(steps) and not EDITED.search(text):
            fail(f"{LIST.name}:{n}: {path} has no statement `console.log(...)` to edit before")
        if path.split("/")[0] not in TREES and re.search(r"""from ["']\.""", text):
            fail(f"{LIST.name}:{n}: {path} imports a file beside it, and it is copied alone")
        found.append((steps, path))
    if len({p for _, p in found}) != len(found):
        fail(f"{LIST.name} names a program twice")
    return [(s, p) for s, p in found if (step in s if step else "measure" not in s)]


def source():
    """What a profile is of: the compiler's sources and the rustc that built them."""
    h = hashlib.sha256()
    files = [REPO / f for f in ("Cargo.toml", "Cargo.lock", "rust-toolchain.toml", ".cargo/config.toml")]
    files += [f for f in (REPO / "crates").rglob("*") if f.is_file() and "target" not in f.relative_to(REPO).parts]
    for f in sorted(files):
        h.update(f"{f.relative_to(REPO).as_posix()}\0{f.stat().st_size}\0".encode())
        h.update(f.read_bytes())
    return f"sources {h.hexdigest()}\n{rustc('-vV')}"


def cargo(flags, rustc_args=()):
    """Builds `velt` with `flags` for rustc, says what cargo says, and returns it."""
    env = dict(os.environ, CARGO_TARGET_DIR=str(target_dir()), CARGO_INCREMENTAL="0")
    # With `--target` the flags reach what is built for the target only, not the build scripts.
    env["CARGO_ENCODED_RUSTFLAGS"] = "\x1f".join(flags)
    env.pop("RUSTFLAGS", None)
    if os.name != "nt":
        # The C sources (mimalloc) stay out of it: `cc` gives clang the same flags, and a clang of
        # another LLVM than rustc's (Apple's) writes another format.
        env["CFLAGS"] = (env.get("CFLAGS", "") + " -fno-profile-generate -fno-profile-use").strip()
    command = ["cargo", "rustc", "--release", "--target", host(), "-p", "veltc", "--bin", "velt"]
    start = time.time()
    p = subprocess.Popen([*command, "--", *rustc_args], cwd=REPO, env=env, stderr=subprocess.PIPE,
                         encoding="utf-8", errors="replace")
    said = []
    for line in p.stderr:
        sys.stderr.write(line)
        said.append(line)
    if p.wait() != 0:
        fail("cargo failed")
    print(f"guided build: velt built in {time.time() - start:.0f} s", flush=True)
    return "".join(said)


def llvm_profdata(*args):
    tool = Path(rustc("--print", "sysroot").strip()) / "lib/rustlib" / host() / "bin" / f"llvm-profdata{EXE}"
    if not tool.is_file():
        fail(f"no {tool}: rustup component add llvm-tools")
    p = subprocess.run([str(tool), *map(str, args)], capture_output=True, encoding="utf-8", errors="replace")
    if p.returncode != 0:
        fail(f"llvm-profdata {args[0]}: {p.stderr.strip()}")
    return p.stdout


def write(file, text):
    """As it is, on Windows too (`write_text` takes `newline` only from Python 3.10 on)."""
    file.write_bytes(text.encode("utf-8"))


def fresh(directory):
    if directory.exists():
        shutil.rmtree(directory)
    directory.mkdir(parents=True)
    return directory


class Velt:
    """A compiler with a build cache of its own, working on copies of the listed programs."""

    def __init__(self, exe, work, listed, more=None):
        self.exe, self.work, self.edits, self.runs, self.from_unit = Path(exe).resolve(), work, 0, 0, 0
        self.tree = fresh(work) / "programs"
        for tree in TREES:
            shutil.copytree(REPO / tree, self.tree / tree, ignore=shutil.ignore_patterns("target", "node_modules"))
        for _, path in listed:
            if not (self.tree / path).exists():
                (self.tree / path).parent.mkdir(parents=True, exist_ok=True)
                shutil.copy(REPO / path, self.tree / path)
        # Nothing of the caller's reaches the runs but the clang or zig to use.
        env = {k: v for k, v in os.environ.items()
               if not k.startswith("VELT_") or k in ("VELT_CLANG", "VELT_ZIG", "VELT_HOME", "VELT_LINKER")}
        # No velt goes on in the background, making a unit (driver/units_background.rs): it would still
        # count while the counts are merged, and run beside what is timed.
        env.update(VELT_BUILD_CACHE=str(work / "cache"), VELT_DENY_DEFAULT_REGISTRY="1",
                   VELT_CACHE_WARM="off", VELT_UNITS_SAY="1", **(more or {}))
        if not (self.exe.parent.parent / "std").is_dir():
            env.update(VELT_STD=str(REPO / "std"), VELT_SHARE=str(REPO / "share" / "velt"))
        self.env = env

    def run(self, *args, env=None):
        """Runs `velt <args>`, which has to succeed; the milliseconds it took. `self.said`: its stderr."""
        start = time.perf_counter()
        p = subprocess.run([str(self.exe), *map(str, args)], cwd=self.tree, env={**self.env, **(env or {})}, stdin=subprocess.DEVNULL,
                           capture_output=True, encoding="utf-8", errors="replace", timeout=LIMIT)
        took = (time.perf_counter() - start) * 1000
        self.runs += 1
        self.said = p.stderr
        self.from_unit += "std's unit loaded from disk" in p.stderr
        if p.returncode != 0:
            fail(f"velt {' '.join(map(str, args))} ended with {p.returncode}:\n{(p.stderr or p.stdout)[-3000:]}")
        return took

    def takes(self, length, link=".trim()"):
        """Does a chain of as many method calls check? Or, with `link` " + s", a sum of as many terms?"""
        file = self.work / "long.velt"
        write(file, f"function main() {{\n  const s = \"x\";\n  console.log(s{link * length});\n}}\n")
        return subprocess.run([str(self.exe), "check", str(file)], cwd=self.tree, env=self.env,
                              stdin=subprocess.DEVNULL, capture_output=True, timeout=LIMIT).returncode == 0

    def longest(self, most, link=".trim()"):
        """About the longest such chain that checks, up to `most`."""
        low, high = 0, most
        if self.takes(most, link):
            return most
        while high - low > most // 50:
            middle = (low + high) // 2
            low, high = (middle, high) if self.takes(middle, link) else (low, middle)
        return low

    def build(self, path, *flags, env=None):
        return self.run("build", *flags, self.tree / path, "-o", self.work / f"program{EXE}", env=env)

    def check(self, path, env=None):
        return self.run("check", self.tree / path, env=env)

    def make_packages(self, path):
        """Makes the unit of std with the program's packages, which the first check of a user's program
        has made in the background. `PACKAGES` has those of a path in it too, as the listed ones are."""
        units = list((self.work / "cache").glob("v*/std-unit/own"))
        if len(units) != 1:
            fail(f"velt cache warm made no directory of units ({units})")
        self.check(path, {**PACKAGES, "VELT_UNITS": "2", "VELT_UNITS_DISK": str(units[0]), "VELT_UNITS_MAKE": "1"})
        self.check(path, PACKAGES)
        if "std's unit loaded from disk" not in self.said or NO_PACKAGES in self.said:
            fail(f"{path} is not checked over a unit with its packages:\n{self.said[-2000:]}")

    def edit(self, path):
        """Changes a line inside a function, as a user between two builds; never the same twice."""
        self.edits += 1
        text = (REPO / path).read_text(encoding="utf-8")
        at = EDITED.search(text)
        text = f'{text[:at.end()]}console.log("edit {self.edits}"); {text[at.end():]}'
        write(self.tree / path, text)

    def editor(self, path):
        """A session of the language server: open, hover, complete, list symbols, change, close."""
        file = self.tree / path
        text = file.read_text(encoding="utf-8")
        p = subprocess.Popen([str(self.exe), "lsp"], cwd=self.tree, env=self.env,
                             stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
        asked = 0

        def send(method, params, answer=True):
            nonlocal asked
            message = {"jsonrpc": "2.0", "method": method, "params": params}
            if answer:
                asked += 1
                message["id"] = asked
            body = json.dumps(message).encode()
            try:
                p.stdin.write(b"Content-Length: %d\r\n\r\n" % len(body) + body)
                p.stdin.flush()
            except OSError:
                fail(f"velt lsp ended at {method} ({path})")
            while answer:
                size = 0
                while line := p.stdout.readline().strip():
                    if line.lower().startswith(b"content-length:"):
                        size = int(line.split(b":")[1])
                if not size:
                    fail(f"velt lsp ended at {method} ({path})")
                reply = json.loads(p.stdout.read(size))
                if reply.get("id") == asked and "method" not in reply:
                    if "error" in reply:
                        fail(f"velt lsp: {method} ({path}): {reply['error']}")
                    return

        document = {"uri": file.as_uri()}
        send("initialize", {"processId": None, "rootUri": self.tree.as_uri(), "capabilities": {}})
        send("initialized", {}, False)
        send("textDocument/didOpen",
             {"textDocument": {**document, "languageId": "velt", "version": 1, "text": text}}, False)
        lines = text.split("\n")
        for version in range(2, 5):
            for n in range(5, min(len(lines), 60), 9):
                at = {"textDocument": document, "position": {"line": n, "character": min(8, len(lines[n]))}}
                send("textDocument/hover", at)
                send("textDocument/completion", at)
            send("textDocument/documentSymbol", {"textDocument": document})
            send("textDocument/didChange", {"textDocument": {**document, "version": version},
                                            "contentChanges": [{"text": f"{text}\n// {version}\n"}]}, False)
        send("shutdown", None)
        send("exit", None, False)
        if p.wait(LIMIT) != 0:
            fail(f"velt lsp ended with {p.returncode} ({path})")
        self.runs += 1


def train(exe, raw, work):
    listed = programs()
    # Eight files, however many processes run: each run adds its counts to one of them.
    velt = Velt(exe, work, listed, {"LLVM_PROFILE_FILE": str(raw / "%8m.profraw")})
    start = time.time()
    velt.run("cache", "warm")
    print(f"guided build: velt cache warm, {time.time() - start:.0f} s", flush=True)
    for steps, path in listed:
        for step in steps:
            if step == "check":
                velt.check(path)
            elif step == "debug":
                velt.build(path)
            elif step == "release":
                velt.build(path, "--release")
            elif step == "edit":
                velt.edit(path)
                velt.build(path)
                velt.check(path)
            elif step == "packages":
                velt.make_packages(path)
                velt.edit(path)
                velt.build(path, env=PACKAGES)
                velt.check(path, PACKAGES)
            elif step == "editor":
                velt.editor(path)
        print(f"guided build: {path} ({','.join(steps)}), {time.time() - start:.0f} s", flush=True)
    print(f"guided build: trained with {velt.runs} runs of velt in {time.time() - start:.0f} s, "
          f"{velt.from_unit} of them from std's unit", flush=True)
    if not velt.from_unit:
        fail("no run started from std's unit, as a user's checks and builds do")


def check_profile(profile):
    """Ends the script unless the profile counts something in every part of the compiler."""
    if not profile.is_file() or profile.stat().st_size == 0:
        fail(f"no profile {profile}")
    ran = llvm_profdata("show", "--covered", profile).splitlines()
    missing = [c for c in CRATES if not any(c in name for name in ran)]
    if missing:
        fail(f"{profile} counts nothing in {', '.join(missing)}: the training doesn't reach it")
    print(f"guided build: {profile.name} has counts of {len(ran)} functions", flush=True)


def make_profile(out):
    out = Path(out).resolve()
    beside = Path(f"{out}.source")
    for f in (out, beside):
        f.unlink(missing_ok=True)
    of = source()
    # What needs no compiler, before the long build: the tool, and an edit of each program.
    llvm_profdata("--version")
    tried = Velt("velt", target_dir() / "tried", programs())
    for steps, path in programs():
        if {"edit", "packages"} & set(steps):
            tried.edit(path)
    raw = fresh(target_dir() / "raw")
    cargo([f"-Cprofile-generate={raw}"])
    built = target_dir() / host() / "release"
    # Aside: `build` puts its own there. With the runtime, which velt looks for beside itself.
    exe = fresh(target_dir() / "instrumented") / f"velt{EXE}"
    shutil.copy2(built / f"velt{EXE}", exe)
    for runtime in ("libvelt_support.a", "velt_support.lib"):
        if (built / runtime).is_file():
            shutil.copy2(built / runtime, exe.parent)
    train(exe, raw, target_dir() / "training")
    counts = sorted(raw.glob("*.profraw"))
    if not counts:
        fail("the instrumented velt wrote no counts")
    if source() != of:
        fail("the compiler's sources changed while the profile was made")
    out.parent.mkdir(parents=True, exist_ok=True)
    llvm_profdata("merge", "-o", out, *counts)
    check_profile(out)
    write(beside, of)


def build(profile, rustc_args):
    profile = Path(profile).resolve()
    check_profile(profile)
    beside = Path(f"{profile}.source")
    if not beside.is_file() or beside.read_text(encoding="utf-8") != source():
        fail(f"{profile} is stale: it was made from other sources or by another rustc (see {beside.name})")
    said = cargo([f"-Cprofile-use={profile}"], rustc_args)
    # What LLVM says of a function whose code isn't what was counted, and of a file it can't use.
    unfit = [s for s in said.splitlines() if re.search(r"hash mismatch|profile data|profdata", s)]
    if unfit:
        fail(f"the profile doesn't fit the code ({len(unfit)} warnings): {unfit[0]}")
    velt = Velt(target_dir() / host() / "release" / f"velt{EXE}", target_dir() / "depth", [])
    if not velt.takes(TERMS):
        fail(f"the guided velt checks a chain of about {velt.longest(TERMS)} method calls, not {TERMS}: "
             "a larger stack is needed (SEMA_STACK_BYTES, crates/velt_sema/src/sema_stack.rs)")
    print(f"guided build: {target_dir() / host() / 'release' / f'velt{EXE}'}", flush=True)


def measure(plain, guided, rounds):
    """The plain compiler runs twice in each round: what lies between the two is noise."""
    listed = programs("measure")
    packages = [path for steps, path in listed if "packages" in steps]
    names = ("plain", "again", "guided")
    work = fresh(target_dir() / "measure")
    velts = {n: Velt(guided if n == "guided" else plain, work / n, listed) for n in names}
    for v in velts.values():
        v.run("cache", "warm")
        for _, path in listed:
            v.build(path)
        for path in packages:
            v.make_packages(path)
        v.runs = v.from_unit = 0
    kinds = ("build after an edit", "check after an edit")
    rows = [(path, "", None) for _, path in listed] + [(path, ", packages in the unit", PACKAGES) for path in packages]
    took = {(p, k + how, n): [] for p, how, _ in rows for k in kinds for n in names}
    for r in range(rounds):
        for path, how, env in rows:
            for n in names[r % 3:] + names[:r % 3]:
                velts[n].edit(path)
                took[path, kinds[0] + how, n].append(velts[n].build(path, env=env))
                velts[n].edit(path)
                took[path, kinds[1] + how, n].append(velts[n].check(path, env))
    print(f"\n{host()}, median of {rounds}, milliseconds\n")
    print("| program | | plain | plain again | guided | guided against plain |\n|---|---|---:|---:|---:|---:|")
    gains = []
    for path, how, _ in rows:
        for k in (kinds[0] + how, kinds[1] + how):
            a, b, g = (statistics.median(took[path, k, n]) for n in names)
            gains.append(g / ((a + b) / 2) - 1)
            print(f"| {path} | {k} | {a:.0f} | {b:.0f} | {g:.0f} | {gains[-1]:+.1%} |")
    print(f"\nMiddle row {statistics.median(gains):+.1%}, best {min(gains):+.1%}, worst {max(gains):+.1%}. "
          f"{velts['guided'].from_unit} of {velts['guided'].runs} runs started from std's unit.")
    print(f"\nLongest chain that checks, tried up to {4 * TERMS}:")
    for what, link in (("method calls", ".trim()"), ("terms of a sum", " + s")):
        print(f"{what}: plain {velts['plain'].longest(4 * TERMS, link)}, guided {velts['guided'].longest(4 * TERMS, link)}.")


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = parser.add_subparsers(dest="command", required=True)
    commands.add_parser("profile").add_argument("out")
    b = commands.add_parser("build")
    b.add_argument("profile")
    b.add_argument("rustc_args", nargs="*")
    m = commands.add_parser("measure")
    m.add_argument("plain")
    m.add_argument("guided")
    m.add_argument("--rounds", type=int, default=9)
    commands.add_parser("list")
    a = parser.parse_args()
    if a.command == "profile":
        make_profile(a.out)
    elif a.command == "build":
        build(a.profile, a.rustc_args)
    elif a.command == "list":
        for steps, path in programs() + programs("measure"):
            print(",".join(steps), path)
    else:
        measure(a.plain, a.guided, a.rounds)


if __name__ == "__main__":
    main()
