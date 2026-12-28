# Build benchmark

What `velt check`, a debug build and a `--release` build cost, per stage, for the programs of
`programs.txt`: a hello, the sync and async twins of one file read (`programs/`), the notes CLI and
the todo API (`examples/apps`), the HTTP hello (`examples/http_hello.velt`), a generated 10,000-line
application (`bench/compile/scale/app.py`) and a golden that fetches from its own server.

Each program and mode runs in four states of the build cache: `cold` (empty), `warm` (the same
build again), `body` (one `console.log` added at the top of `main`) and `let` (one module-level
`let` added to the main file). Every build compiles (`VELT_BUILD_STAMP=off`), so `warm` measures
what the caches give a rebuild.

```sh
cargo build --release -p veltc                              # a release compiler
WORK=/tmp/bb CG=0 bench/build/measure.sh                     # wall clock, best of 3, in order
for p in hello sync_fs async_fs notes_cli http_hello todo_api app10k fetch_loop; do
  WORK=/tmp/bb RUNS=0 bench/build/measure.sh $p &              # instructions, side by side
done; wait
WORK=/tmp/bb bench/build/go_ref.sh                            # Go's vet and build, if go is here
bench/build/table.py /tmp/bb/results.txt "<machine, commit>"
```

`measure.sh` takes the compiler from `VELT` (default `target/release/velt`) and passes any `VELT_*`
variable through, so `VELT_UNITS=2 bench/build/measure.sh` measures a build by units. With
`VELT_UNITS_DISK` too, a build that no unit on disk serves is whole-program and makes no unit
unless `VELT_UNITS_MAKE=1` is set, saying so only on stderr (`velt-units: no std unit on disk`):
make the unit first and check that the measured runs print `std's unit loaded from disk`, as
`units_rows.sh`, `units_check.sh` and `units_edit.sh` do (they stop otherwise). Compare two
compilers on one machine, interleaved, and use the instruction counts (cachegrind, every process
a build starts) for changes of a few percent: wall clock moves with the load.

`servers.py` compares two toolchains, a release and the one `scripts/package.sh` makes, on the
example servers and those of `servers/`: check, build and run until the port answers, cold and
warm, by time or (`--count`) by instructions.

`edit_chains.py` checks results, not time: it builds a program, edits it five times as a user would
and compares each build over a used cache with one from nothing.

`small.py` compares toolchains on seven small programs (`programs/small`, two goldens and
`examples/wordfreq.velt`) after a one-line edit: `count` by instructions, `time` by the clock with the
first toolchain measured twice as the control. Each row says whether the check went by std's unit.

Also here: `check_vs_go_vet.sh` (`velt check` of hello against `go vet`, interleaved by
hyperfine) and `samply_top.py` (the top functions of a samply profile of a build).
