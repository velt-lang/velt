# Clock rows of a compiler against a release

`relj.sh` builds a release compiler in `$D/tip`, `lay.sh` lays it out as `scripts/package.sh` does
(`layout2.py`; the `velt` command with `--release`) and shows which linker it starts. `trees.sh` makes
a tree per side; `bench.py` renames each to one path for its turn.

- `SIDES="name=velt ..." bench.py <rounds> edit,check <programs> <tag>`: the rows. A side ending in
  `+p` has `VELT_UNITS_PACKAGES=1` (http-server from git at a tag), in `+a` `all` (sqlite too).
- `sure.py out-<tag>.json`: medians against the mean of 0.6.0 and its copy, with the range 95 of 100
  drawings of the rounds give, and in how many runs a unit was loaded from disk.
- `stages.py <rounds> build|check <program>`: stages and the check's passes side by side.
- `virmod.py`: functions and lines per module of two `velt build --emit=vir` outputs.

Don't set `VELT_STD_OBJECT_STATS` in a measured build: it adds an analysis and hundreds of lines.

`bench2.py` has the check with nothing changed (`again`); `first.py` and `first2.py` a new user's first builds, in an
empty home; `trees2.sh <name>` the trees of a side with the checkout's own http-server, `<name>+p` at the release's tag;
`fd3.py`, `fdmax.py` and `linkone.py` what a build waits for when its 64th file is opened, how many it has open, and
the linker alone.

`lists/`: the rows of 3b99569753 against 0.6.0 (`hh2` http_hello, `cs1` chat-server's check, `td1`
todo-api, `sm1` the small programs), and the functions in http_hello's executable: `-060` 2,116, as
many as its build compiled; `-join` 2,831 without those of the prebuilt modules (2,601 compiled in the
program, the rest from the cache's std objects). `nm <executable>`, names beginning `_V`, `_G` or `_R`.

Later rows: `fx1`, `fx2` the join with room for the open files (4a8f4bb179); `pg1` edf84d6d75 with it; and of 24825087d1
with it and 5e24a686c6: `nw1` regex, readFile, wordfreq, `nw2` http_hello and todo-api, `nw3` hello, `cs2` and `cs3`
chat-server, `ag1` and `ag2` the check with nothing changed, `first-*.txt` first builds.

`table-1a9637638d.txt` is the table of 1a9637638d against 0.6.0, from `fin1` to `fin8`. `kw1`, `kw2`: a9fc3c67d8 against
its parent d476e57ddc. `rx1` to `rx3`: a074050077 beside 1a9637638d. `stages-build-*.json`: the passes of six programs'
builds by std's unit, which `fit.py` sets against the functions looked at and left to the unit.

`b17go.sh`: the rows of 38e1086a9d against 0.6.0 and 1a9637638d (`lists/b17a.json` small programs, `lists/b17b.json` servers by path and by tag; read them with `sure.py`). `st17.sh`: a build against a check, by stages and passes (`lists/build-against-check-38e1086a9d.txt`, with what is open). `iow.sh` beside the rounds tells when the disk stood still. `bc.sh`: the rows of cf97d89bbd (`lists/bc*.json`).

`j2.sh`: the rows of 3bdd0410ff against 0.6.0 with 38e1086a9d beside them (`lists/table-3bdd0410ff.txt`; `j2+p` is the server by tag), with `regex_server.velt`, a server that reads a file and uses regular expressions (copied to `examples/` of each tree). `first3.py` and `first4.py`: first builds in an empty home and the edit after them (`lists/first-3bdd0410ff.txt`).

`first5.py`: the same with a home warmed by `velt cache warm`; `statw.py`: the stages of one such first build, warmed and empty (`lists/first-warmed-3bdd0410ff.txt`).

`first6.py`, `w7.sh`: first builds with one more server in the warm-up (`warm_pages.velt`) and without, with `log_server.velt` as a second measured server; `statx.py`, `prof.py`: the stages and the passes of lowering of a first build and an edit (`lists/warm-program-3bdd0410ff.txt`: what was found).

`programs/head` and `programs/v060`: the small programs of the rows (they differ in one literal of wordfreq, which 0.6.0 writes `Entry { … }`); readfile reads `examples/wordfreq.out` from the directory it runs in (`programs/wordfreq.out` here). `programs/other`: programs of the same kind that fill a cache before a measured one. `rel.py`: `--release` builds, the first in a warmed home and one after an edit; 0.6.0 takes the first clang of the machine unless `VELT_CLANG` names one (`zigclang`).
