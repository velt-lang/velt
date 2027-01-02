"""How long a chain a compiler takes: chains.py <compiler> <work dir> [seconds for each]

Calls, `+` and else-if, in a check and in a debug build: 10,000, 20,000 and 40,000 links. A chain has to
end well or with an error of the compiler's own; one that overflows a stack ends the process."""
import os, subprocess, sys, time
from pathlib import Path

VELT, WORK = Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve()
LIMIT = int(sys.argv[3]) if len(sys.argv) > 3 else 120
KINDS = {
    "calls": lambda n: 'const s = "x";\nconsole.log(s' + ".trim()" * n + ");\n",
    "+": lambda n: "const a = 1;\nconsole.log(a" + " + a" * n + ");\n",
    "else-if": lambda n: "const a = process.argv.length;\nlet r = 0;\nif (a == -1) { r = 1; }"
    + "".join(f" else if (a == -{i + 2}) {{ r = {i}; }}" for i in range(n)) + "\nconsole.log(r);\n",
}
WORK.mkdir(parents=True, exist_ok=True)
for kind, text in KINDS.items():
    for command in ("check", "build"):
        said = []
        for n in (10_000, 20_000, 40_000):
            (WORK / "chain.velt").write_text(text(n))
            args = [str(VELT), command, "chain.velt"] + (["-o", str(WORK / "chain.exe")] if command == "build" else [])
            began = time.time()
            try:
                p = subprocess.run(args, cwd=WORK, capture_output=True, timeout=LIMIT, env={**os.environ, "VELT_CACHE_WARM": "off"})
            except subprocess.TimeoutExpired:
                said.append(f"{n}: over {LIMIT} s")
                break
            first = (p.stderr or p.stdout).decode(errors="replace").strip().split("\n")[0][:90]
            said.append(f"{n}: " + (f"ok, {time.time() - began:.1f} s" if p.returncode == 0 else f"{p.returncode} {first}"))
            if p.returncode:
                break
        print(f"| {kind} | {command} | " + " | ".join(said) + " |", flush=True)
