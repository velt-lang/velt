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
  read;
- `int_util.c`, the `__compilerrt_abort_impl` the headers' checks call.

Not here: the complex multiplication and division helpers (`__mulsc3`, `__muldc3`, `__multc3`,
`__divsc3`, ...). wasi-libc's complex functions (`cexp`, `cpow`, `csqrt`, ...) call them, and std
binds none of those; a binding that adds one adds the helpers its function calls (`muldc3.c`,
`multc3.c`, ...) to `F128` in build.rs too, or the WebAssembly link fails on them.

To update: take the same files from a newer tag, replace them as a whole, and check that each file
still matches the tag (`sha256sum`, the list in the pull request that updates them).
