# markdown

Markdown to HTML with [pulldown-cmark](https://crates.io/crates/pulldown-cmark), a Rust crate
from crates.io, called through Velt's C FFI (`velt/ffi`, docs/internals/design/c-ffi.md): Rust is
a source language like C, and its `extern "C"` functions are declared with `declare c`.

- `native/cmark` is the crate: its `Cargo.toml` and `Cargo.lock` (cargo builds it `--locked`),
  and `src/lib.rs`, which exports three functions and the option bits. `package.velt` names it
  as the C library `cmark` (`native: { c: { cmark: { crate: "native/cmark" } } }`).
- `src/cmark.velt` declares them. Lists no header: velt writes one from the crate (cbindgen) and
  checks every declaration against it, so a parameter the crate changes is a compile error here,
  and the `CMARK_*` constants take their values from it.
- `src/markdown.velt` is the safe API. `toHtml(markdown, options)` passes the string's own bytes
  (`StrBytes`, no copy), and copies the HTML out of the block the crate returns before freeing
  it. `toHtmlAsync` renders on a thread of the crate's, which completes the call with the HTML
  through `velt_native` (`Completion<Text>` in Rust, `Completion<string>` in Velt).
- `native/velt_native` is a copy of the toolchain's `sdk/rust/velt_native` (velt.h in Rust): a
  package ships what its crate builds from.

```sh
velt run demo.velt
velt run --release demo.velt
```

The first build runs cargo, which downloads pulldown-cmark and its four dependencies; a debug
build links the crate's shared library, a release build its static one (a DLL on Windows).
`demo.expected.txt` is the output.

## Rows

`bench/rows.sh` measures instructions per render (cachegrind, Linux) of `bench/bench.velt`
against `bench/rust`, which calls the crate from Rust, both release builds.
