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
 * `velt_complete` and `velt_fail`. A second completion stops the program, naming the function:
 * `done` stays distinct from every later call's until 34 million (65 * 2^19) more calls have
 * started, 8 * 65 on a 32-bit target. A completion never completed keeps the process alive, and
 * what its call holds, for good.
 * When the awaiting task went away (`velt_cancelled` says so) the call is still completed: its
 * result is then dropped (an owned buffer freed), and what the call holds is released.
 *
 * The functions are inline and reach Velt through a table the completion points at, so they work
 * from a shared library (a DLL on Windows) as from a static one; nothing here is linked by name.
 * `done` is a handle, not only an address: its bits above `VELT_H_ADDRESS_MASK` are Velt's.
 *
 * The table is versioned: `VELT_H_VERSION` is this header's, the table's first member the
 * running program's. Entries are only ever appended, so a library built against this header
 * works with any later Velt; a function a later version adds checks the table's version before
 * it calls its entry.
 */
#ifndef VELT_H
#define VELT_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* The version of this header, of its table's entries. */
#define VELT_H_VERSION 1

/* The address in a `VeltCompletion *` (48 bits on a 64-bit target). */
#if UINTPTR_MAX > 0xffffffffu
#define VELT_H_ADDRESS_MASK ((uintptr_t)0xffffffffffffu)
#else
#define VELT_H_ADDRESS_MASK UINTPTR_MAX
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

/* The table a completion points at, after `VELT_H_ADDRESS_MASK`. Entries are only appended. */
typedef struct VeltCompletionFns {
  size_t version; /* the program's VELT_H_VERSION: the entries it has */
  void (*complete)(VeltCompletion *done, const void *result);
  void (*fail)(VeltCompletion *done, const char *code, const uint8_t *message, size_t len);
  bool (*cancelled)(const VeltCompletion *done);
  void *(*alloc)(VeltCompletion *done, size_t size, size_t align);
} VeltCompletionFns;

/* The table `done` points at. */
static inline const VeltCompletionFns *velt_h_fns(const VeltCompletion *done) {
  return *(const VeltCompletionFns *const *)((uintptr_t)done & VELT_H_ADDRESS_MASK);
}

/* Completes the call with the `R` at `result` (its size and layout from the declaration: a
 * number, a pointer, a C struct, a `VeltBytes` for `u8[]` and `string`; `result` is not read for
 * `void` and may be NULL then). */
static inline void velt_complete(VeltCompletion *done, const void *result) {
  velt_h_fns(done)->complete(done, result);
}

/* Fails the call: its promise rejects with an `IoError` of `code` (a NUL-terminated string, or
 * NULL) and the `len` bytes of UTF-8 at `message`. */
static inline void velt_fail(VeltCompletion *done, const char *code, const uint8_t *message,
                             size_t len) {
  velt_h_fns(done)->fail(done, code, message, len);
}

/* Whether nothing awaits the call any more, so native code may stop early (it still completes or
 * fails it once). */
static inline bool velt_cancelled(const VeltCompletion *done) {
  return velt_h_fns(done)->cancelled(done);
}

/* `size` bytes aligned to `align` (a power of two) for an owned result (`VeltBytes`: align 1),
 * from the allocator Velt frees it with. */
static inline void *velt_alloc(VeltCompletion *done, size_t size, size_t align) {
  return velt_h_fns(done)->alloc(done, size, align);
}

#ifdef __cplusplus
}
#endif

#endif /* VELT_H */
