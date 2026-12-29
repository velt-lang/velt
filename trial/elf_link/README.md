# Linux x86-64 final link experiment

Run in a separate scratch directory. This is a measurement of one property of the compiler executable. Only the trial's second executable has a fixed image address. That also affects the default JIT host, which starts another copy of the compiler.

Start with a checkout matching the guided profile and its adjacent .source file, the matching unpacked toolchain, and the same Rust toolchain as the profile. Set REPO, PROFILE, PKG, HERE (this directory), VELT_ZIG and ICOUNT (a command that runs its arguments and reports the total instructions including children as "icount N instructions") to absolute paths. Use an empty target directory, four CPUs and one compiler build.

```sh
export ELF_RUN=$PWD CARGO_TARGET_DIR=$PWD/target CARGO_BUILD_JOBS=4
chmod +x "$HERE/elf-cc"
(cd "$REPO" && python3 scripts/guided-build.py build "$PROFILE" -- "-Clinker=$HERE/elf-cc")
wc -c pie fixed
grep -c R_X86_64_RELATIVE *.rels
grep -E 'NEEDED|FLAGS' *.dynamic
```

The wrapper uses the same object files, archive members and dynamic export lists twice before rustc removes the temporary files. It changes only the final link mode. The code generated for the input objects stays position independent. The wrapper checks the ELF types and rejects text relocations. Verify that both compilers give the same version and match the toolchain's kit stamp, including the abbreviation of the git revision.

```sh
set -eu
for side in a b; do
  mkdir "$side"
  cp -a "$PKG"/{bin,lib,share,std} "$side/"
  file=pie
  if [ "$side" = b ]; then file=fixed; fi
  cp "$file" "$side/bin/veltc"
  for part in hooks generator-host std-snapshot std-unit; do
    env -u VELT_STD VELT_BUILD_CACHE=off "$PWD/$side/bin/veltc" cache "$part" --out "$PWD/$side/lib/$part"
  done
done
cp -a a c
cmp a/bin/veltc c/bin/veltc
for phase in prep dev; do
  timeout -k 10 900 taskset -c 0-3 python3 "$HERE/measure.py" "$phase"
done
timeout -k 10 900 taskset -c 0-3 python3 "$HERE/measure.py" count 3
timeout -k 10 900 taskset -c 0-3 python3 "$HERE/measure.py" clock 41
```

Each side has a separate warmed home. The harness checks the unit, scheduler object, output and five live edits separately. A and C give the control. The CSV files report a randomized order within each round after discarding one warm-up. CPU and fault counts are from wait4, including children. The clock uses wall time too. Run on a quiet machine or keep the load and the two controls beside the measurements. The linker's own executable, the launcher and the program being built use the same settings on all sides.

## Sharing the hook table

For the guided PIE from 295b3ac18a, use the unstripped executable named `pie`. The table addresses and row size in rel-groups.py are specific to this build. It checks matching pointer offsets, row strings and stored bytes before following the pointers into the signature data. Page counts use 4 KiB pages and can overlap across groups.

```sh
readelf -rW pie > pie.rels
nm -nS -C --defined-only pie > pie.nm
python3 "$HERE/rel-groups.py"
```

For the before and after comparison, keep both compilers position independent. Build each from its own checkout and target directory with CARGO_INCREMENTAL=0, CARGO_PROFILE_RELEASE_LTO=off, CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 and CARGO_PROFILE_RELEASE_OPT_LEVEL=1. Use the same launcher and std, and make the kit and cache files with each side's own tools. As above, c is a copy of a. STARTUP_ONLY measures the compiler and launcher versions and a hello check, allowing the two builds to have different git hashes.

```sh
python3 "$HERE/hook-inspect.py" a/bin/veltc b/bin/veltc
export STARTUP_ONLY=1
timeout -k 10 900 taskset -c 0-3 python3 "$HERE/measure.py" prep
timeout -k 10 900 taskset -c 0-3 python3 "$HERE/measure.py" count 3
timeout -k 10 900 taskset -c 0-3 python3 "$HERE/measure.py" clock 41
```
