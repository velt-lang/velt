"""pad.py <program> <n>: the program with n functions added before `main`, each called only when an
environment variable names it, so that no build can leave it out. pad.py --sum <rows>: best and median of
each build, and the mean of each compiler's medians (rows.sh)."""
import statistics
import sys

if sys.argv[1] == "--sum":
    times = {}
    for line in open(sys.argv[2]):
        name, us, _ = line.split()
        times.setdefault(name, []).append(float(us))
    for name, us in times.items():
        print(f"{name}: best {min(us):.1f} median {statistics.median(us):.1f} us a page")
    for side in ("base", "head"):
        medians = [statistics.median(us) for name, us in times.items() if name.startswith(side)]
        print(f"{side}: mean of the medians {statistics.mean(medians):.1f} us a page")
else:
    source, n = open(sys.argv[1]).read(), int(sys.argv[2])
    functions = "".join(
        f"function pad{i}(a: number, b: string): string {{ let s = b; "
        f"for (let i = 0; i < a; i++) {{ s += `${{i * {i + 3}}}-${{s.length}}`; }} "
        f"return s + b.toUpperCase(); }}\n"
        for i in range(n)
    )
    calls = "".join(
        f'  if (process.env.PAD === "{i}") {{ console.log(pad{i}(3, "a")); }}\n' for i in range(n)
    )
    head = "async function main(): Promise<void> {\n"
    assert source.count(head) == 1
    print(source.replace(head, functions + head + calls), end="")
