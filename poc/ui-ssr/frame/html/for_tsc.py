"""Writes web/browser/jsx-runtime.d.ts from html/src/lib.velt, so that both checkers know the same tags."""
import os
here = os.path.dirname(os.path.abspath(__file__))
s = open(here + "/src/lib.velt").read()
types = s[s.index("/** One of these stands"):]
out = here + "/../web/browser/jsx-runtime.d.ts"
d = open(out).read()
a, b = d.index("// from html/src/lib.velt\n"), d.index("export namespace JSX")
open(out, "w").write(d[:a] + "// from html/src/lib.velt\n" + types + "\n" + d[b:])
