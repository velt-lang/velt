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
O3 (only the executor compiled by clang at -O3). The wrapper changes the flag
when the compiler creates the pair, before writing the manifest. The program and
all other hook objects use the original flags. Use one worker and 15 clock rounds
by default. The script keeps cachegrind files for `cg_annotate` and raw times in
JSON. Give names without extensions to select individual rows. The servers bind
ephemeral ports. Measurements use plain HTTP GET of / for http_hello and /stats
for chat. The instruction count per request is the difference of 1,100 and 200
requests divided by 900. Wall time is microseconds per request after 100 warm-ups.

Clang traces are replayed separately three times. Each pass with a named function
is charged to its module once. The figures include inlined bodies at their callers
and exclude passes that cannot be assigned to a function.
