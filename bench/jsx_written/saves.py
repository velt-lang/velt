"""How long `velt dev` takes to show a save of a page, its JSX as elements or written to an output.

    WORK=<new directory> python3 saves.py <velt> elements|written

Saves a text, an attribute, an element more, a condition and a list's row of `_page_<variant>.velt` by turns, and
prints the median time from each save to the first line the running program prints with it.
"""
import os
from pathlib import Path
import queue
import shutil
import statistics
import subprocess as sp
import sys
import threading
import time

here = Path(__file__).resolve().parent
work, velt, variant = Path(os.environ["WORK"]).resolve(), Path(sys.argv[1]).resolve(), sys.argv[2]
work.mkdir()
shutil.copytree(here / "_out", work / "_out")
shutil.copy(here / "_data.velt", work)
main = (here / f"{variant}.velt").read_text()
shown = "renderToStringSync(<Page products={list} />)" if variant == "elements" else "draw(() => <Page products={list} />)"
main = main[: main.index("function main()")] + f"""const list = products(3);
let last = "";
setInterval(() => {{
  const now = {shown};
  if (now !== last) {{
    last = now;
    console.log("shown", now.length);
  }}
}}, 5);
"""
(work / "main.velt").write_text(main)
page = work / f"_page_{variant}.velt"
first = (here / page.name).read_text()
page.write_text(first)
EDITS = {
    "text": (">Sale<", ">On sale now<"),
    "attribute": ('href="/products"', 'href="/all/products"'),
    "element": ("<td>{p.price}</td>", "<td>{p.price}<i>each</i></td>"),
    "condition": ("p.price < 20 &&", "p.price < 20 && p.stock < 9 && p.name !== \"\" && p.price > 6 &&"),
    "row": ("<Tag key={t} name={t} />", "<li>{t}!</li>"),
}
dev = sp.Popen([velt, "dev", "main.velt"], cwd=work, stdout=sp.PIPE, stderr=sp.STDOUT, stdin=sp.DEVNULL, text=True)
lines = queue.Queue()
threading.Thread(target=lambda: [lines.put((time.monotonic(), l)) for l in dev.stdout], daemon=True).start()


def show():
    while True:
        at, line = lines.get(timeout=60)
        if line.startswith("shown"):
            return at
        if "error" in line:
            sys.exit(line)


try:
    show()
    time.sleep(10)  # What a check keeps when nobody waits is there only then.
    for name, (old, new) in EDITS.items():
        assert old in first, old
        took = []
        for k in range(10):
            written = time.monotonic()
            page.write_text(first.replace(old, new) if k % 2 == 0 else first)
            took.append((show() - written) * 1000)
            time.sleep(0.5)
        print(f"{variant} {name}: {statistics.median(took):.0f} ms ({min(took):.0f} to {max(took):.0f})")
finally:
    dev.terminate()
    dev.wait()
