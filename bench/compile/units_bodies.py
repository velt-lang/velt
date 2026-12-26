#!/usr/bin/env python3
"""Are std's bodies checked by the unit as a whole-program build has them (#7066)?

    bench/compile/units_bodies.py VELT WORK [--jobs N] [--shard I/N] [--part I/N|night] [PROGRAM...]

Std's unit is checked before any program is known. Builds each PROGRAM (default: every golden with a
`.out`) with `VELT_UNITS=off` and with `VELT_UNITS=2`, and compares the checked form of each body of
std that both have (`VELT_STD_SUMMARY_SHOW`). A build, as `velt check` reaches fewer of std's bodies.
`--part 3/8` takes every eighth program from the third on, `--part night` another eighth each day;
`--shard` divides what that leaves. A body that differs is of a kind by the first
line that differs; docs/internals/design/build-architecture.md ("Std by the unit and whole") says of each
kind why no program can tell.
Prints the kinds with their numbers of bodies, and names each body of the kind `other` that isn't in
KNOWN below, with a program and the two lines. Exit status 1 when there is one: std's unit may answer
that body's question for a program that answers otherwise (velt_sema `units::asked`).
"""

import argparse
import collections
import concurrent.futures
import datetime
import os
import pathlib
import re
import subprocess
import sys
import tempfile

ROOT = pathlib.Path(__file__).resolve().parents[2]
# A name that is missing: `@` and what follows a name.
NAME = re.compile(r"@(?=[,)\]])")
# Generated code is named by the round that asked for it, which the two checks count differently.
ROUND = re.compile(r"(generated[/_])\d+(::|__)(__gen_r)\d+_")
# The hooks that take a proxy, and the tests for one.
PROXY = re.compile(r"std/lang/(hooks/)?proxy|::isProxy")
CLOSURE = re.compile(r"(___closure_\d+_)+(\.\d+)?$")

# Bodies of the kind `other`, each looked at: what differs in it.
KNOWN = {
    "std_collections_set__Set.constructor": "one share more",
    "std_encoding_json_any__writeJsonAny": "asks for a proxy where a whole check knows of none",
    "std_fs_rt_files__writeSync": "the test for an unset field, in a union",
    "std_gpu_block__gpuBlock": "one share more",
    "std_lang_hooks_proxy_spread_any__spreadProxy": "in a program that makes no proxy",
    "std_lang_hooks_any_text__anyString": "the form that takes a proxy too",
    "std_lang_hooks_any_text__anyText": "the form that takes a proxy too",
    "std_lang_map_iterator_helpers__iterMap___closure_0_": "a variable boxed",
    "std_lang_proxy__Proxy._trapSet": "one share more",
    "std_lang_proxy_array_order__proxySort": "the sort for values of any type",
    "std_lang_proxy_reflect__Reflect.getOwnPropertyDescriptor": "the form that takes a proxy too",
    "std_lang_hooks_any_text__anyConcatText": "the form that takes a proxy too",
    "std_net_http_fetch_tee__Tee.pull": "how a value is held",
    "std_net_tls_tls_engine__TlsEngine.tryServerHandshake": "its `catch` counts one error more",
    "std_prelude_bytes__Buffer.from": "the test for an unset field, in a union",
}


def same(x, y):
    """Are lines x and y the same but for a name one of the checks has no body for (`Def(@,`)?"""
    return x == y or unnamed(x, y) or unnamed(y, x)


def unnamed(x, y):
    """Is y line x without the names in it? They end the line: it is cut at each comma."""
    parts = NAME.split(y)
    return len(parts) > 1 and x.startswith(parts[0]) and re.fullmatch(
        "@[^ ]*?".join(re.escape(p) for p in parts), x
    ) is not None


def kind(is_type, x, y):
    """The kind of a definition whose first lines that differ are x (whole) and y (by the unit)."""
    if is_type:
        return "record of a class"
    if "InstanceOf(" in x or "#ctor" in x + y or '"[Function: ' in x or 'name: "<' in x:
        return "arms and constants"
    # Only this way round: a unit without the test a whole build has would be a wrong answer.
    if PROXY.search(y) and not PROXY.search(x):
        return "asks for a proxy too"
    if "Intrinsic(KeepsKeys)" in y and "Intrinsic(KeepsKeys)" not in x:
        return "asks for more keys too"
    if "Intrinsic(Share)" in y and "Intrinsic(Share)" not in x:
        return "one share more"
    if "MayBeUndefined" in y:
        return "unset field"
    if re.search(r"mode:|mutable:|^(Borrow|BorrowMut|Owned|Move)\b", x):
        return "how a value is taken"
    if "Virtual {" in y:
        return "slot"
    # A module's variable: nothing the program reaches reads it, and a program that does has it.
    if x.startswith("is_slot: true") and y.startswith("is_slot: false"):
        return "unreached variable"
    if "hookCall:" in x:
        return "hook's stub"
    if "throws:" in x or re.match(r"(ty|ret): #", x):
        return "what it throws"
    return "other"


def bodies(velt, program, units, out, home):
    env = dict(
        os.environ,
        VELT_UNITS=units,
        VELT_BUILD_CACHE="off",
        VELT_UNITS_DISK=str(home),
        VELT_UNITS_MAKE="1",
        VELT_STD_SUMMARY=str(out / "all"),
        VELT_STD_SUMMARY_SHOW="std/",
        # And what std's generators wrote for the program (`<generated>/std/...`): the writers of JSON.
        VELT_STD_SUMMARY_ALL="1",
    )
    out.mkdir()
    subprocess.run(
        [velt, "build", program.name, "-o", str(out / "program")], cwd=program.parent, env=env, capture_output=True, timeout=600
    )
    if not (out / "all").exists():
        return None
    texts = {}
    for f in sorted(out.glob("all.*.txt")):
        # What stands beside a body (`beside: ...`) each check finds for itself.
        lines = ROUND.sub(r"\1\2\3", f.read_text(errors="replace")).split("\n")
        again = ROUND.sub(r"\1\2\3", f.name[4:-4])
        # The same in several rounds: in their order.
        while again in texts:
            again += "+"
        texts[again] = [l for l in lines if not l.startswith("beside:")]
    return texts


def compare(velt, work, home, program):
    """[(body, kind, whole's line, the unit's line)] of `program`; None: it doesn't check."""
    with tempfile.TemporaryDirectory(dir=work) as d:
        whole = bodies(velt, program, "off", pathlib.Path(d) / "whole", home)
        unit = bodies(velt, program, "2", pathlib.Path(d) / "unit", home)
    if (whole is None) != (unit is None):
        return [("(the check)", "other", f"checks: {whole is not None}", f"checks: {unit is not None}")]
    if whole is None:
        return None
    found = []
    for name, x in whole.items():
        y = unit.get(name)
        # A closure left over from std's own check: nothing reaches the function that makes it.
        if y is None or x == y or CLOSURE.search(name) and CLOSURE.sub("", name) not in unit:
            continue
        pairs = zip(x + [""], y + [""])
        first = next(((a, b) for a, b in pairs if not same(a, b)), None)
        if first:
            found.append((name, kind(x[0].startswith("Adt("), *first), *first))
    return found


def main():
    args = argparse.ArgumentParser()
    args.add_argument("velt")
    args.add_argument("work", type=pathlib.Path)
    args.add_argument("--jobs", type=int, default=os.cpu_count())
    args.add_argument("--shard", default="1/1")
    args.add_argument("--part", default="1/1")
    args.add_argument("programs", nargs="*", type=pathlib.Path)
    args = args.parse_args()
    velt = str(pathlib.Path(args.velt).resolve())
    work = args.work.resolve()
    home = work / "unit"
    home.mkdir(parents=True, exist_ok=True)
    programs = [p.resolve() for p in args.programs]
    if not programs:
        outs = sorted((ROOT / "tests" / "golden").rglob("*.out"))
        programs = [p.with_suffix(".velt") for p in outs if p.with_suffix(".velt").exists()]
    part = args.part
    if part == "night":
        part = f"{datetime.date.today().toordinal() % 8 + 1}/8"
    for at, of in (map(int, p.split("/")) for p in (part, args.shard)):
        programs = programs[at - 1 :: of]

    kinds = collections.defaultdict(collections.Counter)
    new = {}
    unchecked = 0
    with concurrent.futures.ThreadPoolExecutor(args.jobs) as pool:
        results = pool.map(lambda p: compare(velt, work, home, p), programs)
        for program, found in zip(programs, results):
            if found is None:
                unchecked += 1
            for name, k, x, y in found or []:
                kinds[k][name] += 1
                if k == "other" and name not in KNOWN:
                    new.setdefault(name, (program, x, y))
    print(f"part {part}, shard {args.shard}: {len(programs)} programs, {unchecked} of them refused both ways")
    for k, names in sorted(kinds.items()):
        print(f"{k}: {len(names)} bodies, {sum(names.values())} times")
    for name, (program, x, y) in sorted(new.items()):
        print(f"\nNEW: {name} in {program}\n  whole:       {x[:200]}\n  by the unit: {y[:200]}")
    return 1 if new else 0


if __name__ == "__main__":
    sys.exit(main())
