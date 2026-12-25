# Checks of claude/errors-throw-rules (#7066): how to go on

Not for merging: the scripts, short programs and results of the golden runs.

**Done**
- f63411be15: std in debug (59 red) and `--release` (56 red, nothing new).
- 3b51c2bede: std in debug, 48 of 1,421 red (`red-std-…`); lang with `--release`, shards 1-4 of 16 (`red-lang-release-…`).
- Every finding is with its owner. cloud-bcc8 has the faults with std's prebuilt objects, `can_throw did not find`, `return(v)` through two `yield*`, `valueOf` not taken: mended, in their next push. `typeof` of a union through a generic alias (`u6` in `programs.txt`): the lead of the errors work names an owner.

**Next**
1. When the next head is up: `errs3.sh <sha>`. It builds, runs the short programs (`seg3.sh`, `short-programs.sh`), std in debug with the checking allocator, then lang with `--release` through LLVM (`VELT_GOLDEN_LLVM=all`), and each red again alone.
2. On 3b51c2bede 28 of the 36 runs of `short-programs.sh` are bad, so it tells. All should be ok on the next head.
3. `sum2.sh <log dir> <shard>` lists the reds that are no refusals. Report crashes first, then other output, with a short program each; refusals are the goldens' own changes.
4. Then `--release` of std again.

**Good to know**
- The paths in the scripts are those of the machine they ran on.
- A fault with prebuilt objects shows only in a build that finds them: fill an empty `VELT_BUILD_CACHE` with `VELT_PREBUILT_HOOKS=fill`, then build again with `1` from another directory (`target/` keeps the finished program otherwise).
- Server programs with `--release` are killed at 120 s when other builds run: run them alone before calling them red.
