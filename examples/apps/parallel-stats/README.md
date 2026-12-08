# parallel-stats

Statistics of a sample, with the platform's C library doing part of the work through Velt's C
FFI (`velt/ffi`, docs/internals/design/c-ffi.md):

- `src/sort.velt` sorts with `qsort`, which calls a Velt comparator through a function pointer
  (`CFunction<F>`): a top-level function, converted where `qsort` expects one.
- `src/threads.velt` starts one thread per part with `pthread_create`. Each thread runs a Velt
  closure (`NativeCallback<F>` with `{ thread: "any" }`) that owns its copy of the part and counts
  it there, and the count comes back as the thread's result. C's `void *` argument is the
  callback's `CallbackContext`. A closure that runs on C's own thread uses only what it owns: it
  may not reach module state, nor call a function value that might.
- `src/libc.velt` declares the C functions; the package lists the C library in `native`, so the
  root may use `unsafe` code.

```sh
velt run demo.velt
velt run --release demo.velt
velt test
```

The sample comes from a fixed seed, so `demo.out` is the output everywhere. A POSIX system
(Linux, macOS): Windows has no pthreads.
