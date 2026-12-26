Random programs about one guarded `unknown` (tests, reads, writes, reassignment, closures, loops,
awaits), for comparing Velt with Node. Not for merging.

- `programs/`: 60 programs that `tsc --strict` accepts (seed 1), each as `.velt` and `.mts`, with
  what Node 22 prints in `.node`.
- `python3 rnd.py <seed> <count> <directory>` makes more; `node fix.cjs <directory>` (needs the
  `typescript` package) takes out what `tsc` rejects, line by line, and lists the rest in `ok.txt`.
- `node --experimental-transform-types <program>.mts` gives Node's output.

At d1d06cf750, `r0`, `r145` and `r103` stop the compiler, `r12` and `r142` are refused.
