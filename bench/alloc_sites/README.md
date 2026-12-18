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
as its caller). The first line of a counts file also has the number of frees. Times of a counting
build mean nothing.
