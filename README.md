Measuring scripts used for the build speed work (#7066). They expect a work folder W (env.sh) with
worktrees r<name>, compilers r/<name>, packed toolchains tc<x>; paths need adapting.

- relng.sh, pkng.sh: a release compiler of a worktree, then a packed toolchain of it
- lcount.sh (P=programs T=toolchains): functions compiled, std bodies checked; edit.sh: an edit by callgrind; clock.sh: an edit by the clock, in turn; stages.sh: its stages
- rb/: regex run time against a base std (runr.sh by instructions, tk.sh one task against eight)
- rsd.sh: a std that calls regexCopy directly, for a compiler built before its hook
- whyb.patch: prints each std body that is checked and who asked for it (WHYB=1)
- pre.sh: precheck with its own exit code; ct.sh: cargo in a worktree with its own target dir
