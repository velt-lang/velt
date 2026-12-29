"""Count restarts on 50 saves to a small, generated product page.
WORK=<new directory> python3 dev_ui_saves.py <velt>
"""
import os
from pathlib import Path
import queue
import signal
import subprocess as sp
import sys
import threading
import time

root = Path(os.environ["WORK"]).resolve()
root.mkdir()
program = Path(sys.argv[1]).resolve()

(root / "main.velt").write_text('''import { Product, render } from "./cards";
const products: Product[] = [];
for (let i = 0; i < 80; i++) products.push(new Product("Item " + i, 50 * i));
let shown = "";
setInterval(() => {
  const page = render(products);
  if (page !== shown) {
    shown = page;
    console.log(page.slice(0, 9), page.length);
  }
}, 30);
''')

def save(k):
    # Labels, class names, a price rule, a filter, and a badge. Each save
    # changes the revision on screen too so the next edit waits for the page.
    title, color, price, match, badge = [
        ('"Buy " + p.name', '"muted"', "p.cents", "p.cents >= 100", '""'),
        ('p.name + " on sale"', '"muted"', "p.cents", "p.cents >= 100", '""'),
        ('p.name + " on sale"', 'p.cents < 400 ? "hot" : "light"', "p.cents", "p.cents >= 100", '""'),
        ('p.name + " on sale"', 'p.cents < 400 ? "hot" : "light"', "p.cents * 0.9", "p.cents >= 100", '""'),
        ('p.name + " on sale"', 'p.cents < 400 ? "hot" : "light"', "p.cents * 0.9", "p.cents > 0", '""'),
        ('p.name + " on sale"', 'p.cents < 400 ? "hot" : "light"', "p.cents * 0.9", "p.cents > 0", 'p.cents < 250 ? "<b>Sale</b>" : ""'),
    ][k % 10 if k % 10 <= 5 else 10 - k % 10]
    text = f'''export class Product {{
  constructor(public name: string, public cents: number) {{}}
}}
function card(p: Product): string {{
  const title = {title};
  const color = {color};
  const price = {price};
  const badge = {badge};
  return "<article class=" + color + ">" + badge + title + " " + price / 100 + "</article>";
}}
export function render(products: Product[]): string {{
  let page = "value{k:03} <section>";
  for (const p of products) {{
    if ({match}) page += card(p);
  }}
  return page + "</section>";
}}
'''
    tmp = root / "write.tmp"
    tmp.write_text(text)
    tmp.replace(root / "cards.velt")


save(0)
args = [program, "dev", "--timings", "main.velt"]
p = sp.Popen(args, cwd=root, env=dict(os.environ, VELT_DEV_WARM="1"),
             stdout=sp.PIPE, stderr=sp.STDOUT, stdin=sp.DEVNULL, text=True, start_new_session=True)
assert p.pid > 1
(root / "pid").write_text(str(p.pid))
lines = queue.Queue()


def collect():
    for line in p.stdout:
        print(f"{time.monotonic():.6f}", line.rstrip(), flush=True)
        lines.put(line)
    lines.put(None)


def wait_for(k):
    value, ready = False, False
    end = time.monotonic() + 180
    while not (value and ready):
        line = lines.get(timeout=max(0, end-time.monotonic()))
        assert line is not None, p.poll()
        assert "velt debug-alloc:" not in line
        assert "build failed" not in line and "ICE:" not in line
        value |= line.startswith(f"value{k:03} ")
        ready |= ("velt dev: started" in line if not k else
                  "velt dev: hot-swapped" in line or "velt dev: restarted" in line)


threading.Thread(target=collect, daemon=True).start()
try:
    wait_for(0)
    for k in range(1, 51):
        print(f"save {k}", flush=True)
        save(k)
        wait_for(k)
finally:
    if p.poll() is None:
        os.killpg(p.pid, signal.SIGINT)
        try:
            p.wait(timeout=15)
        except sp.TimeoutExpired:
            os.killpg(p.pid, signal.SIGKILL)
            p.wait()
