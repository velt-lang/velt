# The compiler against the last release

`against.py` compares two installed toolchains: how long checks, debug builds and release builds take for a
fixed set of programs, in the states a user has them in, and how much memory and how large a program they
make. A row that is worse than the release beyond its own noise, or that can't be measured, is an error.

    tar -xzf velt-0.6.0-x86_64-unknown-linux-gnu.tar.gz -C /tmp/old
    scripts/package.sh --no-archive
    bench/release/against.py --old /tmp/old/velt-0.6.0-x86_64-unknown-linux-gnu \
        --new dist/velt-<version>-x86_64-unknown-linux-gnu --out /tmp/against --md table.md

- `--set small` (the default): small programs and two servers. `--set all`: also a JSON service and plain
  classes of 20,000 and 100,000 lines, and a user interface.
- `--measure clock` needs a machine with nothing else to do. `--measure instructions` doesn't, and takes far
  longer.
- `--cores 1,4`: both, in turn.
- Give both the same clang (`VELT_CLANG` or `VELT_ZIG`), or a release build compares two clangs.

Its header says what each row is. `programs/` has the small programs, and `programs/v<version>/` one that a
release needs written another way.

A program somebody finds slower than with a release gets a row here, in the change that mends it.
`crates/veltc/tests/build_counts.rs` counts the compiler's work for such programs on every pull request.
