# Cold exit on a failed assertion

Run on Linux x86-64. Give the following directories their own copies of
velt, libvelt_support.a and std. Use the same flags for each compiler
(release, opt-level 1, no LTO, 16 codegen units, incremental off). Set
VELT_ZIG to the pinned Zig 0.17.1 and ICOUNT to a user instruction counter
that follows children and prints `icount <n> instructions` on stderr.

- old is 9317237c2a, train is 6b549d3252, candidate has both changes.
- in holds w_castslot.velt, w_casthot.velt and w_anyslot.velt, and a copy
  of bench/any_subclass_calls.velt.
- For old, run the inner loops of train-stats.sh once with s=old. Then run
  `bash train-stats.sh` here. Check that the counter permits hardware events.
- For wall time, on a quiet machine, run `DEST=turns taskset -c 4 python3
  e-clock.py` from the same directory. A is old, B and C are copies of
  train, D is candidate. The script compares outputs on every turn.
- In train-prices, put fresh copies of the train and candidate compiler,
  runtime and std in base and head. Run `bash /path/to/e-prices.sh` there
  with VELT_REPO pointing at the checkout and SIGX_KIT at the prepared
  bench/sigx_page kit. Set SLOT to a scheduling wrapper for page builds
  if necessary. Keep at least 12 GB free.
- Run `python3 e-summary.py` in the parent directory for instruction and
  size comparisons. The server runs five times per side and backend.
