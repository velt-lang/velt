# Why sigx's server walk is slower on Velt than on Node (velt-lang/velt#379)

- `bench.ts`: sigx's own renderer (a signalxjs/core checkout at 452906f, this file in `bench/`, `sigx` and `@sigx/*` linked into `node_modules`), `calls` or `jsx`.
- `w0.ts`: the walk cut out of sigx's sources, its own lines, the same bytes. `gen.py` writes the variants with one cause less each (`wa` … `wbcde`); `wt.ts` has no `any`; `wtx.ts` all steps together; `wz.ts` is written by hand.
- `node.mjs` bundles a walk for Node (esbuild), `time.sh` runs them interleaved, `ir.sh` counts the instructions of one render, `mech.py`, `incl.py` and `who.py` read callgrind files of one and two renders.

The compiler has to be a release build: a debug one keeps std's allocation checks in `--release` programs.
