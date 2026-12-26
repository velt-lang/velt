# The page rows of the errors change (#7066)

Not for merging. `hot.tsx <scenario> <n>` does a scenario n times in one program and prints a sum of what it made; `pages.tsx` is
bench/http/workers/sigx's; sigx is signalxjs/core at 452906f (`build.sh` clones it).

Sides, each a compiler, its runtime and its std:
- base: b9c4f248a2 with the three commits of #7571 on it (fe82469dd0, 4342d7a23f, 0e86571f47; they apply clean)
- head: claude/errors-join

A compiler for this: `CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 CARGO_PROFILE_RELEASE_OPT_LEVEL=1 cargo
build --release -p veltc --bin velt`, and `cargo build --release -p velt_support`; the program's code is the same as a released
compiler's, which only compiles faster. Then `./build.sh <velt> <std> <dir>` for each (KEEP=1 keeps the symbols), and
`./pairs.py 150 <base dir>/hot <head dir>/hot`, about 2 minutes a side and scenario, nothing beside it, one thread
(`VELT_THREADS=1`).

Instructions per round are the difference of two lengths: page 50 and 250, table 2 and 6, small 50 and 250, deep 5 and 15, signals
10 and 110. `deep` needs a stack of more than 8 MB under valgrind.
