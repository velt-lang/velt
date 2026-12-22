# std's loading

What loading std costs a program's check and debug build (#5249).

- `files.sh VELT STD DIR`: which std files `velt check` of `DIR/main.velt` reads, and their lines
  per module (Linux; `openlog.c` is the shim it preloads).
- `ab.py BASE_VELT BASE_STD HEAD_VELT HEAD_STD`: peak resident set, wall seconds and
  instructions (cachegrind) of `velt check` and a debug build of hello world and the
  yardstick's application at 10,000 and 100,000 lines, two compilers interleaved.
- `lazy_cpu.py VELT STD DIR [--cache]`: one compiler's check with the lazy bodies on and off:
  wall, user and sys seconds, faults and context switches, and with `--cache` cachegrind's cache
  simulation of each.

Std's free functions whose bodies no pass reads before the check are kept encoded at load and
decoded when the check reaches them (`velt_sema::lazy_bodies`); `VELT_LAZY_STD_BODIES=0` parses
them as before, to compare one compiler with itself.
