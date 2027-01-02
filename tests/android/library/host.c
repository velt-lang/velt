// Loads the library built from src/main.velt and drives it as an app's first thread would:
//
//   host ./libapp.so
//
// It prints host.out. The library is loaded late (dlopen), so its thread data can't lie at a fixed
// place, and velt_run_ready is called only when the library asked for it or its time has come.
#include <dlfcn.h>
#include <errno.h>
#include <semaphore.h>
#include <stdint.h>
#include <stdio.h>
#include <time.h>
#include <unistd.h>

static sem_t due;

// Called on any of the library's threads: an app posts to its first thread here.
static void wake(void *context) {
  (void)context;
  sem_post(&due);
}

static void fault(const char *message) { printf("fault: %s\n", message); }

// Waits for a wake, at most `ms` (-1: for as long as it takes).
static void wait_for(int64_t ms) {
  struct timespec at;
  clock_gettime(CLOCK_REALTIME, &at);
  int64_t ns = at.tv_nsec + ms % 1000 * 1000000;
  at.tv_sec += ms / 1000 + ns / 1000000000;
  at.tv_nsec = ns % 1000000000;
  while ((ms < 0 ? sem_wait(&due) : sem_timedwait(&due, &at)) && errno == EINTR) {
  }
}

int main(int argc, char **argv) {
  void *lib = argc > 1 ? dlopen(argv[1], RTLD_NOW) : 0;
  if (!lib) {
    printf("not loaded: %s\n", argc > 1 ? dlerror() : "name the library");
    return 2;
  }
  void (*on_fault)(void (*)(const char *)) = dlsym(lib, "velt_on_fault");
  int (*start)(void (*)(void *), void *) = dlsym(lib, "velt_start");
  int64_t (*run_ready)(void) = dlsym(lib, "velt_run_ready");
  int (*end)(void) = dlsym(lib, "velt_end");
  int (*touch)(double, double) = dlsym(lib, "lib_touch");
  int (*ticks)(void) = dlsym(lib, "lib_ticks"), (*caught)(void) = dlsym(lib, "lib_caught");
  int64_t (*sum)(void) = dlsym(lib, "lib_sum");
  if (!on_fault || !start || !run_ready || !end || !touch || !ticks || !caught || !sum) {
    printf("a name is missing: %s\n", dlerror());
    return 3;
  }
  sem_init(&due, 0, 0);
  on_fault(fault);
  printf("loaded\nstart %d\n", start(wake, 0));
  for (int64_t ms = run_ready(); caught() == 0; ms = run_ready()) {
    wait_for(ms);
  }
  int first = touch(1.5, 2.5);
  printf("touch %d %d\n", first, touch(3, 4));
  printf("ticks %d\nsum %lld\ncaught %d\n", ticks(), (long long)sum(), caught());
  printf("end %d\n", end());
  // The library's other threads sleep in its code, which stays.
  printf("unloaded %d\n", dlclose(lib));
  usleep(300000);
  return 0;
}
