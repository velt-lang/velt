# #5066: the syscall-counting shim against strace

Not for merging: a check run once on a machine with strace (root).

1. `cargo build --release -p veltc --bin velt && cargo build --release -p velt_support` at this branch.
2. `bash scratch/5066-shim/validate.sh > result.txt 2>&1`
3. Send `result.txt`.

`validate.sh` builds `loopback` (a WebSocket echo server and client in one process) and runs it twice
under `strace -f -c` and twice with `shim.so` preloaded, with one worker and with the default count;
`compare.py` prints both counts per system call. What strace counts and the shim doesn't is what the
shim misses.
