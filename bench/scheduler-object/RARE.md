# Release scheduler sections

The first cut moves a marked or large scheduler definition only when
the program has all the symbols it needs, with matching signatures.
It keeps internal unmarked functions with one caller, clones and bodies
absent from the regular ELF symbols. The prebuilt side defines no state.
The program supplies the same words and TLS slots it uses itself.

| One worker | Base Ir | Trial Ir | Change | File bytes | .text bytes |
|---|---:|---:|---:|---:|---:|
| fanout_all | 312908590 | 314937914 | +0.649% | 445200 | 328021 |
| inline_all_await_element | 58198288 | 58204776 | +0.011% | 438032 | 322965 |
| all_small_runtime | 1632904062 | 1656910387 | +1.470% | 462488 | 343125 |
| all_converted_first | 1050440247 | 1065446609 | +1.429% | 469528 | 348757 |
| all_started | 759602942 | 759209502 | −0.052% | 460688 | 341909 |
| chan_wake | 957431152 | 957434425 | +0.000% | 428496 | 322389 |

For readFile the first build took 23.870 billion user instructions
against 24.875 on base and 0.694 on 0.6.0. For http_hello the corresponding
figures were 78.720, 81.628 and 76.178. File and .text sizes were 482864
and 365525 bytes for readFile, 1590792 and 1165897 for http_hello and
187248 and 114677 for hello (no scheduler). Plain and cleanup-pad objects
weighed 494696 and 522704 bytes, respectively.

The [readFile](readfile-top.tsv) and [http_hello](http_hello-top.tsv)
lists show the first reason for keeping each function, total lines in
that category, lines for that function and its LLVM symbol, largest ten
per category. The 316596 remaining readFile lines include 58467 refused
first for absent state and 46416 for an absent callee. The two reasons
overlap. For example, 60409 lines need both, counting the blockers
together. The 243 lines of checkExpiring kept for an incompatible
callback call held with a parameter that is readonly only in the general
object. A different calling convention is unnecessary.

## Reproduction

Use the installations and environment in README.md with a fresh hardware
table and the base IR from remarks.py. All builds here target Linux x86-64-v2.
The experiment materializes a proposed codegen cut from captured inputs.
The measured compiler still checks, lowers, optimizes and emits complete
units. The wrapper compares each unit and clang flags byte for byte before
substituting the prepared IR and attaching the sections with ld -r. Counts
include this wrapper, the input checks, clang and linking. Offline selection
and fact probing are excluded. This isolates what a cut at LLVM emission
could save. It is not a shipping compiler implementation.

```sh
export VELT_THREADS=1 VELT_JOBS=1 SCHEDULER_PAIR=word
chmod +x cut-clang.sh
python3 remarks.py chan_wake
python3 inventory.py
bash speed.sh rare
cases="fanout_all inline_all_await_element all_small_runtime all_converted_first all_started chan_wake readfile http_hello chat"
python3 rare_source.py $cases
python3 rare_object.py
python3 rare_plan.py $cases
python3 lines.py readfile http_hello
RARE_OUT=step1 python3 rare_run.py $cases hello
```

The chat-server replay rejected a compiler input different from the one
captured before the cut. Its line count of 2352355 was a plan only. No
trial chat executable or instruction count is included.

## Supplying absent dependencies on ELF

The second cut uses weak definitions of the plain scheduler's functions,
atomic words and thread-local values. The program can supply a strong
definition, including for a function it keeps for its own caller. A site's
specialization, an unmarked internal function with at most one caller and
a definition missing from the regular ELF symbols still stay local.
The plain object for Linux x86-64-v2 was 1898776 bytes. No cleanup-pad
version of this second trial was built.

| readFile, first release build | Base | Weak | Change |
|---|---:|---:|---:|
| Lines passed to clang | 337193 | 187397 | −44.42% |
| User instructions, including children | 24875304929 | 16174370812 | −34.98% |
| File bytes | 483504 | 570608 | +18.02% |
| .text bytes | 366101 | 437221 | +19.43% |

This moved 196 functions. The program printed the same output. A retained
symbol link showed a single strong definition of a program word and a
single weak definition of a word the program lacked. The two relocations
for nodePoll, one from each side, resolved to the same address.
The test checks the ELF symbols and addresses in this link. Other targets
would need their own checks. No change to the default release build is
proposed. The trial stopped at 187397 lines, over the 150000 limit and
over the 3% size limit. The earlier six run rows do not apply to this cut.
Only readFile was measured with the weak object at -O3 throughout.

```sh
python3 weak.py object readfile
CUT_DIR=weak-cut RARE_OUT=final-cut python3 rare_run.py readfile
python3 check_weak.py readfile
```

## Optimizing marked functions for size

The last comparison added `optsize` to 524 cold or noinline definitions
in the plain weak object. Clang still ran at -O3, including for large
unmarked functions. The script checks that stripping the added attributes
reproduces the earlier definitions and that no function has `minsize`.
The object was 1848272 bytes (486701 gzipped).

| readFile, first release build | Base | Trial | Change |
|---|---:|---:|---:|
| Lines passed to clang | 337193 | 187397 | −44.42% |
| User instructions, including children | 24875304929 | 16179984862 | −34.956% |
| File bytes | 483504 | 547056 | +13.144% |
| .text bytes | 366101 | 413413 | +12.923% |

The same 196 functions moved. The first build used the hardware counter
with a warm home and the pinned Zig. For comparison, 0.6.0 used 694293121
instructions. All seven outputs matched the ordinary release build.

| Cachegrind, one worker | Base Ir | Trial Ir | Change | File bytes, base → trial | .text bytes, base → trial |
|---|---:|---:|---:|---:|---:|
| fanout_all | 312908590 | 315976622 | +0.980% | 446544 → 537232 | 329365 → 399141 |
| inline_all_await_element | 58198288 | 58312453 | +0.196% | 438736 → 517272 | 323669 → 383125 |
| all_small_runtime | 1632904062 | 1681916664 | +3.002% | 463768 → 552992 | 344469 → 412453 |
| all_converted_first | 1050440247 | 1090952825 | +3.857% | 471960 → 560864 | 351253 → 418917 |
| all_started | 759602942 | 788416447 | +3.793% | 462096 → 554384 | 343317 → 414117 |
| chan_wake | 957431152 | 953671040 | −0.393% | 429200 → 514128 | 323221 → 388005 |

[Full counts](sizes-final.csv) include size changes and remaining IR lines.
Every file and code section grew by more than 3%. Three run counts also
exceeded 3%, including all_small_runtime before rounding. This rules out
shipping this object. The experiment ended here without a clock comparison,
a wider async run or a change to release defaults.

### Largest positive symbol deltas in readFile

| Function | Added bytes | Only reached through facts absent in readFile |
|---|---:|---|
| sched_run.turnsPoll_LA | 2642 | yes |
| sched_order.step_LA | 2037 | yes |
| ffi/read.readCString | 1734 | no |
| velt_obj string/concat.concat | 1627 | no |
| sched_node_handed.tryDecide_LA | 1507 | yes |
| sched_node.start_LA | 1435 | no |
| sched_node_handed.decide_LA | 1291 | yes |
| string/two_way.rfindTwoWay | 1239 | no |
| sched_order_pass.peek | 1189 | yes |
| velt_obj string/positions.unitToByteWide | 1101 | no |

The symbol comparison uses unstripped relinks. The saved base relink
follows the print edit and reuses the same library units. Symbol sizes
exclude padding, and decreases elsewhere offset some of these increases.
The last column describes static reachability. Start with unresolved
references in the program objects, omit definitions supplied by the
program and traverse references in the scheduler IR. Repeat with fact
reads replaced by their program values (only `inputInPoll` is true).
Both traversals follow mem2reg, SCCP, simplifycfg and ADCE. A symbol
that drops out in the second traversal contributes code because the
separately compiled scheduler cannot fold that fact.

Run after the weak comparison above.

```sh
export SIZE_COLD=1 RARE_OUT=size-result CUT_DIR=size-cut
cases="readfile fanout_all inline_all_await_element all_small_runtime all_converted_first all_started chan_wake"
python3 weak.py object $cases
python3 rare_run.py $cases
python3 size_report.py
python3 size_report.py growth
python3 size_reach.py
```
