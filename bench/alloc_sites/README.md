# Allocations by call site

Where does a Velt program allocate? This links a release build whose mimalloc calls are counted by
call stack, and prints the allocations per round of the program's work. macOS only (it reads
Mach-O names and dyld's load address). The program must do its work a number of times given on the
command line: the difference of two runs leaves the start-up out.

```sh
VELT_LINKER=$PWD/bench/alloc_sites/link.py velt build --release prog.velt -o prog
ALLOC_SITES=/tmp/few ./prog 10
ALLOC_SITES=/tmp/many ./prog 30
bench/alloc_sites/sites.py ./prog /tmp/few 10 /tmp/many 30 --depth 3    # by call site
bench/alloc_sites/sites.py ./prog /tmp/few 10 /tmp/many 30 --by-size    # by size
```

A site is the innermost function outside the allocator (a function inlined into its caller counts
as its caller). `--by-size` lists each size the program asked for, with the sites that ask for it.
Times of a counting build mean nothing.

What isn't counted:

- allocations of other threads than the main one. The first line of a counts file has the number of
  frees, and that is of every thread, so the two don't compare in a program with threads;
- allocations inside the runtime library (`libvelt_support.a`): `link.py` changes only the program's
  own `.o` files.
