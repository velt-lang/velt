#include "bound.h"
#ifdef __APPLE__
#include <TargetConditionals.h>
#endif
long bound_fill(struct timeval *at) { at->tv_sec = 42; return 0; }
int bound_is_simulator(void) {
#ifdef __APPLE__
  return TARGET_OS_SIMULATOR;
#else
  return 0;
#endif
}
