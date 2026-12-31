"""One save in `velt dev`: from writing the file until the server answers with the new page.
usage: dev_save.py [app] [element]   (element: each save puts one more element in, not only a text)"""
import os, re, signal, subprocess, sys, time, urllib.request
app = os.path.join(os.path.dirname(os.path.abspath(__file__)), sys.argv[1] if len(sys.argv) > 1 else "../app")
page = os.path.join(app, "src/pages/BookList.tsx"); keep = open(page).read()
env = dict(os.environ, PORT="3444")
log = open(os.path.join(app, os.path.join(os.path.dirname(os.path.abspath(__file__)), "../out/dev.log")), "w")
def body():
    try: return urllib.request.urlopen("http://127.0.0.1:3444/books", timeout=2).read().decode()
    except Exception: return ""
def until(text, t0):
    while text not in body():
        if time.time() - t0 > 40: raise SystemExit("no answer with " + text)
        time.sleep(0.003)
    return time.time() - t0
def group_mb(pgid):
    kb = 0
    for p in filter(str.isdigit, os.listdir("/proc")):
        try:
            if os.getpgid(int(p)) == pgid: kb += int(re.search(r"VmRSS:\s+(\d+)", open(f"/proc/{p}/status").read()).group(1))
        except Exception: pass
    return kb // 1024
t = time.time(); dev = subprocess.Popen(["velt", "dev"], cwd=app, env=env, stdout=log, stderr=log, start_new_session=True)
try:
    print(f"start until the first page {until('<h1>Books</h1>', t):.2f} s")
    times = []
    for i in range(9):
        time.sleep(1.5 if i else 4)
        new = "<h1>Books</h1>" + "".join(f"<i class=\"n{k}\">{{{k}}}</i>" for k in range(i + 1)) if "element" in sys.argv else f"<h1>Books {i}</h1>"
        sign = f'<i class="n{i}">{i}</i>' if "element" in sys.argv else new
        t = time.time(); open(page, "w").write(keep.replace("<h1>Books</h1>", new if "element" not in sys.argv else f"<>{new}</>"))
        times.append(until(sign, t) * 1000)
    print("saves, ms:", " ".join(f"{x:.0f}" for x in times), f"median {sorted(times)[4]:.0f}")
    print("memory of velt dev and the server:", group_mb(dev.pid), "MB")
finally:
    open(page, "w").write(keep); os.killpg(dev.pid, signal.SIGTERM)
