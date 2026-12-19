# reverse-complement: port notes

Rules: <https://benchmarksgame-team.pages.debian.net/benchmarksgame/description/revcomp.html>.
Stdin is the output of `fasta 25000000` (official size); quick stdin is `fasta 1000` = the
official 10 KB `revcomp-input.txt`, and `expected-quick.txt` is the official
`revcomp-output.txt`.

## Sources

| File | Program | Authors | Threads |
|---|---|---|---|
| `rust/src/bin/reverse-complement.rs` | [Rust #1](https://benchmarksgame-team.pages.debian.net/benchmarksgame/program/revcomp-rust-1.html) (fastest) | Ryohei Machida (inspired by C++ #2, Adam Kewley) | rayon |
| `rust/src/bin/reverse-complement_st.rs` | Rust #1 on a one-thread rayon pool | | 1 |
| `main.go` | [Go #6](https://benchmarksgame-team.pages.debian.net/benchmarksgame/program/revcomp-go-6.html) (fastest Go) | Dirk Moerenhout | all cores |
| `main_st.go` | [Go #2](https://benchmarksgame-team.pages.debian.net/benchmarksgame/program/revcomp-go-2.html) (fastest single-threaded Go) | K P anonymous, Andrew Martin | 1 |
| `main.js` | [Node #2](https://benchmarksgame-team.pages.debian.net/benchmarksgame/program/revcomp-node-2.html) (fastest Node with correct output) | Joe Farro, Jos Hirth, 10iii | 1 |
| `main.velt` | idiomatic Velt with Node Buffer idioms: all of stdin read with `readAllBytesSync`, headers found with `indexOf`, each sequence written backwards (complemented, 60-column lines) into one `Buffer.alloc` output, sent with one `stdout.write` | | 1 |
| `main_opt.velt` | Rust #1's algorithm (its scalar `reverse_chunks`, as on arm64): each sequence reversed and complemented in place from both ends inward, line by line, so the newlines stay put; all of stdin read with `readAllBytesSync`, one `stdout.write` | | 1 |
| `main_mt.velt` | all of stdin read with `readAllBytesSync` into one `shared<u8[]>`, each sequence's output in 16384-line blocks, each block written by a spawned task straight from the shared input; assumes 60-column lines, as Rust #1 does | | all cores |

Deviations: Rust #1 uses the `memchr` crate, which the bench project does not depend on
(`rust/Cargo.toml`), so `memchr(b, s)` is a local `s.iter().position(|&x| x == b)`. On aarch64
its SSSE3 path is compiled out and the scalar `reverse_chunks` fallback is used (as on the official ARM runs).

Correctness: every implementation matches the official output at 1000 and the Rust output at
25,000,000 (Velt: both backends, both variants).

## Where the time goes

Timings are in [../RESULTS.md](../RESULTS.md). `main.velt` takes about 1.6× the CPU of Rust #1
on one thread.

- **Memory.** `main.velt` holds the whole input and the whole output (2 × 250 MB, about 730 MB
  peak); Rust #1 reverses in place in its read buffer (125 MB). `main_opt.velt` reverses in
  place too and uses fewer cycles than Rust #1 on one thread on an M4 (0.51G against 0.55G), but
  still peaks at about 513 MB: Rust #1 reads one sequence at a time, and `readAllBytesSync`
  itself peaks at twice the input (#4171).
- **Bulk byte operations.** Like Rust #1 and Go #2, `main.velt` finds line ends with a byte
  search instead of scanning one byte at a time: `u8[]`'s `indexOf` is a 16-byte SIMD search in
  Velt (`std/lang/bytes/search.velt`).
- **`main_mt.velt`** takes the wall time of the multi-threaded Rust #1 and twice its CPU. Most of
  that CPU is the write loop of the tasks: one table lookup and one line-end test per byte, where
  Rust #1 reverses a line at a time in place. The rest is filling `Buffer.alloc` with zeros and
  the copy in `readAllBytesSync` (#4171). It holds the input and the output (about 730 MB peak).
- **Hot loops in `async` functions.** `velt_opt::frame_slots` keeps the scalar frame fields a
  poll function reads in a loop in locals, so the byte loop of `main_mt.velt`'s tasks
  compiles like the same loop in a sync function.
