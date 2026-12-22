# sigx's SSR writers against its walk, and Node 22

Measures signalxjs/core#772 and #773 (1f41e65) on Velt. The renderer is sigx's own source; the four plugin configurations are 0: no plugins, 1: islands and resume with `claims`, 2: the same two without `claims`, 3: a plugin that hooks components and claims none.

- `difftest.tsx`, `dt.sh`, `buildd.mjs`: 304 trees (the 4 scenarios and 300 random ones) in each configuration; walk against writers on Velt, and Velt's walk against Node's.
- `main.ts`, `writers.ts`, `rows.sh`: instructions per render (cachegrind, 2 renders - 1), HTML compared.
- `cpu.py`, `buildm.mjs`: CPU time per render, Velt against Node, interleaved.
- `kit-stubs.sh`, `packs-real.ts`, `packs-none.ts`, `velt-text-shim.ts`: what the sigx checkout needs around it.
- `results-2026-12-22.txt`: the output. Compiler: main 799dc3a279 with #5448, #5450, #5469 (53ba858f) and #5470 (3ce7e429).

The scripts expect the checkout and the compiler under the paths set at their top.
