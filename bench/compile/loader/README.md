# Parallel loading experiment (#7066, step 2)

Keep this for step 6. Parsing in groups cut median loading time by 59 ms
on the large service. The check as a whole gained 0.65%, below the 3%
target and smaller than the difference between two copies of main.
There is no case for shipping this change on its own.

Linux x86-64, release compilers, base 59a6835db6 and b32fe2f13c4.
Four cores, 15 rounds in rotating order after warmup. Each compiler had
its own home, build cache and inputs. Sharing a home changed the previous
check remembered by units_pay and caused extra loads. Those runs were
discarded. All 180 timed checks below had one load each.

| velt check -v, best / median ms | Main | Main copy | Groups |
|---|---:|---:|---:|
| Service 99,053 | 1781 / 1835 | 1792 / 1876 | 1745 / 1823 |
| Load | 165 / 183 | 165 / 179 | 111 / 124 |
| Sema | 1610 / 1644 | 1613 / 1696 | 1626 / 1696 |
| Service 19,727 | 360 / 380 | 363 / 381 | 346 / 358 |
| Chat server | 359 / 386 | 357 / 366 | 356 / 370 |
| Hello | 26.62 / 28.01 | 26.71 / 27.97 | 27.04 / 27.75 |

The extra 52 ms in median sema on the large service occurred on the
unchanged copy too. Stage medians do not add. Median / maximum peak RSS
in KiB was 444836 / 445428 on main and 453624 / 475184 with groups
(+1.98% / +6.68%). Chat used no helpers but its median peak rose 3.15%.
Check peak memory again before integrating. The median user instruction
changes for one, two and three files were +0.032%, +0.075% and +0.033%.

The loader sent 439, 88 and 122 files to the groups for the two services
and classes respectively, with no reparses. Chat, hello and the sigx page
(452906f) had no group of 16 new files. The page reported an error at
render-core.ts:508 after 68 rounds. All 202 loader tests passed. The full
golden VIR comparison, other platforms and the wider core sweep remain
unverified.

## Step 6

Keep path resolution, deduplication and committing diagnostics in order.
Reuse the parser stack and the text attached to each read. If a number
changes, discard that parse. Measure again after parallel checking changes
the fraction spent in loading. Look at batch widths and peak memory before
lowering the threshold. Compare against an unchanged copy again.

## Reproduction

Use three installed release prefixes with matching caches, named
`loader-main`, `loader-copy` (a copy of main) and `loader-trial`. Set
`S` to the source tree, `VELT_ZIG` to its pinned Zig and `ICOUNT` to the
Linux command that counts user instructions including children. Run in
a fresh work directory on a quiet machine.

```sh
scripts=$S/bench/compile/loader
bash "$scripts/inputs.sh"
python3 "$scripts/rows.py" small hello two three --count
python3 "$scripts/rows.py" clock
python3 "$scripts/rows.py" widths service99 service20 classes http --pair --rounds 0
```

For the initial breakdown only, run `profile_main.py` in a disposable
export of 59a6835db6 on Linux x86-64. Build that copy in release mode
and prepare its own installation as `profile-prefix` and home as
`profile-home`. Install the dependencies in `new/bench/chat/velt` there.
Run `python3 "$scripts/count.py" 3 load.csv` in the work directory.
The counters are exclusive. In the large service's warm unstamped check,
reads and user parsing took 5.33 and 121.35 ms of thread CPU, together
6.18% of whole-command instructions. There were no probe content hashes.
Resolution took 39.12 ms, snapshot and std decoding 7.43, global detection
47.43 and registration 4.42 of 262.68 total. Conditional globals remain
in the residual. To inspect callers separately, use Callgrind on
`veltc check -v service99/main.velt` in `new` with that home and
`callgrind_annotate --inclusive=yes`.
