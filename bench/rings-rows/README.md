# Rows of the rings

For the one table of every row over 1 % that the cycles of plain objects, arrays and captured variables
cost or win (instructions and clock, base and head, and against v0.6.0).

- `rings/*.velt`: the programs, each runs without arguments. `var_*`: closures and the variables they
  capture (300,000 rounds, the async ones 100,000); `events`, `events_page`: emitters with handlers that
  are taken off again; `store`, `store_list`: a store with a `Set` or a list of listeners; `props_page`,
  `noring`: a page that leaves a cycle each time, and the same without one.
- `build_ref.sh <name> <ref>`: a compiler of one ref for measuring (optimized, without debug
  assertions) with the release runtime beside it. 5 to 7 minutes on 4 cores.
- `rows_ab.py <out> <base> <head> [--jobs N] [--only TEXT]`: the nightly's programs and these at two
  refs, several at a time; a program whose object files are the same is not counted. 5 to 12 minutes for
  all 236. As root (each side's std is mounted at one path).
- `clock.py <rounds> <exe>...`: clock and resident size in turns; give a copy of the first as well.
- `run_ref.sh <name> [<baseline name>]`: the ref's own `bench/nightly.sh`, one program after the other.
- `mk_rings.py`: how the programs were made from their sources.

The paths in the scripts are one machine's: change them at the top, or set `RINGS_M`.
