// childstat OUT CMD [ARG...]: runs CMD and writes "<wall ns> <peak resident KB>" to OUT; exits as
// CMD did (128 + the signal, when one ended it).
//
// The kernel counts a process' peak memory from its fork on, so a program that a Python script
// starts never shows less than the script's own 16 MB. This starter is small (about 1 MB).
#define _GNU_SOURCE
#include <stdio.h>
#include <stdlib.h>
#include <sys/resource.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>

int main(int argc, char **argv) {
  if (argc < 3) {
    fprintf(stderr, "usage: childstat OUT CMD [ARG...]\n");
    return 2;
  }
  struct timespec a, b;
  clock_gettime(CLOCK_MONOTONIC, &a);
  pid_t pid = fork();
  if (pid < 0) return 2;
  if (pid == 0) {
    execvp(argv[2], argv + 2);
    perror(argv[2]);
    _exit(127);
  }
  int status;
  struct rusage use;
  if (wait4(pid, &status, 0, &use) < 0) return 2;
  clock_gettime(CLOCK_MONOTONIC, &b);
  long long ns = (b.tv_sec - a.tv_sec) * 1000000000LL + (b.tv_nsec - a.tv_nsec);
  FILE *out = fopen(argv[1], "w");
  if (!out || fprintf(out, "%lld %ld\n", ns, use.ru_maxrss) < 0 || fclose(out)) return 2;
  return WIFEXITED(status) ? WEXITSTATUS(status) : 128 + WTERMSIG(status);
}
