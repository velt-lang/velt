// fib with a leaf that may fail, four ways for the failure to leave it. V: 0 it can't, 1 result
// through an out-pointer with a tag, 2 value and tag in registers, 3 a flag in memory tested after
// each call, 4 the same in thread-local memory.
#include <stdio.h>
#include <stdlib.h>
struct any { int kind; double n; };
__attribute__((noinline,cold,noreturn)) static void stop(void) { exit(3); }
#if V == 0
static double fib(const struct any *o, double n) {
  if (n < 2) { if (o->kind != 1) stop(); return o->n; }
  return fib(o, n - 1) + fib(o, n - 2);
}
#define TOP(o, n, r) r = fib(o, n)
#elif V == 1
struct res { unsigned char tag; double v; };
static void fib(const struct any *o, double n, struct res *restrict out) {
  if (n < 2) { if (o->kind != 1) { out->tag = 1; return; } out->v = o->n; out->tag = 0; return; }
  struct res a, b;
  fib(o, n - 1, &a); if (a.tag) { out->tag = 1; return; }
  fib(o, n - 2, &b); if (b.tag) { out->tag = 1; return; }
  out->v = a.v + b.v; out->tag = 0;
}
#define TOP(o, n, r) do { struct res x; fib(o, n, &x); if (x.tag) stop(); r = x.v; } while (0)
#elif V == 2
struct res { double v; long tag; };
static struct res fib(const struct any *o, double n) {
  if (n < 2) { if (o->kind != 1) return (struct res){0, 1}; return (struct res){o->n, 0}; }
  struct res a = fib(o, n - 1); if (__builtin_expect(a.tag, 0)) return a;
  struct res b = fib(o, n - 2); if (__builtin_expect(b.tag, 0)) return b;
  return (struct res){a.v + b.v, 0};
}
#define TOP(o, n, r) do { struct res x = fib(o, n); if (x.tag) stop(); r = x.v; } while (0)
#else
#if V == 4
_Thread_local
#endif
long failed;
static double fib(const struct any *o, double n) {
  if (n < 2) { if (o->kind != 1) { failed = 1; return 0; } return o->n; }
  double a = fib(o, n - 1); if (__builtin_expect(failed, 0)) return 0;
  double b = fib(o, n - 2); if (__builtin_expect(failed, 0)) return 0;
  return a + b;
}
#define TOP(o, n, r) do { r = fib(o, n); if (failed) stop(); } while (0)
#endif
int main(int c, char **v) {
  struct any o = { c, 1 };
  double r; TOP(&o, 34 + c - 1, r); printf("%.0f\n", r); return 0;
}
