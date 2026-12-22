#!/usr/bin/env python3
"""nightly_compare.py COUNTS BASELINE LIMIT NODE_FILE [WARN [REGRESSED]]: bench/nightly.sh's table of the
instructions in COUNTS against BASELINE (both its counts files; BASELINE empty: none). A
benchmark more than LIMIT percent over the baseline is a regression and exits 1; more than WARN
percent (when given) is marked as grown, which doesn't fail. compile/check_all_std is compared
per code line of std when both rows have the lines. NODE_FILE (wall times against Node; may be
empty or /dev/null) adds a second table, which never fails. REGRESSED, when given, gets the names
of the benchmarks over LIMIT, one a line (pr-bench counts them again)."""
import sys


def load(path):
    rows = {}
    for line in open(path):
        name, instr, ms, *lines = line.rstrip("\n").split("\t")
        rows[name] = (int(instr), int(ms), int(lines[0]) if lines else None)
    return rows


def main():
    new = load(sys.argv[1])
    base = load(sys.argv[2]) if sys.argv[2] else {}
    limit = float(sys.argv[3])
    warn = float(sys.argv[5]) if len(sys.argv) > 5 and sys.argv[5] else None
    print("| benchmark | instructions (M) | baseline (M) | change | native ms |")
    print("|---|---:|---:|---:|---:|")
    worse, grew = [], []
    for name, (instr, ms, lines) in new.items():
        if name in base:
            b, _, b_lines = base[name]
            change = 100 * (instr - b) / b
            label = name
            if lines and b_lines:
                # Per code line of std/: the lines are in the label, the change is per line.
                change = 100 * (instr / lines - b / b_lines) / (b / b_lines)
                label = f"{name} (per code line of std: {b_lines} -> {lines} lines)"
            mark = ""
            if change > limit:
                worse.append(name)
                mark = " **regression**"
            elif warn is not None and change > warn:
                grew.append(f"{name} ({change:+.2f}%)")
                mark = " grew"
            print(f"| {label} | {instr / 1e6:.1f} | {b / 1e6:.1f} | {change:+.2f}%{mark} | {ms} |")
        else:
            print(f"| {name} | {instr / 1e6:.1f} | - | new | {ms} |")
    print()
    # Against Node: wall time of the benchmarks that have a Node version. A row where Velt takes
    # longer is marked; it doesn't fail the job (a shared runner's times vary by tens of
    # percent). (A benchmark whose Velt or Node run failed has no row and is left out.)
    against = [r for r in (l.rstrip("\n").split("\t") for l in open(sys.argv[4])) if len(r) == 3]
    if against:
        print("| benchmark (wall ms, best of 3) | Velt | Node | Velt / Node |")
        print("|---|---:|---:|---:|")
        slower = []
        for name, v, n in against:
            v, n = int(v), int(n)
            ratio = v / n if n else float("inf")
            mark = ""
            if ratio > 1:
                slower.append(name)
                mark = " **slower than Node**"
            print(f"| {name} | {v} | {n} | {ratio:.2f}{mark} |")
        print()
        if slower:
            print(f"Velt takes longer than Node on {len(slower)} benchmark(s): "
                  f"{', '.join(slower)}.")
        else:
            print("Velt is faster than Node on every benchmark with a Node version.")
        print()
    if grew:
        print(f"{len(grew)} benchmark(s) execute more than {warn:g}% more instructions than the "
              f"baseline, under the {limit:g}% that fails: {', '.join(grew)}.")
        print()
    if not base:
        print("No baseline: these counts become the next run's baseline.")
    elif worse:
        print(f"{len(worse)} benchmark(s) execute more than {limit:g}% more instructions than "
              f"the baseline: {', '.join(worse)}.")
        if len(sys.argv) > 6 and sys.argv[6]:
            with open(sys.argv[6], "w") as f:
                f.write("".join(f"{n}\n" for n in worse))
        sys.exit(1)
    else:
        print(f"Every benchmark is within {limit:g}% of the baseline (more instructions fail; "
              "fewer are improvements).")


if __name__ == "__main__":
    main()
