# Release executor results for #7066

Keep the complete scheduler object off in native release builds. The worst
five completed rows still use 13.53% to 19.51% more instructions with a
fixed import budget. None meet the 3% limit. The switch is experimental.

## Build cost

Linux x86-64, Zig 0.17.1, clang 22.1.8, warmed installation and separate
copies of the warm cache. Billions of retired user instructions per first
build / after adding one print. One measurement of each with `icount`,
including all children. SQLite C was present for all three chat-server builds.
The program is `bench/chat/velt/server.velt`. The table uses 59a6835db6 as
base and the same compiler with the B switch for the original object at -Os.
The later group split and import experiments are separate from these counts.

| Program | 0.6.0 | Base | B | B file / .text vs base, first |
|---|---:|---:|---:|---:|
| readFile | 0.694 / 0.673 | 24.875 / 5.296 | 4.974 / 4.962 | +4.66% / +0.13% |
| http_hello | 76.178 / 74.962 | 81.628 / 54.622 | 53.651 / 31.119 | +1.02% / −2.59% |
| chat-server | 106.539 / 103.903 | 204.465 / 175.366 | 166.490 / 97.935 | −0.39% / −2.04% |

[Raw counts, sizes and clang units](builds.csv). The readFile edit gets
five cache hits in six units on base. Clang sees 2,887 lines. B leaves just
one unit, all 50,916 lines recompiled. In this edit's timing diagnostics
the sema CPU figure fell from 1,865 to 605 ms and lowering from 425 to
116 ms. Code generation rose from 570 to 2,842 ms CPU. The host was
busy and these are individual stage observations, unsuitable for clock
comparisons. The edit still takes over seven times 0.6.0's instructions.

## Run cost

Cachegrind instruction changes relative to base with one worker. These
are the five largest regressions among the first 14 programs with all
three decreasing limits complete. Those 14 already included ten above
3% at each limit. The full sweep was stopped there. Flat 320 was run
only on the five. No claim about the worst of all 51 follows from this
sample.

| Program | 160 | 320 | 960 | Flat 320 | Base to flat file bytes |
|---|---:|---:|---:|---:|---:|
| fanout_all | +19.51% | +19.51% | +19.50% | +19.51% | 446544 to 470224 |
| inline_all_await_element | +18.48% | +18.48% | +18.48% | +18.48% | 438736 to 482832 |
| all_small_runtime | +17.88% | +17.88% | +17.88% | +17.88% | 463768 to 482720 |
| all_converted_first | +15.28% | +15.28% | +15.28% | +15.28% | 471960 to 486944 |
| all_started | +13.53% | +13.53% | +13.53% | +13.53% | 462096 to 479376 |

[Raw counts, code and file sizes and import counts](async.csv). All four
limits produced identical files for each of the five programs. For example,
all_small_runtime imported 52, 104, 296 and 170 bodies, respectively.
All four binaries still performed about 1.925 billion instructions vs
1.633 billion on base.

The complete executor made await_deep go from 2,195,226,807 instructions
to 2,933,728,012 at -Os and 2,833,727,391 at -O3 without size attributes.
Forcing inlining by hand helped that row but missed inline_all_await_element.
The rule used the original bodies of the paired -O3 object, with a
decreasing limit of 75% per call depth or a fixed limit. Providing the
program's handedRejections flag brought chan_wake from +5.29% to +1.71%
at 320. Programs with and without the flag gave the expected output.
Missing and inverted values both failed the build in both cases.
The general pair was 4,130,960 bytes with the flag and import support,
against 3,545,848 for the initial pair. The separate fact probe is a
measurement technique. A production version would require the program's
own lowering to supply the value.

## Why the inliner made different choices

The five regular builds used to obtain LLVM remarks reproduced the original
executables byte for byte. No matched imported definition or matched direct
call site in the three examples below differed in noinline, alwaysinline,
inlinehint, cold, minsize, optsize or calling convention. Linkage changed
from internal, hidden or dso_local to available_externally with hidden or
dso_local visibility. The inliner also sees a different number of callers.

- In fanout_all LLVM inlined sched_node.start into sched_share.startDriven
  at cost −12,950 against 250. In the general object LLVM rejected the call
  at 1,815. The body has 621 instructions after mem2reg and simplifycfg.
  The analogous single-caller inlines in inline_all_await_element included
  startWorkers at −6,630 and sched_share_drop.release at −14,020.
- The regular program already lacks the individual outer hook calls by the
  time clang sees it. In fanout_all the imported start, all, await_ready
  and await_tick cost 255, 510, 285 and 495 against 250. In all_small_runtime
  the corresponding costs were 255, 480, 285 and 495, and handled cost 850.
  In inline_all_await_element ready and tick cost 285 and 495 against 250,
  with a threshold of 45 at colder sites.
- The object missed node.release into its drop callback at 250 against 250.
  The allocator wrapper has noinline in both builds. `velt_opt/heap_calls.rs`
  chooses the direct heap hook for a constant size and builds the out-of-line
  wrapper for a dynamic size. Importing the wrapper later preserves that
  earlier decision. The hand experiment forced inlining of the wrapper and
  of release. The size rule does neither.
- `velt_codegen_llvm/src/function/mod.rs` sets function marks from the
  Velt attributes, return paths and inlining caps. The caps also affect
  call-site marks. The only other differing mark seen in the whole-object
  comparison of the three was a cold noinline schedExit in the ordinary
  all_small_runtime build. It was absent from the matched imports.

Use `remarks.py` on the five names, then `marks.py` on the plain half's
LLVM file and `misses.py` on its .remarks file. To regenerate the tables
from saved rows use `python3 report.py closing` and
`python3 report.py builds closing`. No release switch was enabled by
default, and this trial did not run the release golden, allocator or
platform qualification suites.
