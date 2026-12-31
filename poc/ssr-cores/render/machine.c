// What the machine itself gives: the same work on 1..N threads that share nothing.
//   machine <wide|copy|alloc> <threads> <ms>
// wide: arithmetic that keeps every unit of a core busy, so it halves when the host gives two of a
// virtual machine's cores one real core (a chain of multiplications doesn't notice). copy: 128 KB from one private block to another. alloc: malloc,
// fill and free of 160 KB, as a page's buffer. Prints rounds a second.
#define _GNU_SOURCE
#include <pthread.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <sched.h>
static int threads, ms;
static char kind;
static pthread_barrier_t gate;
static double rate[64];
static double now(void) {
  struct timespec t;
  clock_gettime(CLOCK_MONOTONIC, &t);
  return t.tv_sec * 1e3 + t.tv_nsec / 1e6;
}
static void *run(void *arg) {
  long id = (long)arg;
  cpu_set_t set;
  CPU_ZERO(&set);
  CPU_SET(id, &set);
  sched_setaffinity(0, sizeof set, &set);
  size_t n = 128 * 1024;
  char *a = malloc(n), *b = malloc(n);
  memset(a, 1, n);
  memset(b, 2, n);
  pthread_barrier_wait(&gate);
  double begin = now(), t = begin;
  long done = 0;
  uint64_t x = id + 1;
  while (t - begin < ms) {
    for (int k = 0; k < 16; k++, done++) {
      if (kind == 'a') {
        char *p = malloc(160 * 1024);
        for (size_t i = 0; i < 160 * 1024; i += 64) p[i] = (char)i;
        __asm__ volatile("" : : "r"(p) : "memory");
        free(p);
      } else if (kind == 'o') {
        memcpy(b, a, n);
        __asm__ volatile("" : : "r"(b) : "memory");
      } else {
        uint64_t b0 = x, b1 = x + 1, b2 = x + 2, b3 = x + 3, b4 = x + 4, b5 = x + 5;
        for (int i = 0; i < 4096; i++) {
          b0 += i, b1 ^= i, b2 += b0, b3 ^= b1, b4 += i, b5 ^= i;
          __asm__ volatile("" : "+r"(b0), "+r"(b1), "+r"(b2), "+r"(b3), "+r"(b4), "+r"(b5));
        }
        x = b0 ^ b1 ^ b2 ^ b3 ^ b4 ^ b5;
      }
    }
    t = now();
  }
  rate[id] = done * 1e3 / (t - begin);
  return NULL;
}
int main(int argc, char **argv) {
  if (argc < 4) return 2;
  kind = argv[1][0] == 'c' ? 'o' : argv[1][0]; // Wide, cOpy, Alloc
  threads = atoi(argv[2]);
  ms = atoi(argv[3]);
  pthread_t t[64];
  pthread_barrier_init(&gate, NULL, threads);
  for (long i = 0; i < threads; i++) pthread_create(&t[i], NULL, run, (void *)i);
  double sum = 0;
  for (int i = 0; i < threads; i++) pthread_join(t[i], NULL), sum += rate[i];
  printf("%.0f\n", sum);
}
