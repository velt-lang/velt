# Release executor measurements

Run on Linux x86-64 with the pinned Zig. Use an absolute, empty scratch directory
`D`, the absolute path `OLD` to an installed 0.6.0 toolchain, and a release Cargo
target directory. Both `velt` and `libvelt_support.a` must be built in that directory.
The compiler under test has the B switch in `std_hooks/prebuilt.rs`.
Keep the source and build paths the same throughout.

```sh
export S=$PWD D OLD VELT_ZIG CARGO_TARGET_DIR
cp bench/scheduler-object/*.py bench/scheduler-object/*.sh "$D/"
cd "$D"
chmod +x clang.sh
bash prepare.sh
python3 build.py old-warm
python3 build.py warm
python3 build.py rows 5 readfile,hello,wordfreq
python3 build.py rows 3 http_hello,chat
bash speed.sh
python3 runs.py
python3 calls.py
python3 test_hot.py
bash speed.sh hot
python3 variant.py hot
bash speed.sh wide
python3 variant.py wide
python3 build.py rows 3 readfile,http_hello base,B,fast,hot,wide
python3 trace.py ir-readfile-B/first
python3 check.py old,base,B readfile
```

For the split experiment, first prepare `install` with the original B trial, then
rebuild the compiler with the change to `units::by_content`. The two new arms use
that compiler with the regular settings and with `VELT_UNITS=auto`.

```sh
python3 build.py split-warm
python3 build.py rows 5 readfile,hello,wordfreq old,base,split,auto
python3 check.py old,base,split,auto readfile hello wordfreq
```

The two compilers use their own examples, chat server, SQLite and HTTP package.
The small programs are standalone. Package installation and cache warming happen
before timing. Each repetition rotates the order of the arms. The first build gets
a fresh copy of the warmed cache. Its edit adds a print on one line and builds to
the same output. The numbers are minimum and median milliseconds. The separate
diagnostic pair captures the input of each clang invocation, prints the total lines,
definitions and stripped bytes and saves the object lookup log. The compiler's
`--timings` report supplies the sema time in `check.py`.

The run columns are base, a byte copy of base, B (the existing paired object), and
full (the fast install, with only the executor compiled by clang at -O3). The
wrapper changes the flag and strips the minsize and optsize attributes when
the compiler creates the pair, before writing the manifest. The program and
all other hook objects use the original flags. Use one worker and 15 clock rounds
by default. The script keeps cachegrind files for `cg_annotate` and raw times in
JSON. Give names without extensions to select individual rows. The servers bind
ephemeral ports. Measurements use plain HTTP GET of / for http_hello and /stats
for chat. The instruction count per request is the difference of 1,100 and 200
requests divided by 900. Wall time is microseconds per request after 100 warm-ups.

Use `IR_ONLY=1` for instruction counts alone, then `CLOCK_ONLY=1` with the same
inputs. For attribution, `calls.py` relinks the same objects with names and
counts Callgrind edges into scheduler, channel and heap functions across all
async inputs. It reports the smallest set covering 95% of these calls.
`bash profile.sh await_deep fanout_all chan_wake` writes per-function counts.

The hot and wide experiments are compiler probes for the three Linux programs
in `variant.py`. They take functions directly from the IR used to create the
object. The program imports only function bodies, external references and
immutable constants. Worker startup stays in the object, as do the poll and
drop callbacks. The hot variant imports the box and start hooks and inlines
allocation for the box and release in the object's callback. Wide also imports
node.start and inlines wake and pollJoin within the object. These probes are
restricted to programs linking the plain half of the pair. They are separate
from the compiler's B switch and are never used for correctness tests.

To list bodies checked, temporarily apply `bodies.patch` to a clean tree and
build a debug compiler. Use `VELT_PREBUILT_HOOKS=fill` twice on readFile with
`VELT_TRIAL=B`. With the same paths and home, build it again using
`VELT_SEMA_TIMINGS=1 VELT_STD_OBJECT_STATS=1` with and without the switch.
The lines containing `STD-BODY` give the module path and function name.

Clang traces are replayed separately three times. Each pass with a named function
is charged to its module once. The figures include inlined bodies at their callers
and exclude passes that cannot be assigned to a function.

## Imports by size

The rule experiment starts with the same IR as the clean -O3 pair. It uses
`opt -passes=mem2reg,simplifycfg` to count instructions only. The wrapper gives
clang the original bodies. Every directly referenced definition under the
limit is available for inlining. At each subsequent call depth the budget
falls to three quarters of its previous value. Local names that can now be
referenced across modules have hidden visibility in the object. The program
gets no extra definition of mutable data. The harness checks which half of
the pair was linked before taking an instruction count.

After the preceding measurements use the following commands.

```sh
bash speed.sh rule
LIMITS=320 python3 rule.py chan_wake
python3 rule.py
bash memory.sh
python3 size.py B fast hot
```

The single-worker group excludes `timers_churn_yield`, which pins work to
workers 1, 2 and 3. Use four workers for that separate probe. For a build
count run `chmod +x cgclang.sh` and `python3 count.py chat old base B`.
This counts the compiler process and the pinned clang invocations separately.
It serializes clang under Cachegrind. The linker and Python are outside those
counts. Preserve the warmed SQLite artifacts when copying both trees.

To see the facts the full program notes, use `python3 facts.py chan_wake
channel_pipeline http_hello` and `python3 test_facts.py`. The control
`python3 break_facts.py` removes the check and must fail. These probes are
compile-only and use a separate std copy. The `solo` object experiment was
rejected by the object compiler because it reads a fact that is off. No
specialized object from it is usable.

## A program constant for handed rejections

The word experiment keeps the general pair. The hook source in a separate
installation still asks `stdUsed("handedRejections")`. When the answer is
yes it reads a byte supplied by the program. The reader becomes an LLVM
load before clang builds the object. Only the unit containing `velt_main`
defines this constant. Nothing in the runtime implements the reader.

This is a measurement of a proposed compiler change. A separate lowering
of each fixed input records its facts in advance. The wrapper checks the
requested value against that output and its control marker. Regenerate
the probe for changed inputs. A real implementation would use the facts
from the same lowering and include the value in the unit cache key.

```sh
export SCHEDULER_PAIR=word VELT_THREADS=1 VELT_JOBS=1
bash speed.sh word
python3 facts.py chan_wake channel_pipeline readfile http_hello chat
python3 test_word.py
python3 rule.py
LIMITS=-320 python3 rule.py
python3 explain.py
python3 report.py
```

Negative limits mean a fixed absolute limit at every depth. The comparison
with the forced imports reads the saved IR. The rule does not consult the
list in `hot.py`. The async report includes the three busiest calls on the
plain -O3 comparison build, measured separately with Callgrind.

For build rows, set `ICOUNT` to an absolute path to the Linux instruction
counter that runs its arguments and reports `icount N instructions` on
standard error. It uses inherited user-space retired instructions. Each
row includes the compiler and all children, including the linker. The
gross count includes the Python IR transformation. A nested counter
measures just that transformation so the table can also show the
difference. Both numbers exclude the separate fact discovery pass.
Use a new COUNT_DIR for a new run. The report reads the default, hardware.

```sh
export ICOUNT
chmod +x iclang.sh
python3 build_counts.py readfile,hello,wordfreq,http_hello,chat old,base,B,160,320,960,flat
python3 report.py builds
```
