# A program as a library: `velt build --emit lib`

A host that isn't Velt (an app of a phone, a plugin's program, a program in C) loads or links the
program, starts it and gives it its turns. `--emit lib` writes a shared library (`lib<name>.so`),
`--emit staticlib` an archive (`lib<name>.a`) for hosts whose tools make one executable. A program's
code is the same either way: `main`, modules, tasks, timers and workers.

## What the host calls

```c
/* Before velt_start: gets the message of a fault that ends the process, once, on its thread. */
void    velt_on_fault(void (*told)(const char *message));
/* Runs the modules' initializers and main up to its first wait, then returns. 0, or why not:
   1 started before (also after velt_end), 2 the system gave no descriptor (nothing of main ran). */
int32_t velt_start(void (*wake)(void *context), void *context);
/* Runs what is ready, for about 4 ms. >= 0: call again in so many ms. -1: when woken.
   -2 not on the first thread, -3 not started or ended, -4 called by a task's code. */
int64_t velt_run_ready(void);
/* Readable when velt_run_ready is due; -1 on a system without one. */
int32_t velt_fd(void);
/* The end: main's exit code, 0 when main was not done; negative as velt_run_ready's. */
int32_t velt_end(void);
```

- **The first thread** is the one that calls `velt_start`. `velt_run_ready` and `velt_end` belong to it.
- **When to call `velt_run_ready`**: after `wake(context)` was called, and when the time it returned is
  over. `wake` comes from any thread and may only tell the host's loop (post a message, signal a
  condition): it must not call the program. Without one (`NULL`) the host polls `velt_fd` and the time.
- **-1 is no end.** It means that nothing is due until the next wake: another worker may be at work, or
  `main` waits for the host. A library has no call that says "done": the program tells its host with an
  export of its own.
- **A start that `velt_start` refused with 2** leaves the library unusable, as an ended one.
- **`main`'s end doesn't end the library**: its exports stay callable until `velt_end`. A program starts
  once in a process.
- **`dlclose` keeps the library in memory** (`-z nodelete`): the other workers and the executor's threads
  still sleep in its code after `velt_end`. Loading it again gives the same, ended program.
- **Signals**: `velt_start` sets the process to ignore SIGPIPE, as a program does, and it stays so after
  `velt_end`. A write to a closed pipe or socket then fails with `EPIPE` in the host's code too.
- **An app on Android sets `TMPDIR`** to its cache folder (Java's `getCacheDir()`, `setenv` in its C code)
  before `velt_start`. Android 10 gives an app none (Android 15 does), and `os.tmpdir()` is then
  `/data/local/tmp`, which an app can't write. Only Java knows the folder: it differs by user and device.
- **Faults**: a panic, an uncaught error and `process.exit` end the process, the host with it, as they
  do in a program. `velt_on_fault` gives the host the message of the first two first, for its report.

The program's own functions for the host are its [`@export`s](c-ffi.md). One with
`{ thread: "first" }` may read and write module state: C may call it between two turns, on the first
thread, from `velt_start`'s return to `velt_end`. A call on another thread, or at another time, stops
the program with a message that names the function.

## How it works

- `LowerOptions::library`, `CheckOptions::library` and `CodegenOptions::library` are set for both kinds.
  Std code asks `stdUsed("library")`, which is a constant: an executable has none of the code.
- `velt_main` starts the root and returns to `velt_start` (`schedLibraryMain`,
  std/lang/hooks/sched_library.velt): the state of `main` moves to the heap, and what would follow it is
  lowering's `MainFinish`, which `velt_end` runs.
- The first thread is lent to the host as it is to a foreign loop (sched_foreign_loop.velt), for the
  program's whole life. The turn gives the thread back after 4 ms, between two tasks, as on a JS host; at
  least one task runs in each call.
- `velt_end` stops the other workers (sched_stop.velt): each ends the poll it is in, and takes no other.
  Their threads stay asleep, as a thread's end would run Velt code for its thread-local values.
- What still waits at the end is left as it is, with what it holds.
- The executor is compiled into the library (`std_hooks::prebuilt`): its prebuilt object is a program's.
- **Thread data** uses TLS descriptors, as a library loaded late finds no room in the static block
  (Android has none to give). Against an executable's model that costs 1.1 % (all_small_stored) to 2.1 %
  (spawn_many) instructions; the general model without descriptors cost 4.6 to 8.0 %.
  The runtime library (mimalloc and the helpers) is still compiled with the initial-exec model on Linux,
  as it is the one that programs link. So glibc gives the library's thread data, about 560 bytes, a place
  in the static block after all, which has room for three such libraries in a process; `dlopen` refuses a
  fourth ("cannot allocate memory in static TLS block"). The runtime for Android has the general model,
  since Android's loader refuses the other.
- **Exported names**: the functions above and the program's `@export`s, by a version script; all else is
  local, so two Velt libraries in one process each have their own std, heap and workers. In an archive
  every function of the program and of std is a global name: one Velt archive to a program.
- **Pages** of 16 KB, which Android's store asks for and every system takes.
- The objects lie in a directory of their own beside the output while it is built, and go with the build.

## Where

`--emit lib`: Linux with glibc, and Android. `--emit staticlib`: Linux, Android, macOS and iOS. Elsewhere the build says that it
has no link for the target. A WebAssembly module is run by its JavaScript glue instead.

Tests: `crates/veltc/tests/library.rs`, with a host written in C.
