#!/usr/bin/env bash
# What a thread-local value costs a hook in a library `velt dev` loads (#2196): a function that
# reads and writes one, called in a loop, where the value is
#   lib-gd    a `__thread` of the dlopen'ed library (the general-dynamic model, `__tls_get_addr`);
#   exe-ie    a `__thread` of the executable (initial-exec, what an AOT program's hook gets);
#   key       an operating-system thread key (`pthread_getspecific`/`setspecific`, how JIT code
#             keeps a `ThreadLocal` today: velt_codegen_cl `tls.rs`).
# Prints nanoseconds per call, best of 5.
#
#   tls_cost.sh WORK [CALLS=100000000]
set -euo pipefail
W=$1
CALLS=${2:-100000000}
mkdir -p "$W"
cd "$W"
cat >tlslib.c <<'EOF'
static __thread unsigned long counter;
unsigned long bump_gd(unsigned long n) { counter += n; return counter; }
EOF
cat >main.c <<'EOF'
#include <dlfcn.h>
#include <pthread.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
static __thread unsigned long own;
__attribute__((noinline)) unsigned long bump_ie(unsigned long n) { own += n; return own; }
static pthread_key_t key;
__attribute__((noinline)) unsigned long bump_key(unsigned long n) {
  unsigned long v = (unsigned long)pthread_getspecific(key) + n;
  pthread_setspecific(key, (void *)v);
  return v;
}
static double now(void) {
  struct timespec t;
  clock_gettime(CLOCK_MONOTONIC, &t);
  return t.tv_sec * 1e9 + t.tv_nsec;
}
int main(int argc, char **argv) {
  unsigned long calls = strtoul(argv[2], 0, 10), sum = 0;
  void *h = dlopen(argv[1], RTLD_NOW | RTLD_LOCAL);
  if (!h) { fprintf(stderr, "%s\n", dlerror()); return 1; }
  unsigned long (*gd)(unsigned long) = (unsigned long (*)(unsigned long))dlsym(h, "bump_gd");
  unsigned long (*volatile ie)(unsigned long) = bump_ie;
  unsigned long (*volatile ky)(unsigned long) = bump_key;
  pthread_key_create(&key, 0);
  const char *names[3] = {"lib-gd", "exe-ie", "key"};
  unsigned long (*fs[3])(unsigned long) = {gd, ie, ky};
  for (int f = 0; f < 3; f++) {
    double best = 1e30;
    for (int r = 0; r < 5; r++) {
      double a = now();
      for (unsigned long i = 0; i < calls; i++) sum += fs[f](i & 7);
      double ns = (now() - a) / calls;
      if (ns < best) best = ns;
    }
    printf("%s %.2f ns/call\n", names[f], best);
  }
  return sum == 42;
}
EOF
cc -O2 -fPIC -shared -o tlslib.so tlslib.c
cc -O2 -o tls_main main.c -ldl -lpthread
./tls_main "$W/tlslib.so" "$CALLS"
