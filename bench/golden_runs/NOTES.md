Golden runs for the errors work (#7066), state of 2026-12-26 06:25Z

- claude/errors-by-units 6058e95c9f, debug, checking allocator: 7350 beside std, 1464 std, 14 examples: 0 red (#3005 known).
- --release beside std on it, 1 in 4 through LLVM: 7350, 0 red. std in --release: 1478, 0 red.
- Control for memory results: main's lang/initializer_match_lends on ec0d48c33d must be red (exit 134).
- 90 programs that ran before the new error rules are refused; goldens were rewritten for them (last looked at on e8c91d97d1, old1.sh does it).
- #7413 d19eedf8ae: approved, on the pull request.
- #7403 c01.velt: T | V inside another type, V with undefined, T never: refused, deserves an issue.
- batch 11 2e31505d91, --release all through LLVM, 7-12 of 24: 2212, 0 red. Join 8d9b74400d: velt_vir 469 and units_* 164 passed, --release 1-5 of 12: 1 red, mended. Running: join a92f595df2 --release, named goldens (all LLVM), then the rest. Then: the next named sha of claude/errors-by-units, #7413's new head.
- How: build.sh <tree>; lists of 1/20 of the names; list.sh <tree> default <list> <name>, VELT_GOLDEN_MODES=debug or release, GEN=-<sha> for caches of its own. Debug 35 min, release 90 min on 4 cores.
- Learned: Whole golden rounds on a cloud machine (12-26): VELT_GOLDEN_MODES=debug takes 35 min for all 7,350 beside std on 4 cores, --release 90 (3 h with VELT_GOLDEN_LLVM=all): debug first. Run red goldens again with VELT_PREBUILT_HOOKS=0: some crash only with std's prebuilt objects. Green after a rule change can mean rewritten goldens: also run the old versions of the changed ones on the new compiler. Check that 'build ... rc=0' is there before you run a copied target dir: until then it holds the other tree's velt. Scripts and notes: branch claude/golden-runs-wip, bench/golden_runs.
