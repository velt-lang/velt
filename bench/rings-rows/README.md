# Rows of the rings (work in progress: the scripts, no numbers yet)

For the one table of every row over 1 % that the cycles of plain objects, arrays and captured variables
cost or win (instructions and clock, base and head, and against v0.6.0).

- `rings/*.velt`: the programs, each runs without arguments. `var_*`: closures and the variables they
  capture (300,000 rounds, the async ones 100,000); `events`, `events_page`: emitters with handlers that
  are taken off again; `store`, `store_list`: a store with a `Set` or a list of listeners; `props_page`,
  `noring`: a page that leaves a cycle each time, and the same without one.
- `build_ref.sh <name> <ref>`: a compiler of one ref for measuring (optimized, without debug
  assertions) with the release runtime beside it.
- `run_ref.sh <name> [<baseline name>]`: the ref's own `bench/nightly.sh` with that compiler, these
  programs as `bench/rings` and `bench/typical`, rows over 1 % marked.
- `mk_rings.py`: how the programs were made from their sources.

The paths in the scripts are one machine's: change them at the top.
