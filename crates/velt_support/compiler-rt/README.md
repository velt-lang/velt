# compiler-rt builtins (vendored subset)

The compiler helpers that `velt_support`'s archive gives programs (build.rs `BUILTINS`, and
`F128` for WebAssembly): files of LLVM's compiler-rt, `compiler-rt/lib/builtins` at the tag `llvmorg-22.1.8`, unchanged,
under the license in LICENSE.TXT (Apache-2.0 WITH LLVM-exception). Only the helpers a program can
call are here, and the headers they include:

- the 128-bit integer helpers: multiplication with overflow (`__multi3`, `__muloti4`), division and
  remainder (`__divti3`, `__udivti3`, `__modti3`, `__umodti3`, `__udivmodti4`), shifts
  (`__ashlti3`, `__ashrti3`, `__lshrti3`), and conversions to and from `float` and `double`
  (`__floattisf`, `__floattidf`, `__floatuntisf`, `__floatuntidf`, `__fixsfti`, `__fixdfti`,
  `__fixunssfti`, `__fixunsdfti`);
- the 128-bit float helpers, which a C library whose `long double` is 128 bits calls in `printf`
  and `strtod` (wasi-libc): arithmetic (`__addtf3`, `__subtf3`, `__multf3`, `__divtf3`),
  comparisons (`comparetf2.c`: `__eqtf2`, `__netf2`, `__lttf2`, `__letf2`, `__gttf2`, `__getf2`,
  `__unordtf2`), and conversions (`__extendsftf2`, `__extenddftf2`, `__trunctfsf2`,
  `__trunctfdf2`, `__fixtfsi`, `__fixtfdi`, `__fixunstfsi`, `__fixunstfdi`, `__floatsitf`,
  `__floatditf`, `__floatunsitf`, `__floatunditf`), with `fp_mode.c`, the rounding mode they
  read (`aarch64/fp_mode.c` on Linux arm64, where musl's `printf` and `strtod` call them too);
- `__popcountdi2` (`popcountdi2.c`), which gcc calls for `__builtin_popcountll` on x86-64 without
  `popcnt`: mimalloc's bitmaps, in the musl target's archive (compiled with musl-gcc, no libgcc);
- for macOS, `os_version_check.c`: `__isPlatformVersionAtLeast`, which clang's code calls for
  `@available` and `__builtin_available`, with `__isPlatformOrVariantPlatformVersionAtLeast` and
  the older `__isOSVersionAtLeast`;
- `int_util.c`, the `__compilerrt_abort_impl` the headers' checks call;
- for Linux arm64, the outline-atomics helpers LLVM's code calls there (`-moutline-atomics`):
  `aarch64/lse.S` with `assembly.h`, compiled once per helper as compiler-rt's CMake does
  (`__aarch64_cas{1,2,4,8,16}_*`, `__aarch64_{swp,ldadd,ldclr,ldeor,ldset}{1,2,4,8}_*`, each
  `_relax`, `_acq`, `_rel`, `_acq_rel` and `_sync`), and `cpu_model/aarch64.c` with the files
  it includes there (`aarch64.h`, `cpu_model.h`, `aarch64/hwcap.inc`,
  `aarch64/lse_atomics/getauxval.inc`), built with `DISABLE_AARCH64_FMV`: the constructor that
  sets `__aarch64_have_lse_atomics` from `getauxval(AT_HWCAP)`, without function multiversioning;
  Android's is `aarch64/lse_atomics/android.inc`, which leaves out a processor whose cores differ
  in it.

Not here: the complex multiplication and division helpers (`__mulsc3`, `__muldc3`, `__multc3`,
`__divsc3`, ...). wasi-libc's complex functions (`cexp`, `cpow`, `csqrt`, ...) call them, and std
binds none of those; a binding that adds one adds the helpers its function calls (`muldc3.c`,
`multc3.c`, ...) to `F128` in build.rs too, or the WebAssembly link fails on them.

To update: take the same files from a newer tag, replace them as a whole, and check that each file
still matches the tag (`sha256sum`, the list in the pull request that updates them).
