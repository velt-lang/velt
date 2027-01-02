// Gives the library its turns until it is done: loaded late, or linked in (-DLINKED).
#include <dlfcn.h>
#include <stdint.h>
#include <stdio.h>
#include <unistd.h>

#ifdef LINKED
int velt_start(void (*wake)(void *), void *context);
int64_t velt_run_ready(void);
int velt_end(void);
int lib_done(void);
#endif

int main(int argc, char **argv) {
#ifdef LINKED
  int (*start)(void (*)(void *), void *) = velt_start;
  int64_t (*run)(void) = velt_run_ready;
  int (*done)(void) = lib_done, (*end)(void) = velt_end;
#else
  void *lib = argc > 1 ? dlopen(argv[1], RTLD_NOW) : 0;
  if (!lib) {
    printf("not loaded: %s\n", dlerror());
    return 2;
  }
  int (*start)(void (*)(void *), void *) = dlsym(lib, "velt_start");
  int64_t (*run)(void) = dlsym(lib, "velt_run_ready");
  int (*done)(void) = dlsym(lib, "lib_done"), (*end)(void) = dlsym(lib, "velt_end");
#endif
  printf("start %d\n", start(0, 0));
  while (!done()) {
    run();
    usleep(1000);
  }
  printf("end %d\n", end());
  return 0;
}
