from pathlib import Path
import os, signal, subprocess, time
root = Path(os.environ["D"]) / "words1230" / "sum46"
src = Path(os.environ["D"]) / "i7-kshort.velt"
v = Path(os.environ["D"]) / "monitor1229" / "target" / "debug" / "velt"
env = dict(os.environ, VELT_DEV_VERIFY="1", VELT_DEBUG_ALLOC="1", VELT_RC_STATS="1",
           VELT_HOME=str(root / "dev-home"), VELT_CACHE_WARM="off", VELT_THREADS="2",
           VELT_STD=os.environ["S"]+"-keep-result/std")
run = root / "dev-save"
run.mkdir(exist_ok=True)
os.chdir(run)
main = Path("main.velt")
main.write_text('import { score } from "./score";\nsetInterval(() => { console.log("sum", score()); }, 75);\n')
def change(n):
    source = src.read_text().split("const identity")[0]
    Path("score.velt").write_text(source + """
export function score(): number {
  const identity = (n: number) => n + %d;
  return sum([20, 22], { visit: identity });
}
"""%n)
change(0)
with open("stdout","wb") as out, open("stderr","wb") as err:
    p = subprocess.Popen([v,"dev","main.velt"], start_new_session=True, env=env, stdout=out, stderr=err, stdin=subprocess.PIPE)
    assert p.pid > 1
    Path("dev.pid").write_text(str(p.pid))
    try:
        for i in [0,1,3]:
            at = out.tell()
            if i:
                change(i)
            until = time.monotonic()+80
            while p.poll() is None and time.monotonic() < until:
                output = Path("stdout").read_bytes()[at:].decode(errors="replace").splitlines()
                if "sum "+str(42+2*i) in output:
                    print("matched",42+2*i,flush=True)
                    break
                time.sleep(.1)
            else:
                raise RuntimeError("no expected sum")
    finally:
        if p.poll() is None:
            os.killpg(p.pid,signal.SIGINT)
        try:
            p.wait(timeout=12)
        except subprocess.TimeoutExpired:
            os.killpg(p.pid,signal.SIGKILL)
            p.wait()
        log = Path("stderr").read_text()
        print(log[-900:])
        print(Path("stdout").read_text()[-90:])
        assert "velt debug-alloc:" not in log and "panicked" not in log
