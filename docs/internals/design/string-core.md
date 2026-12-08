# The string core in std

Status: plan (#2196 track K). The layout it moves is in [std-layout.md §12](std-layout.md):
the 24-byte value stays the compiler's contract, the heap buffer behind it becomes std's.

## Summary

The last large part of the runtime is the string core: velt_rt's `str/` (heap buffers, appends,
slices, the breadcrumb table, the position cache, debug counters),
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
- **Equality, hashing and well-formedness** (#3983), **`Number(s)`** (#4002), **case mapping
  past ASCII** (#4080) and **the order of strings** (#4222) are std code.
- **A boolean's text, `Array<string>.join` and the owned copy of a borrowed string** (step S3's
  first part, S3a): std's `boolText` returns a literal (std/lang/hooks/string.velt); the join
  (std/lang/string/join.velt, a prebuilt hook module the prelude's `join` calls by role with its
  array's address and length) sums the pieces' lengths, then writes ASCII text of up to 23 bytes
  into an inline string, longer ASCII text into a builder of its size at once, and other text
  piece by piece into such a builder, whose appends join halves of a pair at a seam; the case
  mapping copies a borrowed string itself. `velt_rt_str_from_bool` and `_join` are gone;
  `velt_rt_str_own` stays for the byte cut (`byteSlice`) and a panic's key text, which copy any
  borrowed string, until std's buffer can (S4).
- **`u8[]` to strings and back** (#4072, step S1's first part): std/lang/bytes/utf8_text.velt;
  `velt_rt_bytes_from_str` and `velt_rt_bytes_to_str` are gone.
- **The string of one code unit** (step S5a): `String.fromCharCode` and the lone halves std cuts
  from a pair. One unit is always inline, so std writes its words (std/lang/string/unit_string.velt,
  with `strFromWords`); `velt_rt_str_from_char_code` is gone.
- **The cut of a byte range** (step S5b): std/lang/string/byte_slice.velt `byteSlice` decides a
  piece's form and writes the static and slice forms (std/lang/string/value_bits.velt); a slice's
  reference is the runtime's retain moved into its words (`strStoreWords`), and a copy is an empty
  builder's first text. `velt_rt_str_byte_slice` is gone; the runtime still releases slices, and
  the breadcrumb table's free and the epoch bump stay in that release until S4.

## Steps

| Step | Moves | Externs deleted | Rows |
|---|---|---|---|
| S0 | the runtime's position translation (str/crumbs.rs `unit_to_byte`, `byte_to_unit`, their tests); the table's layout and its free stay | none (no exports) | none: dead code |
| S1 | `u8[]` and strings (bytes.rs, except what str/ needs): the conversions went with #4072; left the zeroed buffer | `velt_rt_bytes_zeroed` | stdport bytes_utf8, utf8_decode, utf8_valid, base64, hex |
| S2 | the builder (strbuf.rs) as std's StringBuilder's hooks | the `velt_rt_strbuf_*` (13; 11 once #3998 lands) | strings.velt, string_methods*, json rows, template rows of bench/typical, number text rows |
| S3 | concat, append, `own` (push.rs; the order went with #4222; join and `from_bool` with S3a); concat and append move with S4 step 2 | `velt_rt_str_concat`, `_append` (S4 step 2), `_own` | strings.velt, string_methods*, template rows |
| S4 | the buffer (heap.rs, stats.rs, invariants.rs): alloc, retain, release, grow, the header move; step 1 (copy and drop: retain, release, the free with the tables and the epoch) is std's `strClone`, `strDrop` (std/lang/hooks/str_core.velt, std/lang/string/buffer_count.velt); step 2 (alloc, grow and the header move, with `s += t` and `a + b`) is std's `strAppend`, `strConcat` (std/lang/string/append.velt, buffer_alloc.velt, text_parts.velt) over the `rawRealloc` and `addressCopy` intrinsics | `velt_rt_str_clone`, `_drop` (step 1), `velt_rt_str_append`, `_concat` (step 2) | every row: clone and drop are the hottest calls; hello and medium build cost |
| S5 | slices (slice.rs, str_ops/slice.rs; case mapping went with #4080, `fromCharCode` with S5a, the cut with S5b); the table's free and the epoch (crumbs.rs, recent.rs) go with S4's release | `velt_rt_str_byte_slice` (S5b) | strings_utf16, string_methods_wide, split/trim rows, regex rows |

S4's end deletes what was left: velt_rt's `str/` keeps only the value's layout and its byte
reader (`str/mod.rs`, for velt_rt_wasm's output and its top-level `await` site) and the debug
counters (`str/stats.rs`, which go with the block counts, track L); `str_ops/`, `result.rs`,
`str_array.rs` and the Rust tests of the core (`tests/abi/`, with their Node tables) go, and the
process statics table loses its `str_epoch` slot: std bumps `STR_EPOCH` itself. velt_rt has no
string code, and velt_rt_wasm compiles only those two files of str/ in.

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
  runtime only (`cfg(debug_assertions)`). std's copy of them is compiled in under std's own
  `debug-runtime` condition, which a build has when the program links a debug runtime, with
  `--release` too (std-layout.md §5 "Conditional imports"): release programs pay nothing.
- **`lone` when unknown on wasm32.** The runtime stores `usize::MAX` as a `u64`, which is
  `0xFFFF_FFFF` on wasm32, where rt_abi.md says all ones. std's buffer code (S4) stores and reads
  all ones of the `u64` on every target.
- **The unit count read.** rt_abi.md gives `(int64_t)w1 >> 32` (an arithmetic shift, for LLVM's
  vectorizer); lowering's `str_units` masks with `0x7fffffff` after a logical shift. Equal for
  every valid string; S2 or S3 makes the two agree.
- **The debug allocator.** String buffers come from the runtime's raw allocator today and are
  not counted in the debug block counts; from S4 they come from std's heap hooks and are counted.
  The checking allocator itself moves later (track L), after S4.
