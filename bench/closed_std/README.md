# How fast a build is when std's bodies are closed

What a build of a small program takes when the front has only signatures of std to look at: the least any way of
shipping std compiled can reach (#7066). The programs of a cut std are built, never run: each body is a call of C's `abort`.

- `cut.py <std> <out> <list|all>`: a copy of std in which the body of every function and method that is neither generic
  nor a generator nor a constructor is cut. `listA.txt`: files and regular expressions; `listB.txt`: also strings, output,
  the heap, the CPU check, numbers.
- `prune.py <cut std> <out>`: takes out what nothing names any more, so modules that served only bodies aren't loaded
  (`sig` in the lists). `hold.txt`: modules the compiler asks for by name.
- `laycut.sh <name>`: a packaged compiler with that std, its snapshot, unit and hook objects made from it.
- `floor.py <rounds> debug|release <programs> <tag>`: the rows, in turn, against 0.6.0 and a copy of it. It uses
  `bench.py` of the branch `claude/rows-join-wip` (bench/rows-join), with everything in one directory.
- `irs.py`: what clang gets per program, in functions and lines. `lnk.py`: what linking the hook objects costs.

`lists/`: compiler 3bdd0410ff. `fd` debug, `fs` debug with `sig`, `fr10` `--release` with `sig`, `fr` with `listA.txt`'s.

The link is too good in the cut columns: their hook objects are cut too (580 KB against 5,447). Take the link of the
ordinary std in its place: 3 to 10 ms more in debug, 12 to 16 in release.
The `sig` side has no std unit and no executor object, as neither can be made from it.
