# Benchmarks Game results: Velt vs Rust, Go, Node, Bun

Measured 2026-12-18 on velt `4133b0e495` (main). Machine: Apple M4 (4 performance + 6 efficiency
cores), 32 GB, macOS 27.0.1. Toolchains:
- Velt `--release` with the release runtime; the LLVM backend compiles with the pinned zig 0.17.1's
  clang 22.1.8.
- rustc 1.99.0: release, LTO, 1 codegen unit, `-C target-cpu=native`.
- Go 1.27.1, Node 24.11.1, Bun 1.4.2.

Produced by `bench/benchmarks-game/run.sh --runs 3`. Each implementation first runs once untimed,
and that run's output must match the Rust output byte for byte (every implementation passes
except Bun `fannkuch-redux/main_st.js`, see its NOTES.md). Then it runs three timed times (once
when a run takes over 10 s). Wall time, CPU time (user + sys) and peak RSS are the best of those
runs, and the rusage comes from `wait4`. Inputs are the official sizes.

Every program was measured in one run that started at a load average of 2.2. Spotlight indexing
used up to 4 cores while it measured n-body and was still active during pidigits, so those two,
binary-trees, regex-redux, reverse-complement and spectral-norm were measured again right after;
the tables show that second run for these six. The two runs agree within 5% in wall and CPU time
on 61 of the 67 rows. Rust n-body differs because of Spotlight (1.475 s, then 1.260 s), and Rust
reverse-complement took 0.179 s, then 0.143 s.

Implementations: Rust `<program>` is the fastest published Rust that builds on arm64. Rust
`<program>_st` is the single-thread reference: the same program on a 1-thread rayon pool, or the
fastest single-threaded program where one is published. Velt `main` is the idiomatic
TypeScript-style port, `main_mt` uses spawn + `Promise.all`, and `main_opt` / `main_arena` /
`main_limbs` are variants written to test the compiler or a std building block (see each
program's NOTES.md). Sources and credits are in each program's NOTES.md.

## Summary: Velt LLVM vs Rust

| program | Velt `main` × Rust 1-thread CPU | best other variant × | Velt `main_mt` wall × Rust all-core | peak RSS MB Rust 1-thread / Velt `main` |
|---|---:|---:|---:|---:|
| binary-trees | 2.39 | `main_arena` 0.96 | 2.43 | 162.2 / 160.2 |
| fannkuch-redux | 1.51 | `main_mt` 1.42 | 1.00 | 1.9 / 2.2 |
| fasta | 1.65 | `main_opt` 0.90 | 1.54 | 1.8 / 2.5 |
| k-nucleotide | 2.29 | `main_opt` 1.88 | 4.01 | 130.0 / 251.7 |
| mandelbrot | 4.10 | `main_opt` 0.97 | 4.92 | 32.6 / 64.9 |
| n-body | 1.27 | — | (single-threaded) | 1.7 / 2.1 |
| pidigits | 2.16 | — | (single-threaded) | 3.3 / 4.0 |
| regex-redux | 0.55 | — | 0.53 | 150.1 / 367.5 |
| reverse-complement | 1.64 | `main_opt` 0.92 | 4.43 | 125.2 / 731.4 |
| spectral-norm | 2.06 | `main_opt` 1.30 | 2.02 | 2.1 / 2.5 |

pidigits is against GMP.

Where the gaps come from:
- **Loop shape:** fannkuch-redux, mandelbrot, spectral-norm and n-body `main` use the simpler loop
  shape of the Node and Go programs ([../FINDINGS.md](../FINDINGS.md) §2). With the Rust program's
  shape, mandelbrot is at 0.97× and spectral-norm at 1.30×; fannkuch-redux `main_mt` matches
  Rust's wall time (1.00×) with 1.42× the CPU of the 1-thread Rust. n-body `main_opt` (1.45×) is
  slower than `main`.
- **binary-trees** allocates every node, and takes about the CPU of Rust's `Box` + mimalloc version
  (3.24 s against 3.28 s). On an `Arena` pool from `velt/mem` (`main_arena`, like Rust #5 with
  bumpalo) it takes 0.96× the CPU of the single-threaded Rust.
- **k-nucleotide** spends most of its time in `Map` counting
  ([#4170](https://github.com/velt-lang/velt/issues/4170)).
- **pidigits** `main` runs the Node program on `velt/math`'s `BigInt` (Velt code on 64-bit limbs);
  the Rust program uses GMP.
- **reverse-complement** `main` holds the whole input and the whole output; `main_opt` reverses in
  place and takes 0.92× the CPU of Rust, but reading the input peaks at twice its size
  ([#4171](https://github.com/velt-lang/velt/issues/4171)). `main_mt` reads its chunks byte by byte
  on one thread.
- **Cranelift** release builds take 1.1–2.7× the CPU of LLVM, except spectral-norm `main_opt`
  (5.6×): its hot loop writes each two-lane struct as two 8-byte stores and reads it back with one
  16-byte load on every iteration ([#5198](https://github.com/velt-lang/velt/issues/5198)).

## Compared with the previous table

The previous table was measured before 2026-10-01, partly at a load average of 10–20, with rustc
1.98.1 and no velt commit recorded. Its absolute times can't be compared with these: the Go programs,
which have not changed and use the same Go version, now take a median of 0.66× the CPU time they
took then (0.51–0.90×). The ratios to Rust, measured beside each other, compare better, but a
change in a ratio can also come from the Rust row.

| program | Velt LLVM | CPU × Rust 1-thread, before | now | wall × Rust, before | now |
|---|---|---:|---:|---:|---:|
| binary-trees | `main` | 3.43 | 2.39 | 8.81 | 12.36 |
| binary-trees | `main_arena` | 0.94 | 0.96 | 2.42 | 4.96 |
| binary-trees | `main_mt` | 4.71 | 3.42 | 1.71 | 2.43 |
| fannkuch-redux | `main` | 1.44 | 1.51 | 6.84 | 10.16 |
| fannkuch-redux | `main_mt` | 1.06 | 1.42 | 1.10 | 1.00 |
| fasta | `main` | 1.22 | 1.65 | 2.99 | 3.23 |
| fasta | `main_mt` | 1.13 | 1.86 | 1.22 | 1.54 |
| k-nucleotide | `main` | 2.31 | 2.29 | 7.06 | 7.59 |
| k-nucleotide | `main_mt` | 3.43 | 2.84 | 4.81 | 4.01 |
| mandelbrot | `main` | 5.24 | 4.10 | 27.45 | 29.02 |
| mandelbrot | `main_mt` | 5.74 | 6.71 | 3.77 | 4.92 |
| mandelbrot | `main_opt` | 1.55 | 0.97 | 13.71 | 6.85 |
| n-body | `main` | 1.71 | 1.27 | 1.73 | 1.27 |
| n-body | `main_opt` | 1.85 | 1.45 | 1.86 | 1.45 |
| pidigits | `main` | 2.76 | 2.16 | 2.60 | 2.16 |
| pidigits | `main_limbs` | 3.56 | 3.19 | 3.15 | 3.18 |
| regex-redux | `main` | 1.09 | 0.55 | 0.99 | 0.62 |
| regex-redux | `main_mt` | 1.00 | 0.61 | 0.79 | 0.53 |
| reverse-complement | `main` | 1.54 | 1.64 | 1.84 | 2.05 |
| reverse-complement | `main_mt` | 5.87 | 5.23 | 5.39 | 4.43 |
| spectral-norm | `main` | 1.75 | 2.06 | 7.06 | 10.00 |
| spectral-norm | `main_mt` | 2.92 | 2.64 | 1.60 | 2.02 |
| spectral-norm | `main_opt` | 1.18 | 1.30 | 4.80 | 6.32 |

- **Closer to Rust:** regex-redux (1.09 → 0.55, the regular expression engine is now Velt code in
  std), mandelbrot `main_opt` (1.55 → 0.97), binary-trees `main` (3.43 → 2.39), pidigits `main`
  (2.76 → 2.16, a new `BigInt`) and n-body `main` (1.71 → 1.27). For binary-trees, Rust's `Box`
  version came down at least as much (5.89 s → 3.28 s CPU, Velt 4.73 s → 3.24 s), so that ratio does
  not show faster Velt code.
- **Further from Rust:** fasta `main` (1.22 → 1.65), fasta `main_mt` (1.13 → 1.86), fannkuch-redux
  `main_mt` in CPU (1.06 → 1.42, while its wall time went from 1.10 to 1.00), mandelbrot `main_mt`
  (5.74 → 6.71) and spectral-norm `main` (1.75 → 2.06). For fasta `main` the Rust row explains it:
  Velt's CPU time fell by the same 0.66× as the Go programs', and the loaded run had measured
  `fasta_st` at 2.71 s against 2.08 s in the idle one.
- **Slower in absolute time:** Cranelift spectral-norm `main_opt` (0.64 s → 2.32 s CPU, 1.44 → 7.26).
- **More memory:** reverse-complement `main` (581 → 731 MB) and regex-redux `main` (239 → 368 MB).
  **Less:** k-nucleotide `main_mt` (1018 → 261 MB), whose tasks now share the sequence.

## All implementations

| program | implementation | wall s | CPU s | peak RSS MB | wall × Rust | CPU × Rust 1-thread |
|---|---|---:|---:|---:|---:|---:|
| binary-trees | Rust binary-trees | 0.262 | 2.152 | 239.8 | 1.00 |  |
| binary-trees | Rust binary-trees_box | 3.281 | 3.279 | 160.1 | 12.52 |  |
| binary-trees | Rust binary-trees_st | 1.356 | 1.354 | 162.2 | 5.18 |  |
| binary-trees | Velt LLVM main | 3.239 | 3.235 | 160.2 | 12.36 | 2.39 |
| binary-trees | Velt Cranelift main | 6.327 | 6.324 | 160.2 | 24.15 | 4.67 |
| binary-trees | Velt LLVM main_arena | 1.299 | 1.297 | 98.2 | 4.96 | 0.96 |
| binary-trees | Velt Cranelift main_arena | 3.114 | 3.112 | 98.2 | 11.89 | 2.30 |
| binary-trees | Velt LLVM main_mt | 0.637 | 4.625 | 160.6 | 2.43 | 3.42 |
| binary-trees | Velt Cranelift main_mt | 1.147 | 8.768 | 160.7 | 4.38 | 6.48 |
| binary-trees | Go main | 2.329 | 20.570 | 560.6 | 8.89 | 15.19 |
| binary-trees | Go main_st | 4.730 | 14.641 | 198.8 | 18.05 | 10.81 |
| binary-trees | Node main | 1.090 | 7.042 | 1404.2 | 4.16 | 5.20 |
| binary-trees | Bun main | 1.037 | 8.410 | 1232.7 | 3.96 | 6.21 |
| binary-trees | Node main_st | 4.804 | 6.815 | 1135.2 | 18.34 | 5.03 |
| binary-trees | Bun main_st | 3.423 | 4.055 | 1025.2 | 13.06 | 2.99 |
| fannkuch-redux | Rust fannkuch-redux | 2.160 | 17.617 | 2.1 | 1.00 |  |
| fannkuch-redux | Rust fannkuch-redux_st | 14.572 | 14.570 | 1.9 | 6.75 |  |
| fannkuch-redux | Velt LLVM main | 21.956 | 21.953 | 2.2 | 10.16 | 1.51 |
| fannkuch-redux | Velt Cranelift main | 37.320 | 37.318 | 2.2 | 17.28 | 2.56 |
| fannkuch-redux | Velt LLVM main_mt | 2.156 | 20.654 | 3.9 | 1.00 | 1.42 |
| fannkuch-redux | Velt Cranelift main_mt | 5.788 | 55.061 | 4.0 | 2.68 | 3.78 |
| fannkuch-redux | Go main | 3.968 | 15.793 | 4.3 | 1.84 | 1.08 |
| fannkuch-redux | Go main_st | 22.520 | 22.520 | 4.3 | 10.43 | 1.55 |
| fannkuch-redux | Node main | 3.111 | 30.055 | 147.4 | 1.44 | 2.06 |
| fannkuch-redux | Bun main | 2.380 | 22.960 | 87.8 | 1.10 | 1.58 |
| fannkuch-redux | Node main_st | 25.141 | 25.142 | 47.8 | 11.64 | 1.73 |
| fannkuch-redux | Bun main_st | n/a | | | | |
| fasta | Rust fasta | 0.688 | 0.786 | 2.4 | 1.00 |  |
| fasta | Rust fasta_st | 1.354 | 1.331 | 1.8 | 1.97 |  |
| fasta | Velt LLVM main | 2.225 | 2.197 | 2.5 | 3.23 | 1.65 |
| fasta | Velt Cranelift main | 3.194 | 3.169 | 2.5 | 4.64 | 2.38 |
| fasta | Velt LLVM main_mt | 1.060 | 2.470 | 21.5 | 1.54 | 1.86 |
| fasta | Velt Cranelift main_mt | 1.190 | 3.099 | 21.5 | 1.73 | 2.33 |
| fasta | Velt LLVM main_opt | 1.226 | 1.204 | 2.7 | 1.78 | 0.90 |
| fasta | Velt Cranelift main_opt | 1.932 | 1.905 | 2.8 | 2.81 | 1.43 |
| fasta | Go main | 1.077 | 2.322 | 13.4 | 1.57 | 1.74 |
| fasta | Go main_st | 2.695 | 2.662 | 4.2 | 3.92 | 2.00 |
| fasta | Node main | 0.939 | 3.031 | 107.5 | 1.36 | 2.28 |
| fasta | Bun main | 0.888 | 2.747 | 69.0 | 1.29 | 2.06 |
| k-nucleotide | Rust k-nucleotide | 0.395 | 1.727 | 133.1 | 1.00 |  |
| k-nucleotide | Rust k-nucleotide_st | 1.313 | 1.311 | 130.0 | 3.32 |  |
| k-nucleotide | Velt LLVM main | 2.999 | 2.997 | 251.7 | 7.59 | 2.29 |
| k-nucleotide | Velt Cranelift main | 5.740 | 5.738 | 251.7 | 14.53 | 4.38 |
| k-nucleotide | Velt LLVM main_mt | 1.585 | 3.727 | 261.0 | 4.01 | 2.84 |
| k-nucleotide | Velt Cranelift main_mt | 2.386 | 6.983 | 261.2 | 6.04 | 5.33 |
| k-nucleotide | Velt LLVM main_opt | 2.465 | 2.462 | 251.6 | 6.24 | 1.88 |
| k-nucleotide | Velt Cranelift main_opt | 5.233 | 5.231 | 251.7 | 13.25 | 3.99 |
| k-nucleotide | Go main | 1.698 | 15.045 | 242.5 | 4.30 | 11.48 |
| k-nucleotide | Node main | 7.446 | 19.894 | 435.3 | 18.85 | 15.17 |
| k-nucleotide | Bun main | 6.144 | 14.523 | 399.8 | 15.55 | 11.08 |
| mandelbrot | Rust mandelbrot | 0.276 | 2.649 | 32.9 | 1.00 |  |
| mandelbrot | Rust mandelbrot_st | 1.957 | 1.953 | 32.6 | 7.09 |  |
| mandelbrot | Velt LLVM main | 8.009 | 8.005 | 64.9 | 29.02 | 4.10 |
| mandelbrot | Velt Cranelift main | 8.740 | 8.736 | 64.9 | 31.67 | 4.47 |
| mandelbrot | Velt LLVM main_mt | 1.359 | 13.107 | 38.7 | 4.92 | 6.71 |
| mandelbrot | Velt Cranelift main_mt | 1.492 | 14.326 | 38.8 | 5.41 | 7.34 |
| mandelbrot | Velt LLVM main_opt | 1.890 | 1.887 | 65.0 | 6.85 | 0.97 |
| mandelbrot | Velt Cranelift main_opt | 3.727 | 3.724 | 65.1 | 13.50 | 1.91 |
| mandelbrot | Go main | 1.126 | 10.887 | 39.6 | 4.08 | 5.57 |
| mandelbrot | Go main_st | 7.416 | 7.398 | 4.2 | 26.87 | 3.79 |
| mandelbrot | Node main | 1.206 | 11.601 | 188.2 | 4.37 | 5.94 |
| mandelbrot | Bun main | 0.914 | 8.779 | 109.5 | 3.31 | 4.50 |
| mandelbrot | Node main_st | 8.875 | 8.868 | 57.2 | 32.16 | 4.54 |
| mandelbrot | Bun main_st | 7.991 | 7.989 | 42.3 | 28.95 | 4.09 |
| n-body | Rust n-body | 1.260 | 1.258 | 1.7 | 1.00 |  |
| n-body | Velt LLVM main | 1.601 | 1.599 | 2.1 | 1.27 | 1.27 |
| n-body | Velt Cranelift main | 2.961 | 2.959 | 2.2 | 2.35 | 2.35 |
| n-body | Velt LLVM main_opt | 1.825 | 1.824 | 2.2 | 1.45 | 1.45 |
| n-body | Velt Cranelift main_opt | 3.739 | 3.737 | 2.2 | 2.97 | 2.97 |
| n-body | Go main | 1.526 | 1.524 | 4.2 | 1.21 | 1.21 |
| n-body | Node main | 1.916 | 1.918 | 50.4 | 1.52 | 1.52 |
| n-body | Bun main | 2.341 | 2.344 | 25.2 | 1.86 | 1.86 |
| pidigits | Rust pidigits | 0.402 | 0.401 | 3.3 | 1.00 |  |
| pidigits | Rust pidigits_limbs | 1.216 | 1.215 | 2.3 | 3.02 |  |
| pidigits | Velt LLVM main | 0.869 | 0.868 | 4.0 | 2.16 | 2.16 |
| pidigits | Velt Cranelift main | 1.485 | 1.483 | 4.0 | 3.69 | 3.70 |
| pidigits | Velt LLVM main_limbs | 1.280 | 1.279 | 2.7 | 3.18 | 3.19 |
| pidigits | Velt Cranelift main_limbs | 2.796 | 2.795 | 2.8 | 6.96 | 6.97 |
| pidigits | Go main | 0.283 | 0.284 | 6.1 | 0.70 | 0.71 |
| pidigits | Node main | 5.265 | 5.271 | 178.9 | 13.10 | 13.14 |
| pidigits | Bun main | 0.740 | 0.938 | 105.1 | 1.84 | 2.34 |
| regex-redux | Rust regex-redux | 0.400 | 0.480 | 150.4 | 1.00 |  |
| regex-redux | Rust regex-redux_st | 0.451 | 0.449 | 150.1 | 1.13 |  |
| regex-redux | Velt LLVM main | 0.250 | 0.248 | 367.5 | 0.62 | 0.55 |
| regex-redux | Velt Cranelift main | 0.467 | 0.467 | 367.6 | 1.17 | 1.04 |
| regex-redux | Velt LLVM main_mt | 0.212 | 0.273 | 476.3 | 0.53 | 0.61 |
| regex-redux | Velt Cranelift main_mt | 0.390 | 0.612 | 475.1 | 0.97 | 1.36 |
| regex-redux | Go main | 6.744 | 29.516 | 397.0 | 16.86 | 65.74 |
| regex-redux | Node main | 1.095 | 1.450 | 1002.6 | 2.74 | 3.23 |
| regex-redux | Bun main | 0.308 | 0.385 | 460.2 | 0.77 | 0.86 |
| reverse-complement | Rust reverse-complement | 0.143 | 0.199 | 125.4 | 1.00 |  |
| reverse-complement | Rust reverse-complement_st | 0.185 | 0.165 | 125.2 | 1.29 |  |
| reverse-complement | Velt LLVM main | 0.293 | 0.270 | 731.4 | 2.05 | 1.64 |
| reverse-complement | Velt Cranelift main | 0.436 | 0.406 | 731.5 | 3.05 | 2.46 |
| reverse-complement | Velt LLVM main_mt | 0.633 | 0.863 | 514.1 | 4.43 | 5.23 |
| reverse-complement | Velt Cranelift main_mt | 0.908 | 1.295 | 518.8 | 6.35 | 7.85 |
| reverse-complement | Velt LLVM main_opt | 0.172 | 0.151 | 489.0 | 1.20 | 0.92 |
| reverse-complement | Velt Cranelift main_opt | 0.375 | 0.323 | 489.0 | 2.62 | 1.96 |
| reverse-complement | Go main | 0.120 | 0.236 | 143.5 | 0.84 | 1.43 |
| reverse-complement | Go main_st | 0.172 | 0.156 | 161.3 | 1.20 | 0.95 |
| reverse-complement | Node main | 1.955 | 1.991 | 224.5 | 13.67 | 12.07 |
| reverse-complement | Bun main | 1.695 | 1.693 | 359.0 | 11.85 | 10.26 |
| spectral-norm | Rust spectral-norm | 0.066 | 0.622 | 2.4 | 1.00 |  |
| spectral-norm | Rust spectral-norm_st | 0.321 | 0.319 | 2.1 | 4.86 |  |
| spectral-norm | Velt LLVM main | 0.660 | 0.658 | 2.5 | 10.00 | 2.06 |
| spectral-norm | Velt Cranelift main | 0.905 | 0.904 | 2.6 | 13.71 | 2.83 |
| spectral-norm | Velt LLVM main_mt | 0.133 | 0.842 | 10.6 | 2.02 | 2.64 |
| spectral-norm | Velt Cranelift main_mt | 0.278 | 1.932 | 10.7 | 4.21 | 6.06 |
| spectral-norm | Velt LLVM main_opt | 0.417 | 0.416 | 2.5 | 6.32 | 1.30 |
| spectral-norm | Velt Cranelift main_opt | 2.319 | 2.317 | 2.6 | 35.14 | 7.26 |
| spectral-norm | Go main | 0.172 | 0.677 | 5.7 | 2.61 | 2.12 |
| spectral-norm | Go main_st | 2.490 | 2.488 | 5.3 | 37.73 | 7.80 |
| spectral-norm | Node main | 0.297 | 2.155 | 164.1 | 4.50 | 6.76 |
| spectral-norm | Bun main | 0.230 | 1.664 | 79.9 | 3.48 | 5.22 |
| spectral-norm | Node main_st | 1.236 | 1.241 | 50.2 | 18.73 | 3.89 |
| spectral-norm | Bun main_st | 1.310 | 1.320 | 27.1 | 19.85 | 4.14 |

Best of 3 runs (wall and CPU seconds, peak RSS), official sizes.
