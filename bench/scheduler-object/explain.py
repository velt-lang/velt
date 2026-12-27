"""Compare old forced-inline probes with imports from the size rule, from saved IR."""
from pathlib import Path
import json
import re
import hot
import imports

index = Path("hooks-word/plain")
funcs, refs, data = json.loads((index / "index.json").read_text())
for name in ("await_deep", "fanout_all", "inline_all_await_element"):
    print(name)
    folder = Path("automatic-word") / (name + "-word-320-ir")
    seen = set(k for f in folder.glob("*.imports") for k in f.read_text().splitlines())
    graph = {k: set(imports.symbol.findall((index / str(funcs[k][0])).read_text())) - {k}
             for k in seen}
    for key in hot.required(True):
        k = key if key in funcs else key.replace('@"', '@"velt_import_')
        i, n = funcs[k]
        head = (index / str(i)).read_text().splitlines()[0] if n < 960 else ""
        print(k, n, "imported" if k in seen else "absent",
              re.findall(r"\b(?:noinline|alwaysinline|inlinehint)\b", head),
              [p for p, children in graph.items() if k in children][:3])
