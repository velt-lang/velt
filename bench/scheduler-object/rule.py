"""Automatic imports: run after runs.py and calls.py. One fingerprint per limit.
The compiler input before the clang wrapper is identical across limits. Never
share warm caches between them. Check the linked half against the imported one.
"""
import json
import os
from pathlib import Path
import shutil
import signal
import statistics
import sys
import traceback

import runs
from build import env, root, run

limits = tuple(map(int, os.getenv("LIMITS", "160,320,960").split(",")))
programs = [k for k in runs.rows if k != "timers_churn_yield"]
install = os.getenv("SCHEDULER_PAIR", "rule")
out = root / ("automatic" if install == "rule" else "automatic-word")
out.mkdir(exist_ok=True)


def halves(install):
    file = next((root / install / "lib/hooks").glob("*/lang_hooks_sched.o"))
    b = file.read_bytes()
    assert b.startswith(b"veltpair")
    split = 16 + int.from_bytes(b[8:16], "little")
    return dict(plain=b[16:split], pads=b[split:])


def selected(path, pair):
    directory = Path(str(path) + ".std")
    for f in directory.glob("hook*.o"):
        for half, data in pair.items():
            if f.stat().st_size == len(data) and f.read_bytes() == data:
                return half
    return None


def build(name, limit, half, pair):
    tag = f"{name}-{install}-{limit if limit > 0 else 'flat'}"
    path = out / tag
    if not path.is_file():
        home = out / f"home-{limit}"
        if not home.exists():
            shutil.copytree(root / "warm", home, symlinks=True)
        ir = out / (tag + "-ir")
        e = env("B", home, ir)
        if half:
            e.update(IMPORT_LIMIT=str(limit), IMPORT_IN=str(root / ("hooks-" + install) / half))
            if install == "word":
                import facts
                import word
                if not (root / (name + ".facts")).exists():
                    facts.probe([name])
                e.update(FACT_PROGRAM=name, FACT_VALUE=str(word.answer(name)))
        src = runs.rows[name]
        run([root / install / "bin/veltc", "build", "--release", src, "-o", path],
            e, src.parent, out / (tag + ".log"))
    assert selected(path, pair) == half, tag
    return path


def measure(name, limit, half, pair):
    path = build(name, limit, half, pair)
    saved = path.with_suffix(".json")
    if saved.is_file():
        return json.loads(saved.read_text())
    output = runs.sample(name, path)[1]
    if name not in runs.timed_output:
        expected = runs.sample(name, runs.work / (name + "-base"))[1]
        assert output == expected, (name, output[:100], expected[:100])
    ir = runs.sample(name, path, True)
    count = sum(len(p.read_text().splitlines()) for p in (out / (path.name + "-ir")).glob("*.imports"))
    data = dict(ir=ir, size=path.stat().st_size, imports=count)
    saved.write_text(json.dumps(data))
    return data


def main():
    signal.signal(signal.SIGALRM, runs.expired)
    before, pair = halves("fast"), halves(install)
    results = {n: {} for n in limits}
    errors = []
    for name in sys.argv[1:] or programs:
        try:
            assert (runs.work / (name + "-full")).is_file()
            half = selected(runs.work / (name + "-full"), before)
            base = json.loads((runs.work / (name + ".ir.json")).read_text())["base"]
            for limit in limits:
                data = measure(name, limit, half, pair)
                pct = (data["ir"] / base - 1) * 100
                results[limit][name] = pct
                print(name, half, limit, base, data, round(pct, 3), flush=True)
        except Exception:
            errors.append(name)
            traceback.print_exc()
    for n, rows in results.items():
        if rows:
            print(n, len(rows), "median", statistics.median(rows.values()),
                  "worst", max(rows, key=rows.get), max(rows.values()),
                  "over", sum(v > 3 for v in rows.values()), flush=True)
    if errors:
        sys.exit(f"failed: {errors}")


if __name__ == "__main__":
    main()
