# Scripts of the measurements for #7066 (not for main)

All paths come from two variables: `W` (work directory, default `~/w`) and `B` (the git worktrees, default `~/branches`).
Once: `mkdir -p $W/{cnt3,icf,inl,same}`; `echo <path of the zig program> > $W/zig.path`; put these scripts in `$W`, except `em.sh all.sh arm.sh armfn.sh` and `programs/*` in `$W/inl`, `half.sh cmp.py` in `$W/same`, `fam.py coarse.py` in `$W/icf`, `cc-folding` as `$W/icf/cc`.
Linux x86-64 with valgrind, lld and clang. Run nothing else heavy beside a page's LLVM build (15 GB, 4 cores).

| What | How | Gives |
| --- | --- | --- |
| a compiler | `bash bld.sh <worktree> <name>` | `$W/bin-<name>` (LTO off, opt-level 1, release runtime), about 5 min; `BLD <name> ok` |
| the page | a checkout of github.com/signalxjs/core at 452906ff75df with its packages installed as `$W/sigx-szn`; `page/hot.tsx`, `page/core.ts` into `check/`, `page/package.velt` at its root | |
| the page's figures | base once as name `szo` (main + #7571, 3bf7b18d5f); then `bash pgA.sh <name> <worktree>` | default settings, `--release` (LLVM): bytes a section, instructions and memory accesses a round (table, deep), same output or not; ends `PGADONE` |
| equal functions | after pgA: `bash icf.sh <name> <worktree>` | `.text` and file with and without lld's `--icf=all` (only to measure) |
| what grew | `python3 -I icf/coarse.py szo-plain.args <name>-plain.args` in `$W/icf` | bytes by kind of function; `fam.py` the same by family |
| small programs, Cranelift | in `$W/inl`: `P=solid bash all.sh <name>=<worktree>` | instructions, accesses, size. Hooks from source here (em.sh sets it), about 33 KB more than the default: not for figures of size |
| arm64 code, no Mac needed | in `$W/inl`: `bash armfn.sh solid 5solid <name>=<worktree>` | stack loads, stores and frame of one function |
| same code from two compilers | `bash same/half.sh <worktree> <velt> <list of files> <out> <jobs>` for each, then `python3 -I same/cmp.py <outs A,..> <outs B,..> x` | every program whose exit code, code or messages differ. Check it against a compiler known to differ first |

`all.sh` uses `bench/sigx_counts/keepsyms.sh` of a worktree `hot-head` as the linker and compares output with `<prog>-ref.txt` (Node's).
`armfn.sh`'s function part is a piece of the mangled name (`5solid`).
| frames of the page | after pgA: `python3 -I frames.py <name> <name>` (needs `W` exported) | sum of the frames, how many over 1 and 4 KB, the hot functions' |
| small programs, LLVM | in `$W/inl`: `P=solid bash llvm.sh <name>=<worktree>` | as all.sh |
