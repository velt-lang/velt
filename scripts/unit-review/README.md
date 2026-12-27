# Scripts for reviews of std's unit

`$RV` / `RVDIR` is a work directory with worktrees `px` and `src4`, a build directory `target` and results in `w`;
`VELTDIR` the clone. Replace them first (`sed -i`).

- `pick3.sh <sha>…`: cherry-picks into the joined head; a conflict in the unit's FORMAT line alone sets 0xcc.
- `s4.sh <cargo args>`, `j3.sh` (build, copy compiler and std to `w/jn3`), `j4.sh` (a joined head's round).
- `lk_*`: 113 programs of a package's callbacks under a lock, whole and with the package in the unit (#7719).
- `cc.py`: 372 programs with C callbacks, `velt check` with and without the table of std (#7751). It needs a std
  with `lib/std-snapshot` made by `velt cache std-snapshot --out`; its count of `used` must not be 0.
- `rx_*`: 54 programs of regular expressions, records and members of an `any`, against Node (#7746).
- `mk.py`, `kn.py`: which commands find or make the unit with a package; an installed toolchain (#7721).
- `dmg.py <n> <seed>`: damaged units under a memory and time limit (#7704).
- `rounds.py`, `rounds_6c6b3f35ba.txt`: rounds of goldens' checks, whole and by the unit: `[whole, unit, name, why]`.
- `unlisted/`: variants of the program of `units_unlisted.rs`.
