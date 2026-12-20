#!/usr/bin/env python3
"""hook2.py <kit dir>: declare the prototype's `__ssr` writer slot on sigx's ComponentFactory type
(an optional field, like `__defer`), so the writers attach as a typed field."""
import sys
from pathlib import Path
p = Path(sys.argv[1]) / "packages/runtime-core/src/component-types.ts"
t = p.read_text()
old = "    /** @internal Marks the `Defer` component for the server renderer (set in defer.ts) */\n    __defer?: boolean;\n"
new = old + "    /** @internal #379 option B prototype: the component's SSR writer (experiments/velt-real/fast.ts) */\n    __ssr?: (props: Record<string, any>, w: any) => boolean;\n"
if "__ssr?:" not in t:
    if t.count(old) != 1:
        sys.exit("no __defer field")
    p.write_text(t.replace(old, new))
print("typed")
