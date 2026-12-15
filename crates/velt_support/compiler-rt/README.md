# compiler-rt builtins (vendored subset)

The compiler helpers that `velt_support`'s archive gives native programs (build.rs `BUILTINS`):
files of LLVM's compiler-rt, `compiler-rt/lib/builtins` at the tag `llvmorg-22.1.8`, unchanged,
under the license in LICENSE.TXT (Apache-2.0 WITH LLVM-exception). Only the helpers a program can
call are here, and the headers they include:

- the 128-bit integer helpers: multiplication with overflow (`__multi3`, `__muloti4`), division and
  remainder (`__divti3`, `__udivti3`, `__modti3`, `__umodti3`, `__udivmodti4`), shifts
  (`__ashlti3`, `__ashrti3`, `__lshrti3`), and conversions to and from `float` and `double`
  (`__floattisf`, `__floattidf`, `__floatuntisf`, `__floatuntidf`, `__fixsfti`, `__fixdfti`,
  `__fixunssfti`, `__fixunsdfti`);
- `int_util.c`, the `__compilerrt_abort_impl` the headers' checks call.

To update: take the same files from a newer tag, replace them as a whole, and check that each file
still matches the tag (`sha256sum`, the list in the pull request that updates them).
