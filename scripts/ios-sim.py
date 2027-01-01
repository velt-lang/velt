#!/usr/bin/env python3
"""Builds programs for the iOS simulator and runs them in it (a Mac with Xcode).

  scripts/ios-sim.py <velt> <device> [--release] [--jobs N] [--seconds N] [--report FILE] <path>...

<velt> is the compiler, with the simulator's pack beside it (docs/internals/linking.md "iOS");
<device> a booted simulator's UDID, or `booted`. A <path> is a golden (`x.velt` with `x.out`) or a
directory of them, as crates/veltc/tests/golden.rs collects them. Each is built with
`velt build --target aarch64-apple-ios-sim` and started with `xcrun simctl spawn`, a plain process of
the simulator without an app around it; its output and exit code must be the golden's.

Exit code 1 when one failed that NOT_HERE doesn't name.
"""

import argparse
import concurrent.futures
import os
import pathlib
import re
import subprocess
import sys
import tempfile
import time

TARGET = "aarch64-apple-ios-sim"
REPO = pathlib.Path(__file__).resolve().parent.parent

CHILD = "it starts a process, which iOS gives no app"
FILES = "it has more files open than the 256 that `simctl spawn` gives"

# Goldens that can't hold on iOS, by a part of their path, and why.
NOT_HERE = {
    "std/child_": CHILD,
    "std/any_held_promises_io": CHILD,
    "std/async_iterables": CHILD,
    "std/fs_line_reads_fifo": CHILD,
    "std/fs_stat_mode.velt": CHILD,
    "std/fs_stat_owner.velt": CHILD,
    "std/fs_stream_turn_parked": CHILD,
    "std/http_server/fetch_env_proxy": CHILD,
    "std/process_env_cwd.velt": CHILD,
    "std/random_runs": CHILD,
    "std/stdout_busy_": CHILD,
    "std/task_woken_by_input_in_its_poll": CHILD,
    "std/http_server/idle_server_gives_memory_back": FILES,
    "std/net_listen_backlog": FILES,
}


def known_failing():
    """The goldens that fail everywhere (golden.rs reads the same list)."""
    lines = (REPO / "crates/veltc/tests/golden_known_failing.txt").read_text().splitlines()
    fields = [line.split() for line in lines if line.startswith("tests/")]
    return {f[0]: "known to fail: " + " ".join(f[1:]) for f in fields if len(f) == 2}


def goldens(paths):
    """The goldens in `paths`: no helpers (`_x`), no manifests, and with an expected output."""
    for path in paths:
        path = pathlib.Path(path)
        files = sorted(path.rglob("*.velt")) if path.is_dir() else [path]
        for file in files:
            inside = file.relative_to(path).parts if path.is_dir() else (file.name,)
            if any(p.startswith("_") for p in inside) or not file.with_suffix(".out").exists():
                continue
            yield file.resolve()


KNOWN = known_failing()


def head(file):
    return file.read_text(encoding="utf-8").splitlines()[:10]


def skipped(file):
    """Why `file` is not run here, or None."""
    for line in head(file):
        need = re.match(r"// requires(-env)?: *(.*)", line)
        if need and (need[1] or "windows" in need[2]):
            return "it requires " + need[2]
    name = str(file.relative_to(REPO))
    here = next((why for part, why in NOT_HERE.items() if part in name), None)
    return here or KNOWN.get(name)


def settings(file):
    """The variables a golden's run has (`// check: only with NAME=VALUE`)."""
    out = {}
    if any(re.match(r"// check: .*blocks", line) for line in head(file)):
        # As golden.rs: a budget of blocks doesn't depend on the machine's cores.
        out["VELT_THREADS"] = "4"
    for line in head(file):
        only = re.match(r"// check: only with (.*)", line)
        if only:
            out.update(re.findall(r"([A-Z_]+)=(\S+)", only[1]))
    return out


def run(command, seconds, **more):
    """The exit code and output of `command`, whose processes all end with it."""
    child = subprocess.Popen(
        command,
        stdin=subprocess.DEVNULL,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        start_new_session=True,
        **more,
    )
    try:
        out, err = child.communicate(timeout=seconds)
    except subprocess.TimeoutExpired:
        os.killpg(child.pid, 9)
        out, err = child.communicate()
        return None, out, err + f"\nstill running after {seconds} s".encode()
    return child.returncode, out, err


def check(file, args, work):
    """None when the golden `file` holds, else what went wrong."""
    program = pathlib.Path(work, str(file.relative_to(REPO)).replace("/", "-")).with_suffix("")
    build = [args.velt, "build", str(file), "--target", TARGET, "-o", str(program)]
    build += ["--release"] if args.release else []
    code, _, err = run(build, args.seconds)
    if code != 0:
        return "does not build: " + err.decode(errors="replace").strip()[-600:]
    # `simctl` hands the child the variables whose names start so.
    env = {"SIMCTL_CHILD_" + k: v for k, v in settings(file).items()}
    started = ["xcrun", "simctl", "spawn", args.device, str(program)]
    code, out, err = run(started, args.seconds, env={**os.environ, **env}, cwd=file.parent)
    program.unlink(missing_ok=True)
    expected_code = file.with_suffix(".code")
    wanted = int(expected_code.read_text()) if expected_code.exists() else 0
    said = err.decode(errors="replace").strip()[-400:]
    if code != wanted:
        return f"exit code {code}, not {wanted}: {said}"
    if out.replace(b"\r\n", b"\n") != file.with_suffix(".out").read_bytes().replace(b"\r\n", b"\n"):
        return f"another output: {out.decode(errors='replace')[-300:]!r} {said}"
    return None


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("velt", type=lambda p: str(pathlib.Path(p).resolve()))
    parser.add_argument("device")
    parser.add_argument("paths", nargs="+")
    parser.add_argument("--release", action="store_true")
    parser.add_argument("--jobs", type=int, default=os.cpu_count())
    parser.add_argument("--seconds", type=int, default=60, help="of one build or run")
    parser.add_argument("--report", help="a file for the failures' whole text")
    args = parser.parse_args()
    began = time.monotonic()
    files, left_out = [], 0
    for file in goldens(args.paths):
        why = skipped(file)
        left_out += why is not None
        if why is None:
            files.append(file)
    if not files:
        sys.exit("no golden to run")
    failed = []
    with tempfile.TemporaryDirectory() as work:
        with concurrent.futures.ThreadPoolExecutor(args.jobs) as pool:
            for file, wrong in zip(files, pool.map(lambda f: check(f, args, work), files)):
                if wrong:
                    name = file.relative_to(REPO)
                    failed.append(f"{name}: {wrong}")
                    print("FAILED", failed[-1].splitlines()[0][:300], flush=True)
    if args.report:
        pathlib.Path(args.report).write_text("\n\n".join(failed), encoding="utf-8")
    took = time.monotonic() - began
    print(f"{len(files) - len(failed)} passed, {len(failed)} failed, {left_out} not run, {took:.0f} s")
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
