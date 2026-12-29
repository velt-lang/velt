# Compiler size and first reads on Linux x86-64

Use unstripped compilers of the same target, profile and feature set. Run the scripts from a new scratch directory outside the checkout. The paths in these commands are absolute.

## Unit keys

Build both compilers with the same Cargo release settings. For the size comparison at a415831386 the baseline has the tree of c359a31ebf. Both use opt-level 1, 16 codegen units, LTO off and incremental off. Set up two installations in a and b including matching runtime, launcher, linker, kit, std and warm examples. Make the hooks, generator host and source snapshot for each with its own compiler as in scripts/package.sh. Leave out lib/std-unit on both sides.

```sh
python3 "$scripts/groups.py" a/bin/veltc b/bin/veltc
python3 "$scripts/keys.py"
```

Set VELT_ZIG to the pinned zig and ICOUNT to the hardware counter. It runs its arguments as a command and prints `icount N instructions` for user instructions including descendants (perf event instructions with inheritance, excluding kernel and hypervisor). A partial count fails the script. Each turn starts with an empty home. The object and unit checks use a separate uncounted build. The readFile build changes a string in that program, then checks the result of the executable. The comparison checks the full unit against the first turn, including the unit made for distribution.

For the other size probes, groups.py counts each address once even if multiple names have the same address. Grouping by name is approximate. locations.py looks for relative relocations that resemble Rust source locations.

## Guided layout

Use the profile that produced the retained compiler and a package from the same commit, with the same runtime and feature set. Set VELT_ZIG as above. The trace uses Valgrind Callgrind and the functions from nm.

```sh
python3 "$scripts/profile.py" "$compiler" "$profile"
bash "$scripts/trace.sh" "$compiler" "$package"
python3 "$scripts/pages.py" hello.cg readFile.cg
```

The layout calculation keeps every executed instruction at the same offset in its function. The page count is for instruction addresses in the compiler image. It excludes data accesses, the launcher, shared libraries and the linker. The result is a layout estimate. There is no clock measurement from an instrumented run.

## Unit reads

For block-pages.py use a private compiler run with debug symbols, one mapped std unit and the x86-64 Linux calling convention used by the checksum function at c359a31ebf. Run GDB in batch mode with `-x "$scripts/block-pages.py" --args "$compiler" build …`. The script checks the mapping against the checksum arguments and records first reads **after** checksum verification. It uses a single checking thread. A stop outside the unit or a nonzero exit invalidates the run.
