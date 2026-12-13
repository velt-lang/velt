/* velt.h: completing a Velt promise from native code (docs/internals/design/c-ffi.md
 * "Completions").
 *
 * A non-blocking async C function takes a completion as its last parameter:
 *
 *     declare c("pg") async function pg_query(conn: Ptr<pg_conn>, sql: CString,
 *                                             done: Completion<PgRows>): void;
 *
 *     void pg_query(pg_conn *conn, const char *sql, VeltCompletion *done);
 *
 * Velt calls it as `pg_query(conn, sql)`, a `Promise<PgRows>`. The C function keeps `done` and
 * returns at once; native code completes the call later, from any thread, with exactly one of
 * `velt_complete` and `velt_fail`. A second completion stops the program, naming the function.
 * When the awaiting task went away (`velt_cancelled` says so) the call is still completed: its
 * result is then dropped (an owned buffer freed), and what the call holds is released.
 *
 * The functions are inline and reach Velt through a table the completion points at, so they work
 * from a shared library (a DLL on Windows) as from a static one; nothing here is linked by name.
 */
#ifndef VELT_H
#define VELT_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* A call's completion: opaque, passed back to the functions below. */
typedef struct VeltCompletion VeltCompletion;

/* An owned `u8[]` or `string` result: `data` is a block of `cap` bytes from
 * `velt_alloc(done, cap, 1)` (or NULL when `cap` is 0), of which the first `len` hold the bytes
 * (a string's are checked as UTF-8; invalid text rejects the promise). The completion owns the
 * block from then on: Velt takes the bytes and frees it, also when nothing awaits the call. */
typedef struct VeltBytes {
  uint8_t *data;
  size_t len;
  size_t cap;
} VeltBytes;

/* The table a completion points at (its first word). */
typedef struct VeltCompletionFns {
  void (*complete)(VeltCompletion *done, const void *result);
  void (*fail)(VeltCompletion *done, const char *code, const uint8_t *message, size_t len);
  bool (*cancelled)(const VeltCompletion *done);
  void *(*alloc)(VeltCompletion *done, size_t size, size_t align);
} VeltCompletionFns;

/* Completes the call with the `R` at `result` (its size and layout from the declaration: a
 * number, a pointer, a C struct, a `VeltBytes` for `u8[]` and `string`; `result` is not read for
 * `void` and may be NULL then). */
static inline void velt_complete(VeltCompletion *done, const void *result) {
  (*(const VeltCompletionFns *const *)done)->complete(done, result);
}

/* Fails the call: its promise rejects with an `IoError` of `code` (a NUL-terminated string, or
 * NULL) and the `len` bytes of UTF-8 at `message`. */
static inline void velt_fail(VeltCompletion *done, const char *code, const uint8_t *message,
                             size_t len) {
  (*(const VeltCompletionFns *const *)done)->fail(done, code, message, len);
}

/* Whether nothing awaits the call any more, so native code may stop early (it still completes or
 * fails it once). */
static inline bool velt_cancelled(const VeltCompletion *done) {
  return (*(const VeltCompletionFns *const *)done)->cancelled(done);
}

/* `size` bytes aligned to `align` (a power of two) for an owned result (`VeltBytes`: align 1),
 * from the allocator Velt frees it with. */
static inline void *velt_alloc(VeltCompletion *done, size_t size, size_t align) {
  return (*(const VeltCompletionFns *const *)done)->alloc(done, size, align);
}

#ifdef __cplusplus
}
#endif

#endif /* VELT_H */
