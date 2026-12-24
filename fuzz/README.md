# Fuzzing (cargo-fuzz / libFuzzer)

Standalone crate (its own `[workspace]`; not part of the compiler workspace or its gates).
Needs a nightly toolchain and `cargo install cargo-fuzz`; on Windows use WSL or Linux.

| Target | Input | Property |
|---|---|---|
| `parse` | source text | the parser never panics; a file that parses formats (`velt fmt`) to text that parses to the same AST (spans aside), and formatting is idempotent |
| `compile` | source text | load + parse + sema + lowering + VIR verification never panic and never report an ICE |
| `opt` | seed + 2 args | a random VIR program (the LLVM backend tests' generator) gives the same result and extern calls in the reference interpreter before and after `velt_opt` (`None` and `Speed`), and stays valid |
| `codegen` | seed | the same programs, plain and optimized, compile with Cranelift (plain and optimizing) and to LLVM IR |
| `float_fmt` | 8 bytes (f64 bits) | the runtime's number formatting equals ECMAScript `Number::toString` (reference in `src/numbers.rs`) and round-trips |

```sh
cd fuzz
./seed.sh                                    # seed corpora from the goldens, examples, std + seeds/
cargo +nightly fuzz run parse -- -max_total_time=600
cargo +nightly fuzz run compile -s none      # no sanitizer: ~20x faster for this target
cargo +nightly test --lib                    # the properties on known inputs
```

`seeds/<target>/` holds hand-written seeds for syntax no golden covers yet (`seeds/parse/jsx.velt`:
TSX); the formatter's corpus tests (`crates/velt_fmt/tests`) format them too.

The properties live in `src/` (one module per stage) so they are unit-tested; the targets in
`fuzz_targets/` are one-liners. `velt_rt`'s rlib defines the C `main`, so the fuzz binaries
start libFuzzer from the `velt_main` it calls (`src/entry.rs`).

The package manager's archive extractor is Velt, which libFuzzer doesn't run:
`packages/vpm/tests/extract/mutate.test.velt` gives it damaged archives, `VELT_FUZZ_ROUNDS` of them
(3000 by default) from the seed `VELT_FUZZ_SEED`.

The HTTP server and the readers of `velt/net` are Velt too, and take the same two variables:
`packages/http-server/tests/mutate.test.velt` sends damaged requests at once and in pieces (600
rounds), and `std/net/damaged.test.velt` gives damaged HPACK blocks, WebSocket frames and multipart
forms to their readers (3000 rounds).
