// Counts the allocations of a Velt program by call stack: link.py renames the calls of mimalloc in
// its objects to these (_mi_malloc -> _zi_malloc), and the program writes the counts to
// $ALLOC_SITES when it ends. Only the main thread is counted. macOS (README.md).
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <stdint.h>
#include <pthread.h>
#include <mach-o/dyld.h>
#define DEPTH 24
#define SLOTS (1<<18)
typedef struct { uint64_t hash, count, bytes; uint32_t n, kind; uintptr_t pc[DEPTH]; } Site;
static Site *sites; static int on = -1; static uint64_t frees;
static void dump(void) {
  FILE *f = fopen(getenv("ALLOC_SITES"), "w");
  fprintf(f, "slide %lx frees %llu\n", (long)_dyld_get_image_vmaddr_slide(0), frees);
  for (int i = 0; i < SLOTS; i++) if (sites[i].count) {
    fprintf(f, "%u %llu %llu", sites[i].kind, sites[i].count, sites[i].bytes);
    for (uint32_t k = 0; k < sites[i].n; k++) fprintf(f, " %lx", sites[i].pc[k]);
    fputc('\n', f);
  }
  fclose(f);
}
static __attribute__((noinline)) void note(size_t size, int kind, void **fp) {
  if (on < 0) { on = getenv("ALLOC_SITES") != NULL; if (on) { sites = calloc(SLOTS, sizeof(Site)); atexit(dump); } }
  if (!on || !pthread_main_np()) return;
  uintptr_t pc[DEPTH]; uint32_t n = 0; uint64_t h = 1469598103934665603ull + kind;
  while (fp && n < DEPTH) { uintptr_t ra = ((uintptr_t)fp[1]) & 0x7fffffffffffull; if (!ra) break; pc[n++] = ra; h = (h ^ ra) * 1099511628211ull; void **up = fp[0]; if (up <= fp) break; fp = up; }
  h |= 1;
  for (uint32_t i = (h >> 20) % SLOTS;; i = (i + 1) % SLOTS) {
    Site *s = &sites[i];
    if (!s->count) { s->hash = h; s->n = n; s->kind = kind; memcpy(s->pc, pc, n * sizeof *pc); }
    if (s->hash == h) { s->count++; s->bytes += size; return; }
  }
}
#define FP ((void **)__builtin_frame_address(0))
extern void *mi_malloc(size_t), *mi_zalloc(size_t), *mi_malloc_aligned(size_t, size_t), *mi_zalloc_aligned(size_t, size_t), *mi_realloc(void *, size_t), *mi_realloc_aligned(void *, size_t, size_t);
extern void mi_free(void *);
void *zi_malloc(size_t n) { note(n, 0, FP); return mi_malloc(n); }
void *zi_zalloc(size_t n) { note(n, 0, FP); return mi_zalloc(n); }
void *zi_malloc_aligned(size_t n, size_t a) { note(n, 0, FP); return mi_malloc_aligned(n, a); }
void *zi_zalloc_aligned(size_t n, size_t a) { note(n, 0, FP); return mi_zalloc_aligned(n, a); }
void *zi_realloc(void *p, size_t n) { note(n, 1, FP); return mi_realloc(p, n); }
void *zi_realloc_aligned(void *p, size_t n, size_t a) { note(n, 1, FP); return mi_realloc_aligned(p, n, a); }
void zi_free(void *p) { frees++; mi_free(p); }
