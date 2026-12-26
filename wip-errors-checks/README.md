# Checks of claude/errors-throw-rules (#7066): how to go on

Not for merging: the scripts, short programs and results of the golden runs.

**Done**
- f63411be15: std in debug (59 red) and `--release` (56 red, nothing new).
- 3b51c2bede: std in debug, 48 of 1,421 red (`red-std-…`); lang with `--release`, shards 1-4 of 16 (`red-lang-release-…`).
- Every finding is with its owner. cloud-bcc8 has the faults with std's prebuilt objects, `can_throw did not find`, `return(v)` through two `yield*`, `valueOf` not taken: mended, in their next push. `typeof` of a union through a generic alias (`u6` in `programs.txt`): the lead of the errors work names an owner.

- c205bf72e2 and fc572c9451: std in debug, the same 39 of 1,423 red (`red-std-fc572c9451.txt`): one compiler error (`w1` in `programs.txt`, with cloud-bcc8), two lost compile errors, 36 refused. The `typeof` fault is mended in fc572c9451.
- 71a638b025: all 38 runs of `short-programs.sh` right. std in debug: 38 of 1,423 red (`red-std-71a638b025.txt`), two of them lost compile errors (`weak_task_throw`, `weak_task_throw_inferred`), the rest refused at compile time. On fc572c9451 std with `--release`, shards 1 and 2 of 6, had the same reds as debug.

- 71a638b025, std with `--release`: shards 1-3 of 6 (712 files) have no red that debug does not have; stopped there for the next head.

**Next**
1. Round 2, e61909ba6e: short programs 41 of 41 right, std in debug all green (1,425 files). std with `--release` runs (`errs6.sh`, needs the build of `errs5.sh`).
   (Before it, e8c91d97d1: 11 red in debug and the same 11 with `--release`.)
   Next: `errs5.sh <sha>` (build, short programs, std in debug), then `errs6.sh <sha>` on the head of round 3. Three std goldens of batch 8 are not on the branch yet (`isolate_copies_graph`, `iterable_print_beside_response`, `stdout_busy_quick_polls`): run std again after that merge.
2. `sum2.sh <log dir> <shard>` lists the reds that are no refusals. Report crashes first, then other output, with a short program each; refusals are the goldens' own changes.

**Good to know**
- The paths in the scripts are those of the machine they ran on.
- A fault with prebuilt objects shows only in a build that finds them: fill an empty `VELT_BUILD_CACHE` with `VELT_PREBUILT_HOOKS=fill`, then build again with `1` from another directory (`target/` keeps the finished program otherwise).
- Server programs with `--release` are killed at 120 s when other builds run: run them alone before calling them red.
