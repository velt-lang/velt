# Counting cross-unit calls on Linux x86-64

Use two matching installs, `base` (a415831386) and `test` (a859d64968), under a fresh directory. Both use release builds of the compiler with opt-level 1, LTO off, 16 codegen units and the corresponding runtime, link kit, hooks, generator host and std snapshot. The application builds use the release backend and the pinned Zig. Do not copy one compiler's link kit to the other.

The trial lets all helpers pass the higher limit, including object copies. To measure only the numeric leaf change, repeat in another fresh directory with base 691f509eff (the tree of c359a31ebf) and test dea47bdcc5. Use SETUPS=base,test and 04 for both price commands. This pair uses no switches for the import rule.

Set absolute paths in the shell. ICOUNT takes a command and writes `icount N instructions` to stderr for user instructions including all child processes. SIGX_KIT is the directory containing check/page.tsx made by bench/sigx_page/check.sh at 452906f.

```sh
export VELT_REPO=/path/to/velt
export VELT_ZIG=/path/to/zig
export SIGX_KIT=/path/to/sigx-452906f
export ICOUNT=/path/to/icount
export SERVICE="$PWD/service99"
python3 "$VELT_REPO/bench/compile/scale/app.py" 100000 "$SERVICE"
scripts="$VELT_REPO/trial/unit-imports"
SETUPS=base,test:2,test:3,test:4 python3 "$scripts/sites.py"
ONLY=url,race,page python3 "$scripts/price.py" 0432
ONLY=service,url_auto,race_auto python3 "$scripts/price.py" 04
python3 "$scripts/edges.py" page-0-0 page-4-0
```

A 0 in a sequence selects the base. Other digits give the minimum number of direct calls in the same caller. Use 04 to compare the base with the proposed change. Prices include the compiler, Zig and the linker. The peak is the highest single-process resident set reported by wait4. Use new paths for a new run.

The edge count groups removed x86-64 call relocations by target and counts new bytes in callers that lost a single target. A removed relocation is evidence of a change, not proof of inlining. The byte counts omit callers that lost several targets.

For a separate count per LLVM module, point VELT_ZIG at the executable measure-cc.sh and pass the pinned tool as PINNED_ZIG. Supply ICOUNT and an empty directory UNIT_COUNTS in the environment of the compiler. Compare the resulting .ll files and .count files by the functions defined in each. The wrapper only intercepts compilation from LLVM IR. Use the plain Zig for total counts.
