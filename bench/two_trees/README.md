# Two compilers side by side

Two checkouts, each with its release build in `target/release` (`cargo build --release --workspace`), over one work directory. Linux; `VELT_ZIG` names the pinned zig.

- `check.py`: seconds, rounds and peak memory of `velt check` and a debug build, after `velt cache warm`, the median of five runs in turns.
- `edit.py`: `velt dev`'s reload, or a debug build, after a one-line edit.
- `run.py`: instructions (cachegrind) of release and debug programs; `http:<name>` counts a request.

A `velt` built in a checkout keeps its build cache in its `target` directory, not in `VELT_HOME`: a changed std needs `VELT_BUILD_CACHE` of its own. An HTTP row depends on how often the server goes idle between requests: count it several times on a quiet machine, with `RUNS=1` of `bench/http/count.sh` in turns (one count here said +27 % where nine said +2.6 %).
