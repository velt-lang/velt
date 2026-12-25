# markdown

Markdown to HTML with [pulldown-cmark](https://crates.io/crates/pulldown-cmark), a Rust crate
from crates.io, called through Velt's C FFI (`velt/ffi`, docs/internals/design/c-ffi.md): Rust is
a source language like C, and its `extern "C"` functions are declared with `declare c`.

- `native/cmark` is the crate: its `Cargo.toml` and `Cargo.lock` (cargo builds it `--locked`),
  and `src/lib.rs`, which exports its functions, the struct of a result and the option bits.
  `package.velt` names it as the C library `cmark`
  (`native: { c: { cmark: { crate: "native/cmark" } } }`).
- `src/cmark.velt` declares them. Lists no header: velt writes one from the crate (cbindgen) and
  checks every declaration against it, so a parameter the crate changes is a compile error here,
  and the `CMARK_*` constants take their values from it.
- `src/markdown.velt` is the safe API. `toHtml(markdown, options)` passes the string's own bytes
  (`StrBytes`, no copy), and copies the HTML out of the block the crate returns before freeing
  it. `toHtmlAsync` calls `cmark_render`, declared `async`: the crate's function blocks while it
  renders, so each call runs on a thread of the `cmark` library's pool (at most
  `VELT_NATIVE_THREADS_CMARK` threads, or `nativeThreads: { cmark: n }` in a program's
  `package.velt`), which reads the `CString` in place and writes the HTML into a `CmarkHtml`
  cell. The binding holds the cell in a `NativeHandle` (released with `cmark_html_free`) and
  copies the HTML out of it, so a call whose awaiting task is cancelled still frees its cell and
  HTML once the crate returns. `cmark_live()` counts what the crate gave away and nobody freed
  yet, for tests.

```sh
velt run demo.velt
velt run --release demo.velt
```

The first build runs cargo, which downloads pulldown-cmark and its four dependencies; a debug
build links the crate's shared library, a release build its static one (a DLL on Windows).
`demo.expected.txt` is the output.

## Rows

`bench/rows.sh` measures instructions per render (cachegrind, Linux) of `bench/bench.velt`
against `bench/rust`, which calls the crate from Rust, both release builds. On x86-64 Linux (4
cores), Velt at 401f810fdb (2026-12-21), the long document being docs/internals/design/c-ffi.md at
that commit:

| document | Rust | `toHtml` | `toHtmlAsync` |
|---|---:|---:|---:|
| long (94,242 bytes) | 4,699,884 | 5,073,812 (+8.0%) | 5,902,916 (+26%) |
| short (68 bytes) | 12,097 | 13,661 (+13%) | 18,081 (+49%) |

`toHtmlAsync`'s cell and handle cost 76 instructions a short render over returning the result by
value (18,005 at 7a9776919f on the same machine), and 87 a long one.

`toHtml` adds the call and one copy of the HTML out of the crate's block, checked as UTF-8
(about 3 instructions a byte); the text going in is not copied. `toHtmlAsync` adds a copy of the
text into a `CString`, the call's trip to a thread of the `cmark` pool and back, and the same
copy of the HTML: worth it for a document long enough to hold up the caller, not for a line.
When it started a thread per call and completed through `velt_native` instead, the short row
was 53,837 and the long one 6,002,289 (on another machine, at 452a0c1928, where the pool's were
16,907 and 5,871,331).
