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
