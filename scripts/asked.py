#!/usr/bin/env python3
"""Do the questions a function asked decide its code (#5249)? Compares the files `VELT_ASKED=<dir>`
wrote (crates/veltc/src/driver/std_cache/asked.rs) of many programs. A release `velt` writes them
when built with `cargo build --release -p veltc --features asked`.

    asked.py <dir> [-v]

A function (by symbol) that asked the same and got the same answers must have the same code, and
have told the counted types the same, in every program. Exits with 1 when one hasn't, with what
differs. Functions marked as the program's own are counted apart: they are never kept.
"""

import collections
import difflib
import pathlib
import sys


def main():
    root, verbose = pathlib.Path(sys.argv[1]), "-v" in sys.argv
    codes = collections.defaultdict(lambda: collections.defaultdict(list))
    own, uses, programs = collections.Counter(), 0, 0
    for path in sorted(root.glob("*.asked")):
        programs += 1
        for line in path.read_text().splitlines():
            symbol, why, code, asked, told = line.split(" ")
            # A pass before the last only finds the counted types: its code is not used.
            symbol, code = (symbol + "'", "") if code == "-" else (symbol, code)
            code = f"{code} {told}"
            uses += 1
            if why != "-":
                own[why] += 1
                continue
            codes[symbol, asked][code].append(path.name)
    kept = uses - sum(own.values())
    wrong = {k: v for k, v in codes.items() if len(v) > 1}
    print(f"{programs} programs, {uses} functions: {kept} may be kept, {sum(own.values())} the program's own")
    seen = sum(sum(map(len, v.values())) for v in codes.values())
    print(f"{len(codes)} versions of {len({s for s, _ in codes})} functions; {seen - len(codes)} uses had one already")
    for why, n in own.most_common(40 if verbose else 15):
        print(f"  own: {n:8} {why}")
    print(f"{len(wrong)} versions with more than one code")
    def text(h):
        at = root / "texts" / h
        return at.read_text().splitlines() if h and at.exists() else [h]

    for (symbol, asked), v in sorted(wrong.items())[: 40 if verbose else 10]:
        a, b = list(v)[:2]
        print(f"\n{symbol}\n  asked {asked}, {v[a][0]} and {v[b][0]}")
        for x, y in zip(a.split(" "), b.split(" ")):
            for d in list(difflib.unified_diff(text(x), text(y), lineterm="", n=0))[2:12]:
                print("   ", d[:200])
    sys.exit(bool(wrong))


if __name__ == "__main__":
    main()
