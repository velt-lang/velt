Call counts per keep-alive `/json` request (#4522), not for merging.

1. Copy a std tree out (`git archive <ref> std | tar -x -C <dir>`), then patch it with `add-counters.sh <dir>`. That adds local counters, printed on the `VELT_SCHED_DEBUG` line: `recv` with data, `recv` that found nothing, `tryRead` answered by the readiness gate, `send`, short `send`, and `recv`/`send` made on a thread whose reactor isn't the socket's.
2. Build `../server.velt` against each tree (`VELT_STD=<dir>/std velt build ../server.velt -o $S/te<A|B|C>`), debug.
3. Run `S=<dir> jcount.sh`. The knobs are `VARIANTS`, `THREADS` and `LEAD` (`VELT_SCHED_LEAD`).

Variants (#4535): `v1.diff` (a task run off its home takes its home and socket along, `sched_io_table.velt` `follow`), `v3.sh <tree> <max>` (at most `<max>` tasks lent per turn), `lend-counters.sh` (lent tasks and lending turns, after add-counters.sh).
