Golden runs for the errors work (#7066), state of 2026-12-26 06:25Z

- claude/errors-by-units 6058e95c9f, debug, checking allocator: 7350 beside std, 1464 std, 14 examples: 0 red (#3005 known).
- --release beside std on it, 1 in 4 through LLVM: 7 parts of 19 (and part 1 before), 0 with a red; running.
- Control for memory results: main's lang/initializer_match_lends on ec0d48c33d must be red (exit 134).
- 90 programs that ran before the new error rules are refused; goldens were rewritten for them (last looked at on e8c91d97d1, old1.sh does it).
- #7413 60e057d55e: changes needed, on the pull request: a class instance written only through its own type (programs/k1, l1, j01, j04).
- #7403 c01.velt: T | V inside another type, V with undefined, T never: refused, deserves an issue.
- Next: the sha after 6058e95c9f (uncaught report in one function): debug whole, then --release; at the end --release with VELT_GOLDEN_LLVM=all once.
- How: build.sh <tree>; lists of 1/20 of the names; list.sh <tree> default <list> <name>, VELT_GOLDEN_MODES=debug or release, GEN=-<sha> for caches of its own. Debug 35 min, release 90 min on 4 cores.
