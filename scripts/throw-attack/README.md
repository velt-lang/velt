Programs that try to make the solver of what can throw (crates/velt_vir/src/lower/can_throw) miss a throw. Work material,
not for a merge.

- `node gen.mjs <dir>` (also gen2, gen3, gen4; the folder must exist): 38, 48, 51 and 35 ways a throwing function travels, each called several ways.
- `KIT=<dir with velt, its runtime and std> tri.sh <file>`: solver on, off, and on with the common error, against Node 22. All should say `node`, or the same as `off`.
- `KIT=... ZIG=<pinned zig> rel.sh <file>`: `--release`, `--release` with the common error, and by units.
- `task1.velt`: throws in tasks on other threads (`VELT_THREADS=4`), no Node twin.
- `python3 faults.py <checkout>` puts six faults into the solver, one chosen as the compiler runs by `FAULT=1` to `6`; then `KIT=... fault.sh "<n> <file>"` for the lines of `faults.list` (paths below the folder the generators wrote g, g2, g3, g4 into). At 755b87db6f faults 1 and 2 crash the program (signal 11); once the compiler checks values and slots they must be an ICE.
