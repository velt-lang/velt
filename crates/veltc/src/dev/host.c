/*
 * What `velt dev`'s programs and std's hook library take from `velt` besides mimalloc, in C
 * (veltc build.rs compiles it into `velt` and exports its symbols; on Windows by name,
 * src/dev/host_exports.rs).
 *
 * The words of std's process statics (std/lang/hooks/process_statics.velt, velt_common
 * `std_hooks/prebuilt.rs` "State"): one per process static a native program shares, under its
 * symbol (`velt_process_<name>`), so the program and every hook library a reload loads use one
 * word for the life of the process (src/dev/process_statics.rs).
 *
 * The forwards of the hooks std's prebuilt objects call out to (velt_common
 * `prebuilt::calls_out`: the writer of stdout and stderr, whose buffers are the program's, and
 * the end of a panic). The hook library can't reach the program's own functions, which are in
 * the JIT's memory, so each forward, under the hook's symbol, calls the running program's
 * function through its slot in `velt_dev_calls_out`, which the host fills after each load and
 * swap (src/dev/calls_out.rs, whose `HOOKS` gives each slot's index). The slots are written
 * before the program's code runs (a swap keeps a hook's entry, its trampoline), so a plain
 * read sees them.
 */

#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>

uint64_t velt_process_str_epoch = 0;
uint64_t velt_process_clock_frequency = 0;
/* std's checking allocator, which the JIT doesn't use: its word stays 0. */
uint64_t velt_process_heap_check = 0;

/* The running program's entry of each hook, in calls_out.rs `HOOKS`' order; 0 before a load. */
void *volatile velt_dev_calls_out[5] = {0, 0, 0, 0, 0};

static void *entry(int slot, const char *symbol) {
    void *f = velt_dev_calls_out[slot];
    if (f == 0) {
        fprintf(stderr, "velt: ICE: std's hook library called `%s` before a program loaded\n",
                symbol);
        abort();
    }
    return f;
}

/* `writeStr(stream, text)`: `(u32, &string)`, the hook's signature (prebuilt_object.rs
 * `declare_calls_out`), as are the others'. */
void _V3stdP4langP5hooksP6stdoutN8writeStr(uint32_t stream, const void *text) {
    void (*f)(uint32_t, const void *) =
        (void (*)(uint32_t, const void *))entry(0, "_V3stdP4langP5hooksP6stdoutN8writeStr");
    f(stream, text);
}

/* `writeByte(stream, byte)`: `(u32, u8)`. */
void _V3stdP4langP5hooksP6stdoutN9writeByte(uint32_t stream, uint8_t byte) {
    void (*f)(uint32_t, uint8_t) =
        (void (*)(uint32_t, uint8_t))entry(1, "_V3stdP4langP5hooksP6stdoutN9writeByte");
    f(stream, byte);
}

/* `flushForExit()`. */
void _V3stdP4langP5hooksP6stdoutN12flushForExit(void) {
    void (*f)(void) = (void (*)(void))entry(2, "_V3stdP4langP5hooksP6stdoutN12flushForExit");
    f();
}

/* `panicExit(message, flush)`: `(&string, bool) -> never`; the program's ends the process. */
void _V3stdP4langP5hooksP5panicN9panicExit(const void *message, uint8_t flush) {
    void (*f)(const void *, uint8_t) =
        (void (*)(const void *, uint8_t))entry(3, "_V3stdP4langP5hooksP5panicN9panicExit");
    f(message, flush);
}

/* `initOutput()`. */
void _V3stdP4langP5hooksP6stdoutN10initOutput(void) {
    void (*f)(void) = (void (*)(void))entry(4, "_V3stdP4langP5hooksP6stdoutN10initOutput");
    f();
}
