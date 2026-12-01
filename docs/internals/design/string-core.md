# The string core in std

Status: plan (#2196 track K). The layout it moves is in [std-layout.md §12](std-layout.md):
the 24-byte value stays the compiler's contract, the heap buffer behind it becomes std's.

## Summary

The last large part of the runtime is the string core: velt_rt's `str/` (heap buffers, appends,
slices, joins, ordering, the breadcrumb table, the position cache, debug counters),
`strbuf.rs` (the builder), `bytes.rs` (`u8[]` to and from strings) and `str_array.rs`. It moves
into std in six pull requests, S0 to S5, each deleting the externs it replaces with their rows in
runtime_exports.txt, crates/velt_rt/tests/std_externs.rs, rt_abi*.md and velt_rt_wasm. None
changes what a program sees; each is measured against its base by cachegrind (rows below), within
3 percent, with the build cost of hello and of a medium program.

## What is std's already

- **Position translation (#2816).** `charCodeAt`, `slice`, `substring`, `charAt` and `at` past
  ASCII are std code (std/lang/string/positions.velt). std reads and extends the breadcrumb table
  in the buffer's prefix itself (std/lang/string/crumbs.velt) and keeps its own two-entry position
  cache, keyed as the runtime's and expired by the same epoch (`STR_EPOCH`, a process static).
  The runtime's `unit_to_byte` / `byte_to_unit` (str/crumbs.rs) have no caller outside its tests.
- **Reading the value.** std reads the words (`strWord0/1/2`), the address of the bytes
  (`strDataAddress`), and writes the inline and static forms (`strAsciiWords`,
  `strBorrowedWords`); the string hash is computed in Velt by std/lang/map/utf8_key.velt with the
  runtime's constants.
- **Equality, hashing and well-formedness** (#3983), **`Number(s)`** (#4002) and **case mapping
  past ASCII** (#4080) are std code.
- **`u8[]` to strings and back** (#4072, step S1's first part): std/lang/bytes/utf8_text.velt;
  `velt_rt_bytes_from_str` and `velt_rt_bytes_to_str` are gone.
- **The builder's appends** (step S2a): every append to a builder is the string append; text
  that is not a string is appended as a view of its bytes (lowering's literal text,
  std/lang/string/push_bytes.velt). The unit count is read as rt_abi.md gives it,
  `(w1 >> 32) & 0x7fffffff`, by lowering and the document alike.

## Steps

| Step | Moves | Externs deleted | Rows |
|---|---|---|---|
| S0 | the runtime's position translation (str/crumbs.rs `unit_to_byte`, `byte_to_unit`, their tests); the table's layout and its free stay | none (no exports) | none: dead code |
| S1 | `u8[]` and strings (bytes.rs, except what str/ needs): the conversions went with #4072; left the zeroed buffer | `velt_rt_bytes_zeroed` | stdport bytes_utf8, utf8_decode, utf8_valid, base64, hex |
| S2 | the builder (strbuf.rs): its appends become the string append (S2a); making, adopting, committing and finishing a builder are buffer operations and move with S4; the two inspect pushes go with #3998 | S2a: `velt_rt_strbuf_push_str`, `_push_bytes`, `_push_words`, `_push_u8s`, `_push_bool`, `_push_byte`, `_drop`; with S4: `_new`, `_adopt`, `_commit`, `_finish` | strings.velt, string_methods*, json rows, template rows of bench/typical, number text rows |
| S3 | concat, append, join, `from_bool`, `own`, ordering (push.rs, join.rs, order.rs) | `velt_rt_str_concat`, `_append`, `_join`, `_from_bool`, `_own`, `_cmp` | strings.velt, string_methods*, sort rows, template rows |
| S4 | the buffer (heap.rs, stats.rs, invariants.rs): alloc, retain, release, grow, the header move | `velt_rt_str_clone`, `_drop`, and the builder's `velt_rt_strbuf_new`, `_adopt`, `_commit`, `_finish` (S2) | every row: clone and drop are the hottest calls; hello and medium build cost |
| S5 | slices and characters (slice.rs, str_ops/slice.rs; case mapping went with #4080), the table's free and the epoch (crumbs.rs, recent.rs) | `velt_rt_str_byte_slice`, `_from_char_code` | strings_utf16, string_methods_wide, split/trim rows, regex rows |

After S5 velt_rt has no string code, and velt_rt_wasm drops its `#[path]` copies of str/,
strbuf.rs, bytes.rs and str_array.rs in the steps that delete them.

## Rules for every step

- **One copy of the layout.** The prefix's offsets, the slice bits, `MAX_LEN`, the inline limits
  and the hash constants are defined once in std/lang/string/ and imported; a step that adds a
  second copy of one deletes the Rust one in the same pull request.
- **Hot paths stay inline.** LLVM's helpers (`velt.str_drop`, `velt.str_eq`, `velt.str_hash`,
  `velt.str_cmp_byte`, `velt.str_byte_cmp`) and lowering's inline forms keep the value-level fast
  paths; only their slow calls change from runtime externs to std hooks. Cranelift (debug builds)
  calls the hooks directly.
- **A prebuilt hook module.** The core runs in every program, so it ships as a prebuilt hook
  module as stdout does (#3950); a step whose build cost shows on hello is not done until it is.
- **Atomics as the runtime's.** The count uses std's atomics at an address with the orders of
  std-layout.md §12; a release that frees on a count of 1 does a plain load, no read-modify-write.
- **WebAssembly too.** The value and the prefix are the same on wasm32 (with `MAX_LEN` of the
  target), so each step's std code serves wasm32-wasip1 and the JS host; the wasm goldens run.

## Open items

- **Debug-only counters.** `VELT_RC_STATS` and the invariant checks are compiled into a debug
  runtime only (`cfg(debug_assertions)`). std has no build-profile condition (`std/imports.velt`
  selects by target only); S4 needs one (a `debug` condition for builds without `--release`) or
  a run-time check of the variable at start, which costs a load and a branch per count change.
- **`lone` when unknown on wasm32.** The runtime stores `usize::MAX` as a `u64`, which is
  `0xFFFF_FFFF` on wasm32, where rt_abi.md says all ones. std's buffer code (S4) stores and reads
  all ones of the `u64` on every target.
- **The debug allocator.** String buffers come from the runtime's raw allocator today and are
  not counted in the debug block counts; from S4 they come from std's heap hooks and are counted.
  The checking allocator itself moves later (track L), after S4.
