# run48.py <dir> <out> <velt> <std> [check] : output of every program, and any ICE
import subprocess, sys, os, glob, concurrent.futures as f
d, out, velt, std = sys.argv[1:5]; chk = len(sys.argv) > 5
os.makedirs(out, exist_ok=True)
env = dict(os.environ, VELT_STD=std)
if chk: env["VELT_CHANGES_CHECK"] = "1"
def one(p):
    b = os.path.basename(p)
    try:
        r = subprocess.run([velt, "run", p], env=env, capture_output=True, text=True, timeout=300)
        t = f"rc={r.returncode}\n{r.stdout}\n--\n{r.stderr}"
    except subprocess.TimeoutExpired: t = "TIMEOUT"
    open(f"{out}/{b}.txt", "w").write(t)
    return b, t
ice = rc0 = 0; to = 0; kinds = {}
with f.ThreadPoolExecutor(3) as ex:
    for b, t in ex.map(one, sorted(glob.glob(d + "/*.velt"))):
        if "ICE" in t or "panicked at" in t: ice += 1; print("ICE", b, flush=True)
        if t.startswith("rc=0"): rc0 += 1
        elif t == "TIMEOUT": to += 1
        else: k = next((l for l in t.splitlines() if "error" in l), "?")[:90]; kinds[k] = kinds.get(k, 0) + 1
print("rc0", rc0, "timeouts", to, "ice", ice)
for k, n in sorted(kinds.items(), key=lambda x: -x[1])[:15]: print(n, k)
