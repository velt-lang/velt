// openlog.c (bench/compile/std_load/files.sh): an LD_PRELOAD shim that appends every .velt path a process opens to $OPENLOG
// (measurement only).
#define _GNU_SOURCE
#include <dlfcn.h>
#include <fcntl.h>
#include <stdarg.h>
#include <string.h>
#include <unistd.h>
#include <stdlib.h>

typedef int (*open_fn)(const char *, int, ...);
typedef int (*openat_fn)(int, const char *, int, ...);

static void note(const char *p) {
  const char *log = getenv("OPENLOG");
  if (!log || !p) return;
  size_t n = strlen(p);
  if (n < 5 || strcmp(p + n - 5, ".velt") != 0) return;
  open_fn real = (open_fn)dlsym(RTLD_NEXT, "open");
  int fd = real(log, O_WRONLY | O_APPEND | O_CREAT, 0644);
  if (fd >= 0) {
    write(fd, p, n);
    write(fd, "\n", 1);
    close(fd);
  }
}

static mode_t mode_of(int flags, va_list a) {
  return (flags & (O_CREAT | O_TMPFILE)) ? va_arg(a, mode_t) : 0;
}

int open(const char *p, int flags, ...) {
  va_list a;
  va_start(a, flags);
  mode_t m = mode_of(flags, a);
  va_end(a);
  note(p);
  return ((open_fn)dlsym(RTLD_NEXT, "open"))(p, flags, m);
}

int open64(const char *p, int flags, ...) {
  va_list a;
  va_start(a, flags);
  mode_t m = mode_of(flags, a);
  va_end(a);
  note(p);
  return ((open_fn)dlsym(RTLD_NEXT, "open64"))(p, flags, m);
}

int openat(int d, const char *p, int flags, ...) {
  va_list a;
  va_start(a, flags);
  mode_t m = mode_of(flags, a);
  va_end(a);
  note(p);
  return ((openat_fn)dlsym(RTLD_NEXT, "openat"))(d, p, flags, m);
}

int openat64(int d, const char *p, int flags, ...) {
  va_list a;
  va_start(a, flags);
  mode_t m = mode_of(flags, a);
  va_end(a);
  note(p);
  return ((openat_fn)dlsym(RTLD_NEXT, "openat64"))(d, p, flags, m);
}
