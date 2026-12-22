Scratch, not for merging: the scripts behind the nbody evidence on #5228. Paths in them are the ones of the machine they ran on: edit them.

- `relbuild.sh SIDE REF`: release compiler, runtime and std of a ref (uses bench/run_vs_ref.py).
- `clang.sh`: the pinned zig's clang 22.1.8 as a `clang` for `$VELT_CLANG`. `clangs.sh`: the same, but compiles `$SUBST` (an .ll file) in place of the program's IR and adds `$EXTRA` flags.
- `rows.py`, `try.sh`: cachegrind counts of programs per compiler and std. Give every experiment its own `$VELT_BUILD_CACHE`: a cargo-built velt caches objects by the clang's path, so changed flags are not seen.
- `shape.sh X.ll`: LLVM IR after -O3 with the flags velt passes, and the blocks with square roots. `phi_order.py X.ll ...`: 64 phi orders of the hot loop, instructions per step (run shape.sh first).
- `nbody.v060.ll`, `nbody.main.ll`: what v0.6.0 and main 4e8361586b emit for bench/nbody.velt.
