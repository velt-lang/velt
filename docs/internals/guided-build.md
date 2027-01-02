# The guided build of the release compiler

The compiler of a release (`bin/veltc`) is built guided by a profile: `velt` is built instrumented,
run on a fixed list of programs, and built again with the counts of those runs, from which rustc
decides what to inline, how to lay out branches and which functions to keep together. It changes
nothing of what the compiler does. An ordinary `cargo build --release` and CI don't use it.

- `scripts/guided-build.py` does all of it, on every system: `profile` (the instrumented build, the
  training, the merge), `build` (the compiler with a profile) and `measure`.
- `scripts/guided-build.txt` lists the training programs and what is done with each: a check, a
  debug build, builds and checks after an edit, a release build, a session of the language server.
  It also lists the programs `measure` times. None of those, and no program of `bench/`, is trained on:
  a gain on a trained program says nothing about a user's.
- Both start from std's unit, as a user's checks and debug builds do, and the servers also from the
  unit of std with their packages (`packages` in the list). That one is made in the foreground there:
  what `velt` makes in the background is off, since it would still count while the counts are merged,
  and run beside what is timed. The unit with packages takes those of a path too
  (`VELT_UNITS_PACKAGES=all`), where a user's has the fetched ones.
- `scripts/package.sh --profile <file>` and `package.ps1 -ProfileData <file>` package the compiler
  built with that profile, and everything else as without it. The runtime that programs link is
  never part of it.

By hand, on the system it is for:

```sh
python3 scripts/guided-build.py profile dist/profile/velt.profdata
scripts/package.sh --profile dist/profile/velt.profdata
# or the compiler alone, and what it brings
python3 scripts/guided-build.py build dist/profile/velt.profdata
cargo build --release -p veltc --bin velt
python3 scripts/guided-build.py measure target/release/velt target/guided/<host>/release/velt
```

## What ends it

There is no fallback to a plain build: to release without the guided one, set `guided: false` for the
target in the matrix (the failed job says so too). The script ends with an error, and the release
job with it, when

- a training command fails, or the language server answers with an error;
- no training run started from std's unit, or a server's not from the one with its packages;
- the profile is empty, or counts nothing in one of the compiler's crates (`CRATES` in the script);
- the profile was made from other sources or by another rustc: `<file>.source` beside it has their
  hash (`crates/`, `Cargo.lock`, the toolchain);
- LLVM says that the counts of a function don't fit its code;
- the guided compiler overflows its stack on a chain of 10,000 method calls. A chain is checked link by
  link, each inside the check of the next, and what the profile inlines into a function on that way is in
  its frame for every link. So such a function asks the rare questions in functions that are never
  inlined (`body/expr/call.rs` `told_call`, `by_kind.rs` `special_call`): before, two frames had
  grown from 2.5 KB to 9 KB each, and a link took 22 KB. `SEMA_STACK_BYTES`
  (`crates/velt_sema/src/sema_stack.rs`) is the stack's size, twice as much on Windows.

## Which targets

`guided` in the build matrix of `.github/workflows/release.yml`, per target. A profile is only for the
system and processor it was made on, so each target is trained in its own job, on its own machine.
A target is switched on when `measure` has shown a gain there:

```sh
gh workflow run release --ref <branch> -f guided=all -f measure=true
```

builds every target guided, publishes nothing, and writes each table into its job's summary.

## The bytes of a build

Two release builds of one commit don't have the same bytes, and never had: mimalloc's C sources put
the time they were compiled at into `velt` and into the runtime. A guided build adds to that: the
profile is another one each time, since the compiler's threads take their work in another order. The
release job keeps its profile as the artifact `profile-<target>`, so that a build can be made again
with it.

What the compiler makes doesn't depend on it: a guided and a plain compiler of one commit write the
same VIR, LLVM IR, messages and executables.
