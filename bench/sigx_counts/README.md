# Instructions and allocations per request, and a three-compiler A/B

Counts that don't depend on the machine's load (valgrind, `VELT_THREADS=1`), for a compiler change
measured on the sigx server pages and on the bench rows. Linux.

| script | what it counts |
|---|---|
| `sigx_ir.sh <server> <path> [N1] [N2]` | instructions per request of a page server (cachegrind): the difference between serving `N1` and `N2` sequential requests, so start-up is left out |
| `sigx_alloc.sh <server> <path> [N1] [N2]` | allocations, reallocations and frees per request (callgrind's calls into mimalloc, `cg_calls.py`), the same way; the server needs its symbols |
| `server.sh` | sourced by the two above: starts the server, sends the requests, and stops with an error when the server doesn't answer or a request fails |
| `keepsyms.sh` | a linker wrapper that drops `-s`, so a `--release` build keeps its symbols for `sigx_alloc.sh` and perf |
| `ab3.sh <work> <list> <base velt> <head1 velt> <head2 velt>` | the instructions of every program in a list, built by three compilers (a base and two stacked heads), outputs compared |

The servers are bench/http/workers/sigx's (#5235): `velt-sigx` renders with sigx 1.0.2 itself,
`velt-provider` with the stand-in provider, which doesn't exercise `any` the way sigx does. Build
each side with its own std, a fresh `VELT_HOME` and `VELT_BUILD_CACHE=off`, and check its HTML
against Node's first:

```sh
cd bench/http/workers/sigx
BUILD_SIGX=1 VELT_HOME=$W/home-base VELT_BUILD_CACHE=off VELT_LINKER=$PWD/../../../sigx_counts/keepsyms.sh \
  ./build.sh <base>/target/release/velt <base>/std $W/base
../../../sigx_counts/sigx_ir.sh $W/base/velt-sigx /table 5 20
../../../sigx_counts/sigx_alloc.sh $W/base/velt-sigx /table 3 10
```
