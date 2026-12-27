Measuring kit for `velt check` and `velt build` (Linux). Set `B` (a directory of worktrees) and `S` (a scratch directory).
- `two.sh`: builds release compilers of given commits in `$B/walk`, lays each out as an installed toolchain in `$B/meas/pk/<name>` (`layout.py`, with 0.6.0's lld and kit; unpack that release to `$S/v060`). Copy the small `velt` of one layout into the next.
- `e.sh <name> args`: runs that toolchain (`UNITS=auto|always|off`). After building: `VELT_CLANG=/none bash e.sh <name> cache warm`, or no unit is there and everything goes whole.
- `f.sh <check|build> <rounds> <name:units,...,060>`: medians by stage for four programs (`ab.py`). Each compiler needs a source tree of its own, all sorting the same way against std's path.
- `run.sh`, `tree.py <callgrind out> <function> <depth> <min millions>`, `cmp.py`: instructions, whole against by the unit.
- `loop.velt`, `same.velt`, `none.velt`: cost of a dispose by name on virtual calls.
