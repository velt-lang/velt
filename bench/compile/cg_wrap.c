/* A native stand-in for clang or zig that runs the real one (REAL) under cachegrind, logging each
 * process's counts to LOGDIR/cg.<pid> (bench/compile/zig_clang_rows.sh). Native, and named as the
 * tool is, so velt keeps its `--version` answers as it does a real clang's: a script would be
 * asked on every build. cachegrind does not follow the processes velt starts itself (posix_spawn
 * with CLONE_VFORK), hence this. */
#include <stdio.h>
#include <stdlib.h>
#include <unistd.h>

int main(int argc, char **argv) {
  char **args = calloc((size_t)argc + 8, sizeof *args);
  int n = 0;
  args[n++] = "valgrind";
  args[n++] = "--tool=cachegrind";
  args[n++] = "--cache-sim=no";
  args[n++] = "--cachegrind-out-file=/dev/null";
  args[n++] = "--log-file=" LOGDIR "/cg.%p";
  args[n++] = REAL;
  for (int i = 1; i < argc; i++) args[n++] = argv[i];
  args[n] = NULL;
  execvp("valgrind", args);
  perror("valgrind");
  return 127;
}
