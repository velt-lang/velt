"""usage: python3 bench/http/workers/sigx/summarize.py <sweep output>

One Markdown table per page from sweep.sh's lines: the median of the runs at each point (req/s,
p50, p99, CPU us per request, RSS), and Velt's and Bun's req/s against Node's at the same
process count."""

import statistics
import sys
from collections import defaultdict


def ms(text):
    """wrk's latency ("812.00us", "2.16ms", "1.02s") in milliseconds."""
    for unit, scale in (("us", 0.001), ("ms", 1.0), ("s", 1000.0)):
        if text.endswith(unit):
            return float(text[: -len(unit)]) * scale
    raise ValueError(text)


def main():
    rows = defaultdict(list)
    for line in open(sys.argv[1], encoding="utf-8"):
        f = line.split()
        if len(f) < 12:
            continue
        rt, procs, page = f[0], int(f[1]), f[2]
        rows[(page, procs, rt)].append(
            {
                "rps": float(f[4]),
                "p50": ms(f[5]),
                "p99": ms(f[6]),
                "cpu": float(f[7]),
                "rss": float(f[8]),
                "per": float(f[9]),
                "n": int(f[10]),
                "shared": "shared" in line,
            }
        )
    order = ["velt-sigx", "velt", "velt-serve", "node", "bun"]
    for page in sorted({k[0] for k in rows}):
        print(f"\n#### `{page}`\n")
        print("| procs | runtime | req/s | vs Node | p50 ms | p99 ms | CPU µs/req | RSS total MB | RSS/process MB |")
        print("|---:|---|---:|---:|---:|---:|---:|---:|---:|")
        for procs in sorted({k[1] for k in rows if k[0] == page}):
            node = rows.get((page, procs, "node"))
            node_rps = statistics.median(r["rps"] for r in node) if node else None
            for rt in order:
                rs = rows.get((page, procs, rt))
                if not rs:
                    continue
                med = {k: statistics.median(r[k] for r in rs) for k in ("rps", "p50", "p99", "cpu", "rss", "per")}
                ratio = f"{med['rps'] / node_rps:.2f}×" if node_rps else ""
                mark = "*" if rs[0]["shared"] else ""
                print(
                    f"| {procs}{mark} | {rt} | {med['rps']:,.0f} | {ratio} | {med['p50']:.2f} | {med['p99']:.2f} "
                    f"| {med['cpu']:.0f} | {med['rss']:.1f} | {med['per']:.1f} |"
                )


main()
