"""Top functions of a samply profile recorded with --unstable-presymbolicate (macOS or Linux):
samples per thread, then functions by inclusive and by self samples over all threads, optionally
only samples whose stack holds a function containing a substring.

    samply record --save-only --unstable-presymbolicate --rate 4000 --iteration-count 40 \
        -o prof.json.gz -- velt check tests/golden/m1/hello.velt
    gunzip -k prof.json.gz && python3 bench/build/samply_top.py prof.json [N] [substring]
"""
import bisect
import json
import sys

path = sys.argv[1]
top_n = int(sys.argv[2]) if len(sys.argv) > 2 else 40
only = sys.argv[3] if len(sys.argv) > 3 else None
prof = json.load(open(path))
syms = json.load(open(path + ".syms.json"))
strings = syms["string_table"]
by_lib = {}
for d in syms["data"]:
    table = sorted(d["symbol_table"], key=lambda e: e["rva"])
    by_lib[d["debug_name"]] = ([e["rva"] for e in table], table)


def name_of(lib, addr):
    entry = by_lib.get(lib)
    if not entry:
        return f"{lib}+{addr:#x}"
    rvas, table = entry
    i = bisect.bisect_right(rvas, addr) - 1
    if i >= 0 and addr < table[i]["rva"] + table[i]["size"]:
        return strings[table[i]["symbol"]]
    return f"{lib}+{addr:#x}"


libs = prof["libs"]
incl, selfc, per_thread = {}, {}, {}
total = 0
for th in prof["threads"]:
    ft, fu, st, rt = th["frameTable"], th["funcTable"], th["stackTable"], th["resourceTable"]
    frame_name = []
    for i in range(ft["length"]):
        func = ft["func"][i]
        res = fu["resource"][func]
        lib = libs[rt["lib"][res]]["debugName"] if res is not None and res >= 0 else "?"
        frame_name.append(name_of(lib, ft["address"][i]))
    memo = {}

    def chain(s):
        if s in memo:
            return memo[s]
        out = []
        while s is not None:
            out.append(frame_name[st["frame"][s]])
            s = st["prefix"][s]
        memo[s] = out
        return out

    samples = th["samples"]
    weights = samples.get("weight") or [1] * samples["length"]
    n = 0
    for s, w in zip(samples["stack"], weights):
        if s is None:
            continue
        w = w or 1
        names = chain(s)
        if only and not any(only in x for x in names):
            continue
        n += w
        selfc[names[0]] = selfc.get(names[0], 0) + w
        for x in set(names):
            incl[x] = incl.get(x, 0) + w
    per_thread[th["name"]] = per_thread.get(th["name"], 0) + n
    total += n

print(f"samples {total}")
for k, v in sorted(per_thread.items(), key=lambda kv: -kv[1]):
    print(f"  thread {k}: {v} ({100 * v / max(total, 1):.1f}%)")
print("--- inclusive")
for k, v in sorted(incl.items(), key=lambda kv: -kv[1])[:top_n]:
    print(f"{100 * v / total:6.1f}%  {k[:150]}")
print("--- self")
for k, v in sorted(selfc.items(), key=lambda kv: -kv[1])[:top_n]:
    print(f"{100 * v / total:6.1f}%  {k[:150]}")
