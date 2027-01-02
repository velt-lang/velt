# Native code through `declare c` and `unsafe`

Status: partly implemented. Issue: [#2187](https://github.com/velt-lang/velt/issues/2187).

## Summary

`declare c` is the one way Velt calls native code, whatever language the library is written in:
the platform's C library, C sources bundled with a package, or a system library. The parts:

1. **`declare c("lib")` declarations**, checked against the library's C headers per target. The
   manifest maps each logical library name to a library per target; `"c"` is the platform's C
   library.
2. **`unsafe { … }` blocks and `unsafe function`s** mark every call into native code and every
   raw operation, each with a `// SAFETY:` comment saying why it is sound.
3. **A trust boundary**: only std and the packages with native code that the program lists in
   `allowNative` may contain unsafe code or import the raw types, so user code works with a
   binding's safe API and an audit reads exactly the marked places.
4. **`@export("c_name")`**: the other direction, a Velt function C calls by name or address.

The shape follows C#'s: `unsafe` blocks allowed per project, `[LibraryImport]` declarations,
per-platform library resolution and `SetLastError`. Velt is stricter where it can be: there is
no run-time marshalling layer, declarations are checked against headers, and the consuming
program opts in to each package's native code explicitly.

`declare c` is the only way to call native code: the Velt-specific native ABI packages' Rust
crates used (its runtime function table, export signatures and handle tables) was removed in
#2563.

## Motivation

A C library has no table of signatures in the compiler: the declaration itself is the statement
of the C signature, and a wrong one corrupts memory. So the design has three parts: **what
crosses** (types and their lowering), **checking the declaration against the library's
headers**, and **marking and confining the code that relies on it** (`unsafe`, `allowNative`).

The `velt/db/sqlite` package of [velt-lang/db](https://github.com/velt-lang/db) is the worked example: it calls SQLite's C API directly, each call one direct C
call with no glue layer, no handle table and no lock in between, and passes strings without
copying them:

```ts
// packages/sqlite/src/sqlite3.velt (excerpt)
import { CString, Out, Ptr, StrBytes } from "velt/ffi";

export declare c type sqlite3;
export declare c type sqlite3_stmt;

export declare c("sqlite3") function sqlite3_open_v2(
  name: CString,
  db: Out<Ptr<sqlite3> | null>,
  flags: i32,
  vfs: null,
): i32;
export declare c("sqlite3") function sqlite3_bind_text(
  s: Ptr<sqlite3_stmt>,
  i: i32,
  v: StrBytes,
  n: i32,
  destructor: Ptr<void>,
): i32;
export declare c const SQLITE_OK: i32;
export declare c const SQLITE_TRANSIENT: Ptr<void>;   // the value comes from sqlite3.h
```

```ts
// packages/sqlite/src/connection.velt (excerpt)
const out = new Out<Ptr<sqlite3> | null>(null);
// SAFETY: the name is NUL-terminated, and `out` is written before the call returns.
const rc = unsafe { sqlite3_open_v2(name, out, flags, null) };
const db = out.value;
```

The `unsafe` blocks are the package's whole trusted base, each with its reason; the exported
classes are the safe API.

## Design

### Declarations

`declare c("<library>") function name(params): R;` is a declaration kind of its own in the AST,
HIR and VIR. The keyword is `c` because it names the ABI, which every language here speaks.

- `<library>` is a **logical name** that the package's manifest maps to a library per target
  ("Where libraries come from"); `"c"` is the platform's C library. The compiler never names a
  platform or a library.
- The link symbol is `name`; a `$suffix` is ignored, so one module can declare one symbol with
  several signatures (`memcpy$sched`).
- **`declare c type sqlite3;`** declares a type that exists only behind pointers: `Ptr<sqlite3>`
  and `Ptr<sqlite3_stmt>` are different types. A `declare c type` cannot be made with `new`.
- **`declare c struct S { … }`**: a C struct ("C structs").
- **`declare c const NAME: T;`**: a constant whose value comes from the headers per target
  ("Constants from headers"), never written by the binding: a wrong flag is as unsafe as a
  wrong signature (`SQLITE_STATIC` for `SQLITE_TRANSIENT` is a use-after-free).
- **`declare c("<library>") let name: T;`** (or `const`, read-only): a variable the C library
  defines ("C variables").
- Variadic functions end with `...args: CVarArgs` ("Variadic functions").
- A declaration is allowed on every target; a reachable call where the manifest maps no library
  for the target is an error naming the target and the caller, so portable code chooses per
  platform with conditional imports.

Declaring is safe; calling needs `unsafe`.

### `unsafe` blocks and functions

```ts
// SAFETY: `p` comes from sqlite3_prepare_v3 and is finalized once.
const release = (p: Ptr<sqlite3_stmt>) => unsafe { sqlite3_finalize(p) };

/**
 * Unsafe: `p` points at `n` readable floats.
 */
unsafe function sum(p: Ptr<f32>, n: usize): f32 { … }
```

- **Syntax.** `unsafe { … }` is a block statement, read like `try { … }`. In expression position
  `unsafe { expr }` holds one expression and evaluates to it. `unsafe` is a modifier on
  functions and methods, read like `async` (`unsafe function`, `unsafe async function`,
  `static unsafe m()`), and an unsafe function's body is unsafe code. `unsafe` is a contextual
  keyword: it stays usable as an identifier where neither `{` nor a function follows it on the
  same line. Interface members cannot be `unsafe`.
- **Unsafe contexts are lexical.** Functions written as expressions inside an unsafe block
  (arrows, function expressions, object-literal methods) are unsafe code; nested function
  declarations and class members are not, nor are an unsafe function's default parameters.
- **Unsafe functions are not values.** A function type cannot say it is unsafe, so an unsafe
  function used as a value (not called) is an error; a safe arrow that calls it in an `unsafe`
  expression is the value.
- **What requires `unsafe`**: calling a `declare c` function, reading or writing a C variable,
  and calling an unsafe function, which includes velt/ffi's raw operations (`Ptr.at`,
  `readBytes`, `readUtf8`, `readCString`, `errno`, `setErrno`) and std's `addressLoad`
  intrinsic.
- **What stays safe**: making a `CString` or an `Out`, passing a `string` as `StrBytes`,
  reading a `declare c const`, and everything type-checked.
- **`// SAFETY:` comments.** In packages, each unsafe block and expression needs a comment
  containing `SAFETY:` in the comment lines directly above it, and each unsafe function such a
  comment or an `Unsafe:` paragraph in its doc comment saying what callers must guarantee. A
  missing one is an error (`crates/veltc/src/native/trust.rs`). std follows the same rule,
  enforced by a test rather than at every build.

### What crosses

| Velt | C | Notes |
|---|---|---|
| `bool`, `i8`…`i64`, `u8`…`u64`, `isize`, `usize`, `f32`, `f64` | `_Bool`, `int8_t`…, `ssize_t`, `size_t`, `float`, `double` | by value; `bool` is C's `_Bool` only, never an `int` flag |
| `Ptr<T>`, `Ptr<T> \| null` | `T *` | an address; `null` is `NULL` |
| a `@repr("transparent")` struct (velt/compiler) | its one field's C type | exactly as the field, on every target: `struct Meters { readonly m: f64; }` is a `double`, not a C struct of one (which Windows x64 passes in an integer register) |
| `null` (as a parameter type) | any pointer | always `NULL` |
| `readonly T[]`, `T[]` (`T` a number type), views of bytes | `const T *` / `T *` | the first element's address, borrowed for the call; the binding passes the length |
| `readonly S[]`, `S[]` (`S` a C struct) | `const S *` / `S *` | the same: the elements are inline at C's layout; `S[]` only when every field of `S` takes any bits C writes (no `bool`, no non-null pointer) |
| `StrBytes` | `const char *` | a `string`'s UTF-8 bytes, borrowed, no NUL; the binding passes `byteLength(s)` |
| `CString` | `const char *` | an owned NUL-terminated copy (`new CString(s)`, refusing a NUL inside) |
| `Out<T>` | `T *` | the `value` C writes through the pointer: a number, `bool`, `Ptr<U> \| null` for a `U **`, or a C struct |
| `Ref<S>` | `const S *` | a C struct C reads: the call passes the struct, and C gets the address of a copy, borrowed for the call; `Ref<S> \| null` passes `NULL` for `null` |
| `CFunction<F>`, `CFunction<F> \| null` | a function pointer | `F`'s signature; a top-level function or an arrow that captures nothing converts to one ("Function pointers") |
| a `declare c struct` | the struct by value | x86-64 Linux, macOS (System V) and Windows (Win64), arm64 Linux, macOS and Windows (AAPCS64), wasm32 |
| `void` | `void` | as a result |

- **No hidden conversions.** A `string` crosses only as a `StrBytes` parameter (the declaration
  says so) or through a `CString` the binding made. A `string` passed to any other parameter is
  an error that names `StrBytes`.
- **Strings to C without a copy.** Velt strings are stored as UTF-8 (canonical WTF-8,
  [rt_abi.md](../contracts/rt_abi.md) "Strings"), so a `StrBytes` argument is the string's own
  bytes. A string whose header says it may hold a lone surrogate is copied first with U+FFFD for
  each; U+FFFD is 3 bytes like the surrogate, so `byteLength(s)` stays exact. Well-formed strings
  never copy.
- **Arrays** are read at the call, after every argument is evaluated, and borrowed for its
  duration: the array cannot grow, shrink or move while C holds the address, and C may not keep
  it. A `T[]` parameter not written `readonly` is a mutable borrow, refused for a read-only
  array. An empty array crosses as a non-null address aligned for the element type; only `null`
  is `NULL`.
- **Pointer results.** A `Ptr<T>` result (not `| null`) that is NULL stops the program, naming
  the C function, since C has no non-null pointer type a header could state.
- **Strings from C** are read explicitly, in unsafe code: `readUtf8(p, len)`, `readCString(p)`
  and `readBytes(p, len)` copy; invalid UTF-8 becomes U+FFFD. C keeps ownership of `p`.
- `Ptr<T>` points at a `declare c type`, a number, `bool`, `void`, a C struct or another
  pointer; a pointee that is a type parameter is checked where it is instantiated. It is a type
  of its own (`hir::TyKind::Ptr`, declared in `std/ffi/ptr.velt`), one machine word, and
  `Ptr<T> | null` is the same word with 0 as `null`, so nothing converts at a C call. Nothing
  puts 0 in a `Ptr<T>`: `Ptr.at(0)` stops the program (`Ptr.orNull` gives `null` for 0), and on
  wasm32 so does an address past 32 bits.
- **`Out<T>`** takes a number, `bool`, `Ptr<U> | null` or a C struct only: C may write NULL into
  a non-null pointer, and writing a class reference, a `symbol` or a `shared<T>` would forge one.
  C writes the `Out`'s private field `held`; `value` is an accessor that reads it through the
  std-only `cArrived<T>`, as `Ptr.read` reads C memory: each `bool` is its byte's truth (0 or
  not), and a C struct's fields declared `Ptr<T>` are checked where `value` is read, not when C
  returns, since a C function that fails often leaves its out-struct untouched and a caller that
  tests its result first never reads it. One C left NULL stops the program at the read, naming
  the field (``field `text` of the `Out<Label>` read is NULL``). A `T` holding neither passes as
  it is. As a value, an `Out` prints as `Out { value: 3 }` and serializes as `{"value":3}` (an
  inspect hook and `toJSON`, both reading `value`), and a spread (`{ ...out }`) copies no
  accessor, as in JS, so it is `{}`. An `Out<S>` of a C struct aligned above 8 bytes, what the
  `Out` object gives its value, is refused where it is passed (none can be declared today).
- **`Ref<S>`** (#2187) is velt/ffi's alias of `S`, a `declare c struct`, for a parameter only:
  the declaration says `Ref<S>`, and the call passes the struct itself, as a `StrBytes` parameter
  takes a `string`. The call copies it and C gets the copy's address (`CTy::Ref`), borrowed for
  the call: C must not keep the pointer (the `unsafe` block's promise), and what C does to the
  copy, `const` cast away, never reaches the caller's value. `Ref<S> | null` passes `NULL` for
  `null`. It is recognized through a program's type aliases too, generic ones included
  (`type R = Ref<S>`, `type Id<T> = T` as `Id<Ref<S>>`, `type M<T> = T | null`): each resolves
  to `S`, which would otherwise cross by value. A `Ref` of anything else, a `Ref` written
  anywhere else in a C function's signature (`Ref<S>[]`, `Ref<S> | undefined`), a C function
  returning one, and a `Ref` in a C struct's field (where it would be `S` inline; a field that
  points is `Ptr<S>`) are errors at the declaration (collect/c_ref.rs). Elsewhere `Ref<S>`
  is just `S`, as `StrBytes` is `string`.
- **An array of C structs** (#2187) crosses as an array of numbers does (`CTy::Buf`): its
  elements are inline at C's layout (the struct's aggregate, its size the stride), so the first
  element's address is a `const S *` (`readonly S[]`) or an `S *` C may write, borrowed for the
  call. C writing an element writes its bytes as they are, so `S[]` is refused when `S` has a
  `bool` field (C could write another byte) or a non-null pointer field (C could write `NULL`),
  also in a nested struct (collect/c_sig.rs `c_unwritable`). `readonly S[]` of them is not:
  C promises not to write it, and the header check holds C to it, as for `Ref<S>`. `readonly`
  is read where the parameter is written or through a type alias (`type Flags = readonly
  Flag[]`). The header check compares the elements by the definition they name, and takes
  `void *` as for numbers (`fwrite`, `qsort`).
- **`Ptr.cast<U>(p)`** (unsafe) is the same address as a pointer to a `U`, `(U *)p` in C: the
  pointee of `p` is inferred (sema `static_call.rs`; Velt has no partial inference of type
  arguments otherwise). Nothing is converted or checked; a `Ptr<T> | null` is narrowed first.
- **A pointer in the language** is Copy, prints as `Ptr(0x7ffd5e8c1a30)`, compares and hashes by
  address, narrows and is truthy, and crosses workers as it is. Text of it (`${p}`, also as an
  element, `${[p]}`), `typeof`, ordering, arithmetic, JSON, a pointer to another C type, and
  conversion to or from `any`, `unknown`, `object` or an interface are compile errors, through
  a type parameter too; `Ptr.addressOf(p)` gives the address. A class or array holding one
  still converts to `any`, as one holding a SIMD vector does.

### Errors: `errno` and `GetLastError`

A declaration asks for the error, as .NET's `SetLastError` does per P/Invoke:

```ts
declare c("c", { errno: true }) function open(path: CString, flags: i32): i32;
```

Right after a call of such a function, lowering stores the C library's `errno` into the thread's
error slot, std's `ThreadLocal<i32>` `OS_ERROR` (`std/os/rt.velt`): `*__error()` on Apple
platforms, `*__errno_location()` with glibc and musl, `*_errno()` from the Universal CRT for the
library `c` on Windows, and `GetLastError()` for any other library on Windows. No runtime code
runs between the call and the store. `lastOsError()` reads the slot; it is meaningful only after
a call that asked, since any other call leaves the slot alone. The accessor per target is
`crates/velt_vir/src/c_abi.rs`, the one fact about the C library that lowering keeps.

Capture is off by default because its cost is a call and a store per C call, and many libraries
report failures through results and never need it (SQLite's range select of a hundred rows costs
9% more with it). Whether a call captures depends only on its declaration, never on whether
the program reads `lastOsError()` elsewhere.

Wrappers that need `errno` only on failure declare the function without `errno: true` and read
it themselves when the call returned -1 (std's `keepOsError`, `std/os/rt.velt`), so successful
calls pay nothing.

### Setting `errno`

Code that must restore the live `errno` (a signal handler returns with the `errno` it found)
reads and writes the C library's own through velt/ffi's unsafe `errno()` and `setErrno(value)`.
They are std code over `declare c`: each C library gives the address of the calling thread's
`errno` through a function of its own (`__error()`, `__errno_location()`, `_errno()`), chosen by
the conditional import `#errno-location` (`std/imports.velt`). Where there is none
(WebAssembly, JS hosts) `errno()` is 0 and `setErrno` does nothing. `errno` itself is a
thread-local variable, which a C variable declaration cannot name.

### C variables

A C library's variable is declared like a function of the library, with `let` (the program may
assign it) or `const` (only read):

```ts
declare c("c") let environ: Ptr<Ptr<u8> | null>;
declare c("tiny") let verbosity: i32;
declare c("tiny") const version_number: u32;
```

- **Syntax**: a module-level declaration with no initializer (C defines it) and no options. The
  parenthesized library is the difference between `declare c const NAME` (the header's
  compile-time value) and `declare c("lib") const name` (a variable in the library's memory,
  read at run time).
- **Types**: an integer, `f32`, `f64`, `bool`, `Ptr<T>` or `Ptr<T> | null`.
- **Use**: a read is a load from C memory at each use (never narrowed, never folded), and
  `x = v` or `x op= v` stores there; both need unsafe code, since C or another thread may change
  it at any time. A `const` one cannot be assigned. A `Ptr<T>` one that holds NULL stops the
  program at the read.
- **Lowering**: one `Import` static per symbol, with no contents (`vir::StaticData::c_global`).
  LLVM declares an `external global`; Cranelift a writable data import. On Windows every C
  library is a DLL, and a DLL's variable is reached through the import library's
  `__imp_<name>` pointer, so lowering takes that symbol and loads the address from it; no backend
  needs `dllimport`. For `velt dev` the driver lowers with `LowerOptions::jit`, which names the
  variable itself, since only a linker makes `__imp_<name>`.
- **Header check**: the headers must declare a variable of that name with external linkage and
  the matching C type. A `let` of a `const` C variable is an error, and so is a `static` one (no
  link symbol) or a thread-local one (each thread has its own, which a symbol does not name).

### Variadic functions

C's `...` (`fcntl`, `open`, `ioctl`, `printf`) is the declaration's last parameter,
`...args: CVarArgs`:

```ts
import { CVarArgs } from "velt/ffi";

declare c("c") function fcntl(fd: i32, cmd: i32, ...args: CVarArgs): i32;

// SAFETY: `fd` is open; F_SETFL takes an `int`.
unsafe { fcntl(fd, F_SETFL, flags | O_NONBLOCK) };
```

- **What a call passes.** The fixed parameters are checked as any C call's. Each further argument
  is an integer, `f32`, `f64`, `bool`, `Ptr<T>`, `Ptr<T> | null`, `null` or a `declare c struct`
  (by value, below). Anything else is an error naming its type (a `string`, an array, a class, a
  spread). A number literal has no type
  of its own there, so it is an error with the fix (`0 as i32`, `1.5 as f64`): C reads the bits
  as the format or the command says, and a guessed `f64` where C reads an `int` is a wrong value.
- **C's default argument promotions** happen in lowering (`crates/velt_vir/src/lower/c_call.rs`):
  an integer narrower than `int` and `bool` pass as an `int`, extended by their own signedness,
  and an `f32` as a `double`.
- **Each backend uses the target's variadic convention.** LLVM declares the function `(…, ...)`
  and places the arguments itself. Cranelift has no variadic calls, so each call is an ordinary
  one whose signature puts the arguments where the convention wants them
  (`crates/velt_codegen_cl/src/function/variadic.rs`), as rustc_codegen_cranelift does: on Apple
  arm64 zeros fill the argument registers so each variadic argument lands in its stack slot; on
  Windows a variadic `double` passes its bits as an integer. SysV x86-64 also wants `%al` to
  bound the vector registers used, which Cranelift cannot set, so a debug build (and `velt dev`)
  on x86-64 Linux or macOS refuses a call with a float variadic argument, naming `--release` as
  the way.
- **A C struct in `...`** crosses as the target's variadic convention passes it
  (`crates/velt_vir/src/c_struct_abi/variadic.rs`, checked against clang by
  tests/c_struct_varargs.rs): as a named argument on x86-64 (System V, Win64), arm64 Linux and
  wasm32 (where a one-scalar struct narrower than 32 bits takes an `int`'s slot); on Apple arm64
  every variadic argument is on the stack, a struct of 16 bytes or less, or an HFA, as its bytes
  and a larger one by reference; on Windows on arm64 a variadic function's structs, fixed ones
  too, have no HFA rule: 16 bytes or less in integer registers, larger by reference. Such a call
  has an extern of its own call shape (`vir::CAbi::fixed`), since the words and `byval` copies
  it passes differ from call to call. A struct of floats in `...` is a float variadic argument
  for Cranelift on x86-64 Linux and macOS, so a debug build refuses it as it does a `double`.
- **Header check.** A declaration with `CVarArgs` matches a variadic prototype and one without it
  a fixed one; each mismatch is an error with the fix.

### One C function, several declarations

One C function is often declared more than once in a program (velt/ffi declares
`memcpy(dst: u8[], src: Ptr<u8>, n: usize): Ptr<u8>`, the unwinder
`memcpy(dst: Ptr<u8>, src: StrBytes, n: usize): Ptr<u8>`, the scheduler
`memcpy$sched(dst: Ptr<u8>, src: Ptr<u8>, n: usize): Ptr<u8>`). They link one symbol, so they
must pass the same C signature, but they need not name the same Velt types.

- **Same C signature** is decided by class, the same on every target: every pointer form and
  `isize`/`usize` are one class (a machine word); each other integer is its own class by width
  and signedness; `bool`, `f32`, `f64` and `void` are classes of their own. Two declarations
  agree when they have as many fixed parameters, both or neither are variadic, and each position
  is of one class.
- **Lowering**: the symbol's first call fixes the extern's VIR signature, and a call through
  another declaration of the same C signature casts each argument and the result whose VIR type
  differs, so no backend sees two signatures.
- **A real mismatch is an error** at each declaration that differs, naming the other one and the
  first position that differs.
- This rule is about two declarations agreeing with each other, which the linker cannot see; the
  header check is what says either is right.

### A position in an array

C often wants the address of an element: `recv(fd, buf + filled, room)`. In a `declare c` call,
`xs.subarray(begin, end)` of a number array passed for a `T[]` or `readonly T[]` parameter
passes the address of element `begin`, clamped as JavaScript's `subarray` clamps, with no object
made and nothing copied. Lending follows the whole array's rule.

```ts
declare c("c") function recv(fd: i32, buf: u8[], n: usize, flags: i32): isize;

// SAFETY: `data` has `end` bytes; recv writes at most `end - filled` of them.
const got = unsafe { recv(fd, data.subarray(filled, end), (end - filled) as usize, 0) };
```

An unsafe `addressOf(xs, i): Ptr<T>` is deliberately absent: it would hand Velt code a raw
address into an array that a later `push` may move.

### Elements of any type: `lendArray`

A C function has no type parameters, so a library that is generic over the elements, as one that
fills a graphics card's buffers is, can't declare `const Body *` for a struct only its caller
knows. For a C function that takes a `void *` it lends the array's own memory:

```ts
declare c("webgpu") function wgpuQueueWriteBuffer(
  queue: Ptr<Queue>, buffer: Ptr<GpuBuffer>, offset: u64, data: Ptr<void>, size: usize): void;

function write<T>(queue: Ptr<Queue>, buffer: Ptr<GpuBuffer>, xs: readonly T[]): void {
  // SAFETY: the queue copies the bytes before it returns.
  unsafe {
    lendArrayReadonly(xs, (at, bytes) => wgpuQueueWriteBuffer(queue, buffer, 0, at, bytes));
  }
}
```

- `lendArrayReadonly(xs, use)` and `lendArray(xs, use)` (velt/ffi, `std/ffi/lend.velt`, both unsafe)
  call `use` with the address of the first element and the number of bytes, and give what it
  returns. Nothing is copied. The array is held until `use` returned, whatever `use` drops (the
  functions are never inlined, so the optimizer sees a call that uses it); that
  `use` doesn't change it and that C doesn't keep the address is the caller's promise. An empty array
  gives an address that isn't `NULL`, and 0 bytes.
- `lendArray` is for memory C writes: it takes no `readonly` array, and a view (an `any` converted to
  `T[]`) gives the elements back to the array behind it, also when `use` throws. An array frozen while the program runs
  (`Object.freeze`) is written without an error.
- `T` is a number type or a `struct`, plain or `declare c`, whose fields are numbers or such structs. A
  plain struct lies in memory as the same struct of C: its fields in their order, each at a multiple
  of its alignment, and any bytes are a value of it. The bytes between fields go
  along and may be anything, which matters to code that hashes or sends them. Any other `T` is an error where the generic
  function is called with it (velt_sema `c_memory.rs`): C could write bytes that are no `bool`,
  pointer or string.

### C structs

```ts
declare c struct CGPoint { x: f64; y: f64; }
declare c struct CGSize { width: f64; height: f64; }
declare c struct CGRect { origin: CGPoint; size: CGSize; }
```

- A C struct has fields only: no methods, constructor, type parameters, defaults, optional,
  private or static fields, `implements`, and at least one field. Fields are integers, `f32`,
  `f64`, `bool`, C pointers (`Ptr<T>`, `Ptr<T> | null`: one word each, NULL as `null`; `Ptr<T> |
  undefined` is the same word, NULL as `undefined`, as in signatures) and other C structs; a struct cannot hold itself by value (a `Ptr<S> | null` field points at one). A
  Velt enum, a `declare c type` by value and `Ptr<T> | null | undefined` (two words) are refused
  with what to declare instead.
- In Velt it is a value: Copy, built from a literal of its type, with read-only fields (a
  changed copy is `{ ...v, x: … }`). Lowering never counts or boxes it, so it stays inline, in
  declaration order at natural alignment, which is C's layout for these fields on 64-bit
  targets. Lowering checks this for every C struct, from the fields' C types apart from the
  aggregate (`lower/c_layout.rs`, an `ICE:` otherwise).
- **`Ptr.read<S>(p, index)` and `Ptr.write<S>(p, index, s)`** (unsafe) move the `S` at element
  `index` of `p` to and from C memory, `index` times `S`'s size past its address. `S` is a
  number, `bool`, a pointer or a C struct; `void` and a `declare c type` have no bytes Velt
  knows and are refused, at the call or where a type parameter is instantiated. A read checks
  every pointer in the value declared non-null, in nested structs too: one C left NULL stops the
  program, naming the field (`inner.data`). A struct without such a field pays nothing. A `bool`
  read is its byte's truth to C, 0 or not, so a byte holding 2 is `true` (and `=== true`).
- On wasm32 C's pointers, `size_t` and `ssize_t` are 4 bytes and Velt's 8, so `Ptr.read` and
  `Ptr.write` of a type holding one are compile errors naming the target; a struct of other
  fields is C's layout there too. By value, such a struct crosses converted (below).
- **By value**: a C struct is a parameter or result of a `declare c` function, passed as the
  target's C calling convention classifies it (`crates/velt_vir/src/c_struct_abi/`, one module
  per convention, one table both backends follow through `vir::ExternFn::c_abi`):
  - **x86-64 System V** (Linux, macOS): a struct of 16 bytes or less crosses in registers, each
    eightbyte in an integer register or, if only floats are in it, a vector one, and takes them
    all or none: when too few remain it goes on the stack whole. A larger struct goes on the
    stack (a copy the callee owns, `byval`), and a larger result comes back through a slot the
    caller passes first (`sret`).
  - **Win64** (x86-64 Windows): a struct of 1, 2, 4 or 8 bytes crosses as an integer in its
    argument's register or slot, floats too; any other is passed by reference, the address of a
    copy the caller makes. A result of those sizes comes back in RAX, any other through `sret`.
  - **AAPCS64** (arm64 Linux and Windows, and Apple's variant): an HFA (one to four fields, all `f32` or all
    `f64`) crosses in that many vector registers, any other struct of 16 bytes or less in one or
    two integer registers, all or none; a struct that doesn't fit goes on the stack and uses up
    its class's registers, so the arguments of that class after it go there too (lowering passes
    zeros in the registers left). A larger struct is passed by reference, and a larger result
    comes back through x8. Apple's variant packs stack arguments by size, so an `f32` HFA on its
    stack takes four bytes a field where Linux's slot is eight-byte aligned. Windows on arm64
    passes a non-variadic call's structs as Linux does (clang's IR for both is the same); its
    differences are in variadic calls.
  - **wasm32** (`wasm32-wasip1`, `wasm32-unknown-unknown`; clang's basic C ABI there): a struct
    of one scalar field (through nested structs of one field), as big as the struct, crosses as
    that scalar; any other is passed as the address of a copy in the caller's frame (`byval`)
    and returned through `sret`. A struct holding a pointer, `usize` or `isize`, which Velt
    holds in 8 bytes there and C in 4, crosses as its twin in C's layout, built field by field
    (`lower/c_struct_wasm.rs`): narrowed to 32 bits on the way to C, widened on the way back. A
    `usize` or `isize` keeps its low 32 bits, as a `size_t` argument does; a pointer has no more.
    A `Ref<S>` of one passes the address of such a twin. An `Out<S>` or an array of one, which C
    writes in place, is an error on wasm32.

  A struct result arriving from C has its non-null pointer fields checked as `Ptr.read` does.
  A variadic function's structs, fixed ones and in `...`, cross as "Variadic functions" says, and
  an `@export` function's as "Exported functions" says.
  tests/c_struct_by_value.rs is the differential test: generated C functions over 32 struct
  shapes and the cases where registers run out, called from debug (Cranelift) and
  release (LLVM) builds, every field compared in both directions, on the host or, with
  `VELT_ABI_TARGET`, for another target under an emulator (scripts/abi-cross.sh runs arm64 Linux
  under qemu). On wasm32 the same shapes are called from a module of a copy of std (only std
  calls C there), with the C compiled for the target by zig and linked into the module, under
  wasmtime (`wasm32-wasip1`), debug and release (`wasm32-unknown-unknown`'s JS host calls no C
  function that takes a struct). CI runs it on x86-64 Linux (the c-headers job, wasm32 too) and arm64 Linux and
  Windows (c-struct-abi) for every pull request that touches it, and on macOS and x86-64 Windows
  nightly; the c-headers job also compares every C function's signature in Velt's LLVM IR with
  clang's for Win64, Apple's arm64, arm64 Linux and arm64 Windows.
- It has no identity, so every comparison compares its content, with the numbers in it compared
  as the operation compares numbers: `===`, `==` and `indexOf` by IEEE, `Object.is` by
  SameValue, `Map` and `Set` keys and `includes` by SameValueZero.
- `Ptr<S>` is a C pointer to it. A C struct is not raw API: a package's users can import it.

### Constants from headers

`declare c const NAME: T;` declares a constant whose value the headers give per target. `T` is an
integer, `f32`, `f64`, `bool`, `Ptr<U>` or `Ptr<U> | null`.

- It has no library in its syntax: the package's libraries that list `headers` are read in turn,
  and two that give different values are an error.
- clang evaluates what C can: an object-like macro, an enumerator, a `static const`. A
  function-like macro or a name the headers lack is "not defined"; a variable or a string "has no
  value a program can use".
- For integers the value decides: any integer type that holds it fits (a flag `#define`d as
  `int` can be a `u32`). A float type takes its C type's, `bool` `_Bool`, a `Ptr` a pointer
  (NULL only if `| null`).
- A function pointer constant is declared `Ptr<void>` (`SQLITE_TRANSIENT`) or `CFunction<F>`.
- Reading one needs no `unsafe`: the value is what the headers say. On a target without C
  headers (WebAssembly) a reachable read is an error.

### Function pointers: `CFunction<F>`

A C function pointer of signature `F` (#2187 step 5), a function type whose parameters and
result cross by value (numbers, `bool`, `Ptr<T>`, `Ptr<T> | null`, other `CFunction`s, `void` as
the result):

```ts
type Compare = (a: Ptr<void>, b: Ptr<void>) => i32;
declare c("c") function qsort(base: Ptr<void>, n: usize, size: usize, cmp: CFunction<Compare>): void;

function byValue(a: Ptr<void>, b: Ptr<void>): i32 { … }

unsafe { qsort(p, n, 4, byValue); }                   // a top-level function
unsafe { qsort(p, n, 4, (a, b) => byValue(b, a)); }   // an arrow that captures nothing
```

- **The type** is `hir::TyKind::Ptr` of the function type `F` (`std/ffi/c_function.velt` gives
  the name through its hook, `ffi_c_function_type`, as `Ptr`'s does): one word, `CFunction<F> |
  null` the same word with 0 as `null`, Copy, compared by address, printed as a pointer. Every
  rule keyed on "a C pointer" holds for it: a C struct's field, `Out<CFunction<F> | null>` (`T
  (**)(…)`), a `declare c` parameter or result, a `declare c const`. `F` with a rest parameter,
  or a part that can't cross, is an error where it is written; what `F` says it throws is
  ignored (a C call throws nothing).
- **Making one**: a top-level function, a static method, or an arrow function that captures
  nothing, where a `CFunction<F>` is expected (an argument, a typed `const`, a struct field, a
  return, each branch of a conditional `c ? f : g`), as Swift
  converts a function or closure without captures to `@convention(c)`. Its parameters are `F`'s
  (an arrow may leave out trailing ones, as in TypeScript: C passes them, the C function ignores
  them), of the same types, and its result is `F`'s. A closure that captures, an instance
  method, a generic, async or nested function, a generator and a function value held in a variable are
  errors naming why (sema `body/expr/c_function.rs`, `Intrinsic::CFunctionOf`). Making one is
  safe: it costs nothing and runs nothing.
- **What C calls** is a C function the compiler builds for each function and `F`
  (`velt_vir/src/lower/c_thunk.rs`, `Work::CThunk`): internal linkage, `F`'s C signature, the
  checks of an `@export`'s C function (a `Ptr<T>` parameter C passes NULL for stops the program,
  naming the function; `usize`/`isize` are 32-bit words on wasm32), and the executor's hold
  around the call (`schedExportEnter`/`Exit`). C may call it on any thread, so module state is
  not reachable from the function, by the walk that refuses it in an export
  (`module_state_reach.rs`).
- **Errors and panics never unwind through C.** An error thrown out of the function is reported
  as uncaught (the text, location and exit code 1 of a top-level `throw`) and the process ends:
  C has no exceptions, and a made-up result would let C carry on wrongly. Output printed before
  is kept, as Node keeps it: in a program that makes one (`hir::Program::c_callbacks`), a
  package's C call first publishes the calling thread's output (`velt_vir` `lower/c_call.rs`), so
  a C thread that ends the process while the caller waits in C (`pthread_join`) flushes it too
  (golden `lang/c_functions/thread_throw`). On a C library's thread the report first waits, up
  to 200 ms, for the program's threads' output: every thread's next line then goes out with all
  its buffer holds (stdout.velt `awaitOutput`, `Construct::CFunction`). When none prints in time
  (it computes, or waits in C), the exiting thread takes the threads' buffers and writes them
  itself, after the shared one: stdout_threads.velt lists them in a program that hands C Velt
  code (`trackThreads` at its start), each slot owned by its thread or taken by the exit (a CAS),
  so no line is written twice and nothing printed after the error goes out
  (tests/c_callbacks.rs). A panic ends the process
  at the C function, which is `Function::stops_unwind`, as an export is (below).
- **`CStr` parameters**: `CStr` (velt/ffi, `Ptr<CStrTarget>`) is a `const char *` C passes. A
  Velt function or closure takes a `string` where `F` has one (sema `c_param_in_velt`): the C
  function copies the bytes before the call (`cStrToString`, std/ffi/c_str.velt, under the
  executor's hold), lends the copy and drops it after, or gives it away to a function that takes
  it. C passing NULL stops the program, naming the parameter. The header check compares it with a
  `const char *` (`Shape::Text`). A queued call (below) copies its strings into its callback's
  ring on C's thread, without allocating, and the drain copies them to `string`s. A `CStr | null`
  is taken as a `string | null`, `null` for NULL (`cStrToStringOrNull`; a queued call's word is
  0). Not yet: a `CStr` result (Velt would have to keep the string alive for C), an error where it
  is written.
- **Calling one** (one C gave Velt: a result, a struct field read with `Ptr.read`, an `Out`) is
  unsafe: `unsafe { f(a, b) }` is a call through the pointer with `F`'s C signature
  (`Intrinsic::CFunctionCall`, `vir::Callee::Ptr`), its result as a `declare c` call's (a NULL
  `Ptr<T>` stops the program). One that may be `null` is narrowed first. A field holding one is
  called as a method is written (`ops.add(x, y)`).
- **The header check** compares it with the C function pointer type, through typedefs
  (`__compar_fn_t`), parameter by parameter and the result, by the table below; a variadic one
  is refused. A signature the check can't read (a block, a function returning a function
  pointer) passes. A function pointer may still be declared `Ptr<void>` where Velt never calls
  it (`SQLITE_TRANSIENT`).
- **WebAssembly**: a function pointer is a table index, and a call through one checks the
  signature (`call_indirect` traps on a mismatch). Only std calls C there (wasi-libc), so
  packages can't hand one over yet.
- It is raw native API, as `Ptr` is: only std and allowed native packages may import it.

### Native callbacks: `NativeCallback<F>`

A Velt closure C calls through a function pointer and the user data C passes back (#2187 step
5; the design comment of 2026-12-07 on #2187, accepted by the owner):

```ts
type Each = (i: i32, ctx: CallbackContext) => void;
declare c("h") function h_each(n: i32, f: CFunction<Each>, ctx: CallbackContext): void;

export function each(n: i32, each: (i: i32) => void): void {
  using cb = new NativeCallback<Each>(each);
  // SAFETY: h_each calls back during the call only.
  unsafe { h_each(n, cb.fn, cb.context); }
}
```

- **`F`** is a C function type (as `CFunction<F>`'s) with exactly one `CallbackContext`
  parameter (`void *`, velt/ffi's `Ptr<CallbackTarget>`): the user data. The closure takes `F`'s
  other parameters, of the same types, and returns its result. `cb.fn` is a `CFunction<F>`,
  `cb.context` the user data: reading them is safe (two words); handing them to C is the unsafe
  part, a `declare c` call (sema `body/expr/native_callback.rs`).
- **The context is a key**, not an address: a slot's index and generation
  (std/ffi/callback_slots.velt). Slots live in chunks that are never freed, so a call after the
  callback was disposed finds a newer generation and stops the program, naming the misuse,
  instead of reading freed memory. Every program loads velt/ffi (the executor imports it), so
  the slots reach the executor through its entries alone (`hookCall` of `sched_foreign`,
  `sched_post`, `sched_export_enter`/`exit`), never its modules, which would make a build load
  them instead of its prebuilt object; and the trampoline's hooks (`callbackEnter`, `Leave`,
  `Publish`) are checked only in a program that makes a `NativeCallback`
  (`Construct::NativeCallback`).
- **Each stop names where the callback was made** (#4633): `... (the NativeCallback made at
  path:line:col)`. Sema passes the `new` expression's location (`Intrinsic::SourceLocation`) to
  `nativeCallbackOf`, and the slot keeps its three words (a constant string owns nothing) and
  the generation it was registered with, written before the key is handed out, the generation
  first (std/ffi/callback_sites.velt). A stop reads that generation, the words and the generation
  again, and names the site only when both match its key: a stale pair called after another
  callback took the slot names none, never the new callback's. The stops are cold functions
  never inlined, so a call's way in runs the same code as without them. Making a callback pays
  three stores for a static site (an inline one's third word, flagged in the generation, a fourth).
- **Output before C**: a program that makes one publishes the calling thread's output before
  each of a package's C calls, as for `CFunction<F>` above (`hir::Program::c_callbacks`), so a
  closure on C's thread that ends the process keeps what was printed before (golden
  `lang/c_callbacks/thread_throw`).
- **The closure owns its captures**: `new NativeCallback<F>(closure)` becomes a call of std's
  `nativeCallbackOf<F, C>`, which moves the closure into the slot with a channel send's transfer
  (`slotPut`). Calls of one callback run one at a time under the slot's lock; a callback called
  again on the thread that runs it (its closure called C, which called it) stops the program.
  Disposing it (`using`, `[Symbol.dispose]()`, or its last reference going) makes its key
  stale, waits for calls of C's threads in flight, frees its ring and drops the closure.
- **Where it runs** (`callbackEnter`): on a thread of the program (an executor worker or the
  program's thread, which call C only inside a task's poll) at once, nested in the C call. From
  a thread C started: a `void` `F` is queued into the callback's ring (atomics only, bounded by
  `capacity`, default 1024; its `CStr` arguments are copied into the ring's bytes, `bytes`,
  default 64 KiB, which calls take in order with their entry in one compare-and-swap; a full ring
  or too few bytes drops the call, counted in `cb.dropped`) and a drain task
  posted to the executor (`sched_foreign.velt` `post`, one small allocation per batch) runs the
  queued calls in order; a result-returning `F` stops the program, naming `thread: "any"`. With
  `{ thread: "any" }` the closure runs on C's thread at once, under `@export`'s rules: written at
  the construction (an arrow or a top-level function), reaching no module state
  (`module_state_reach.rs`), its async work handed to worker 0. A real-time thread uses `"any"`.
- **Module state** is used by a closure that runs at once as by any function its task calls (under
  the task's module lock), and by a queued one as by a task. A read of module state shares or
  copies what it takes, so a callback that replaces or grows module state during a C call frees
  nothing its caller holds (tests/c_callbacks.rs). Nothing else changes for C calls: a program
  without callbacks compiles as before.
- **What the compiler builds** (velt_vir `lower/c_callback.rs`), per closure type and context
  position: a trampoline with `F`'s C signature (`Work::CTrampoline`, `stops_unwind`), which
  calls `callbackEnter` with the key and then the closure at the slot (or fills a queued call's
  words, its strings copied to `callbackBytes`, and calls `callbackPublish`); and the drain's entry (`Work::CDrain`), which calls the
  closure with a queued call's words. An error thrown out of the closure is reported as uncaught
  and ends the process, a panic ends it without unwinding into C, as for `CFunction`.
- **Keep-alive**, as a ref'd handle in Node (`uv_async_t`): an undisposed callback whose calls
  may be queued (a `void` `F`, not `thread: "any"`) keeps the process running, so a task waiting
  on a channel or promise its closure settles gets C's calls (tests/c_callbacks.rs). Disposing it
  (`using`, `[Symbol.dispose]()`, its last reference going) lets the program end; one kept in
  module state and never disposed keeps it running, as an unclosed server does in Node. A
  synchronous `main` that makes one runs on the executor, whose end runs the drains posted
  meanwhile, as an async `main`'s does. A `thread: "any"` callback keeps nothing alive: its
  calls run on C's thread.
- `NativeCallback` and `CallbackContext` are raw native API, as `Ptr` is.

### Native objects: `NativeHandle<T>`

```ts
const db = new NativeHandle<sqlite3>(raw, (p) => {
  // SAFETY: `raw` came from `sqlite3_open_v2`; the handle runs its release once.
  unsafe { sqlite3_close_v2(p) };
});
// SAFETY: `db` is an open connection while the handle holds it.
unsafe { sqlite3_exec(db, sql, null, null, null) };
db.dispose();
```

A class that holds a bare `Ptr` and frees it in `[Symbol.dispose]()` can free the object under
a call still using it (a callback that disposes during the call, an async call on a pool
thread). `NativeHandle<T>` (velt/ffi, after .NET's `SafeHandle`) holds the pointer and its
release, and counts the calls in flight:

- `new NativeHandle(ptr, release)` takes ownership; `release` runs **exactly once**, on the
  thread of the last call in flight, so it reaches no module state.
- **Passed where a C function takes `Ptr<T>`** (or `Ptr<T> | null`), the call enters the handle
  once every argument is evaluated and leaves it after C returns (and after `errno` is read);
  `handle.use(p => …)` (unsafe) lends the raw pointer to a closure the same way.
- `dispose()` closes it: the release runs at once when no call is in flight, else at the end of
  the last one. The handle's last reference going disposes it too. `dispose()` is the way to
  close a handle that is still shared: its drop hook, `[Symbol.dispose]()`, runs when the last
  reference goes, and a call of it on one of several references (or on `this`) closes nothing.
- An object of a class extending `NativeHandle<T>` passes for `Ptr<T>` as the handle it is; a
  call through a `CFunction` doesn't take a handle (a type error saying so).
- **An async C function** takes one too (#4977), for a parameter written `Ptr<T>` or `Ptr<T> |
  null` (not through an alias: a type error saying so). Its call runs on the library's pool after
  the statement, so the call enters the handle in the caller's statement (a closed one throws
  `HandleClosed` there, before anything is queued). The pool's closure leaves it right after C
  returns (or when it is dropped unrun: a queued call whose task was cancelled), and the waiting
  call holds it a second time until its `await` is over, so a `dispose()` meanwhile releases the
  object on the caller's thread, before it goes on: the release may reach module state, as it
  may for a synchronous call. When the caller went away first (a task cancelled mid-call, as
  `catchPanic` cancels a panicking body's other promises), the closure's leave is the last; on a
  pool thread it is posted to the executor (`sched_post`), which runs the release once, after C
  returned. This is how a binding gives an async call's result an owner:
  C writes the result into an object the binding allocated and holds in a handle, whose release
  frees what C wrote, so a result nobody awaits any more is freed too.
- Entering a closed handle throws **`HandleClosed`**, a catchable error that the call may throw
  (a call given several handles leaves those it entered first), never a use of the freed object.
- **How it compiles**: sema lets the argument stay a `NativeHandle<T>` where it would otherwise
  be a type error (`body/expr/native_handle_args.rs`), and lowering enters and leaves its block
  (`lower/c_handles.rs`, std/ffi/native_handle.velt: a state word with the count and the
  closed, released and owned flags, the pointer and the release). A program that passes no
  handle compiles as before. An async C function with a pointer parameter has a second wrapper
  (`collect/c_async.rs`, a name no source can spell) whose pointer parameters are velt/ffi's
  `HeldPtr<T>` (std/ffi/held_ptr.velt); a call given a handle calls it, each pointer argument
  held (`heldHandle`, `heldPtr`), and its closure passes `held.ptr` and returns
  `held.done(<the call>)`; the wrapper is `async` and returns `<kept>.done(await <the pool's
  call>)`, `<kept>` being `held.kept()`, the waiting call's own hold
  (native_handle.velt `handleEnterAgain`, `handleLeaveAway`). A call given no handle calls the
  first wrapper, unchanged.

### Async calls: `declare c async`

```ts
declare c("llama") async function llama_decode(ctx: Ptr<llama_context>, batch: Ptr<llama_batch>): i32;

// SAFETY: the context and batch outlive the call: this binding awaits it before freeing either.
const status = await unsafe { llama_decode(this.#ctx, batch) };
```

A C function that blocks (hundreds of milliseconds of inference, a database's synchronous API)
is declared `async`: it declares what C returns, and its calls return a promise of it, run on a
thread of the library's own pool so the executor's threads never wait. Calls stay `unsafe`.

- **What crosses** is what can be moved into a call that outlives the caller's statement:
  numbers, `bool`, `Ptr<T>` (and `| null`), C structs by value and `CString`. What is borrowed
  for a synchronous call is an error naming the parameter: `StrBytes` (`an async call takes a
  CString`), arrays, `Out`, `Ref`, and C's `...`. So is `errno: true` (the pool thread's `errno`
  is gone when the promise settles: the call returns its error). A `CString` is moved in, or
  copied where the caller uses it again; the call drops it on the pool's thread when C is done.
- **One pool per library** (std/ffi/native_pool.velt), apart from the executor's blocking pool,
  so a library's long calls never hold up file I/O. Its most threads, the first that is set:
  `VELT_NATIVE_THREADS_<LIB>` at run time (the library's name in capitals, other characters
  `_`; 0 or not a number counts as unset), the root's `nativeThreads: { lib: n }`, the
  package's `native.c.lib.threads`, else the cores this process may use. The manifests' numbers
  (1 to 4096) are a constant of the build: sema passes `nativeThreads("lib")` (an intrinsic) to
  `nativeCall`, and lowering folds it from the package graph (`vpm::PackageGraph::
  native_threads`); packages that give one library different sizes need the root's to decide,
  since the pool is one per library name. Threads start on demand and end after 10 s idle; calls past the limit
  wait in order, and no thread starts past it.
- **Like a request of Node's thread pool**: a queued or running call keeps the process alive,
  and a started call runs to its end when nothing awaits it any more (a `Promise.race` loser, a
  `timeout`), its result dropped. A call whose task the runtime drops while it waits in the queue
  leaves the queue unrun, dropping what it holds.
- **How it compiles**: sema writes the declaration as two (`collect/c_async.rs`): the C import,
  synchronous, under a name no source can spell, and `unsafe function f(a: A): Promise<R> {
  return nativeCall("lib", () => <import>(a)); }`, where `nativeCall` (std/ffi/native_call.velt)
  queues the closure on the pool and returns the promise its result settles; the parser imports
  it into a module that declares an async C function. Nothing else changes for a program without
  one.
- **The pool or a completion**: a C function that blocks until its result is ready (it computes,
  or waits in a synchronous API) is declared `async` and returns its result, and the pool gives
  it a thread; a function that only starts work, which native code already finishes on threads
  or an event loop of its own (a database driver's, a GPU's queue), takes a completion instead.
  Wrapping a blocking function in a thread per call to complete it costs a thread start per
  call and buys nothing the pool does not do (examples/apps/markdown's rows: 53,837 instructions
  a one-line render on a thread per call, 16,907 on the pool).

### Completions: `Completion<R>` and velt.h

```ts
declare c("pg") async function pg_query(conn: Ptr<pg_conn>, sql: CString, done: Completion<PgRows>): void;

// SAFETY: `conn` outlives the call: the binding closes it only after every query settled.
const rows = await unsafe { pg_query(this.#conn, new CString(sql)) };
```

A non-blocking C function takes a completion as its last parameter and returns at once; native
code completes the call later, from any thread, through the toolchain's `velt.h`
(std/ffi/include/velt.h): `velt_complete(done, &result)`, `velt_fail(done, code, message, len)`
(the promise rejects with an `IoError`), `velt_cancelled(done)` and `velt_alloc(done, size,
align)`. Velt calls it without the completion: `pg_query(conn, sql)` is a `Promise<PgRows>`
that rejects with an `IoError`. Calls are `unsafe`.

- **What `R` is**: what a C function returns (a number, `bool`, `Ptr<T>`, a C struct), `void`,
  or an owned `u8[]` or `string`, written so: native code fills a `VeltBytes { data, len, cap }`
  whose block came from `velt_alloc(done, cap, 1)`; the bytes are copied into the result once
  (a string's checked as UTF-8: invalid text rejects the promise with `EILSEQ`) and the block
  freed. The declaration returns `void`, and a `Completion<R>` anywhere but the last parameter
  of an async C function is an error, as is an `R` that can't cross or `string` written through
  an alias.
- **Exactly once**: a second `velt_complete` or `velt_fail` stops the program naming the C
  function (``velt_complete: the completion of `pg_query` was completed already``), never a write
  into a call that is over. A completion is a block that is never freed: one whose call is over
  goes back to a free list, reused after 64 others with its generation counted up. The pointer C
  holds names the generation modulo 2^19: its low 3 bits pick one of eight words of the block
  that hold the table's address, and 16 bits above its 48-bit address hold the rest (velt.h masks
  them off). So a completion completed again after its block was reused still names its call
  until the block was reused 2^19 times: at least 65 * 2^19 (34 million) later calls; on a 32-bit
  target, which has no bits above the address, 8 * 65. Past that bound a second completion
  completes another call of the program.
- **What the call holds** (its arguments, a `CString`) is kept until C completes it, whatever
  happens to the waiting task; a pending completion keeps the process alive, as a call on the
  library's pool does. A task that goes away first (cancelled: an HTTP request whose client
  left) leaves the call: `velt_cancelled` then says so, and the result that comes later is
  dropped (an owned block freed). A `Promise.race` loser still runs, as any started promise does.
  The last completion may let the program end at once, so native code written in Velt (a
  function on C's thread, as the goldens' `_native.velt` is) frees its blocks before it
  completes: one freed afterwards is freed after the leak check's count (`check: no leaks`).
- **velt.h's functions are inline**, calls through a table the completion points at (as JNI's
  `env` or N-API's): a library linked as a DLL (every Windows build) or loaded by `velt dev`
  reaches them as a static one does, with no symbol to resolve. The table is versioned: its first
  word is the program's `VELT_H_VERSION`, entries are only ever appended, and a function a later
  version adds checks the version before calling its entry, so a library built against an older
  velt.h works with any later Velt. The table's functions are
  `@export`ed Velt functions in std (std/ffi/velt_h.velt, under velt.h's names, which only std
  may export) and the completions' blocks are std's (std/ffi/completion_table.velt): no runtime
  code. `<velt.h>` is on the include path of a package's C sources (their build's key covers it)
  and of the header check, which compares a `Completion<R>` parameter with `VeltCompletion *`.
- **How it compiles**: sema writes the declaration as two, as for a pool call
  (`collect/c_async.rs`): the C import, synchronous, under a hidden name, and `unsafe function
  f(a: A): CompletionPromise<R> { return nativeComplete<R>("f", <owned>, (done: Completion<R>) =>
  <import>(a, done)); }`; std's `nativeComplete` (std/ffi/native_complete.velt) makes the
  completion, calls C on the calling thread, keeps the closure until C completes, and waits on a
  `HandOff` that the completion's `wake` gives. The parser imports both names into a module that
  declares such a function. Nothing changes for a program without one.

### Exported functions: `@export("c_name")`

A top-level Velt function that C calls by name or through its address (the Velt scheduler's
worker threads start on one):

```ts
import * as ffi from "velt/ffi";

@ffi.export("tiny_on_row")
function onRow(n: i32, row: Ptr<u8> | null): i32 { … }
```

- **The decorator** is velt/ffi's (`std/ffi/export.velt`), found by its hook role
  (`decorator_export`), not by name. `export` is a keyword, so a module writes `@ffi.export(…)`
  through a namespace import or renames it (`import { export as cExport } from "velt/ffi"`).
- **Who may use it**: it is raw native API. An export defines a C symbol, so it could replace a C
  library function for the whole program (an exported `getaddrinfo` takes over name lookups), so
  only std and allowed native packages may import it.
- **What may be exported**: a top-level function with a body that is not generic, async, a
  generator, a method or nested. Its parameters and result are what a `declare c` function
  passes by value: integers, `f32`, `f64`, `bool`, `Ptr<T>`, `Ptr<T> | null`, a `declare c
  struct`, and `void` as the result. It throws nothing: C has no exceptions.
- **No module state**: C may call it on a thread Velt did not start, which has no task to give
  the module lock back at the end of a step. So module state (module-level `let`s and kept
  constants) is not reachable from an export, directly or through what it calls; the decorator
  reports the path. One exported with `{ thread: "first" }` may use it: C calls it on the program's first
  thread alone, and a call on another thread stops the program with a message that names the
  function, as does one before a [library](library.md)'s start or after its end.
- **The name** is a C identifier of at most 255 bytes, given to one function of the program; it
  cannot start with `velt_` (the runtime's) or `rust_`, be reserved by C (`__…`, `_` and a
  capital), be `main`, a C keyword or one of the C library's common functions and objects, or
  collide with a `declare c` function of the program.
- **It compiles to** a function with the unmangled symbol and the target's C calling convention,
  which calls the Velt function, which stays an ordinary function for Velt callers. A pointer is
  the same word on both sides, so nothing converts; a `Ptr<T>` parameter C passes NULL for stops
  the program, naming the export, as it would read as `null`. It is built whether or not Velt code reaches it. In LLVM its `i8`, `i16` and
  `bool` parameters carry no `signext`/`zeroext`, since AAPCS64 outside Darwin leaves their upper
  bits unspecified; the export extends them itself.
- **C structs by value** cross as a call of the export classifies them on the target
  (`crates/velt_vir/src/c_struct_abi/`), from the callee's side
  (`crates/velt_vir/src/lower/c_export_struct.rs`): a struct in registers arrives as its words
  (after the unread zeros of an AAPCS64 struct on the stack), one on the stack or by reference
  as a pointer to the caller's copy; a result goes back as its words, or is written through the
  caller's slot (`sret`). `vir::Function::c_abi` states it for the backends, as an extern's does
  (`byval`, `sret` and `{ a, b }` results in LLVM, `StructArgument`, `StructReturn` and a
  return per word in Cranelift). A struct that arrives has its non-null pointer fields checked,
  naming the parameter. tests/c_struct_export.rs is its differential test: C (zig's clang)
  calls exports taking and returning every struct shape, after the registers run out too, and
  one that calls C back with the structs it was given; on Unix, debug and release builds, and
  against clang's signatures for Win64, Apple's arm64 and arm64 Linux and Windows.
- **Panics never unwind into C**: one that reaches the export ends the process. The function is
  `vir::Function::stops_unwind`. In LLVM every call in it is an `invoke` whose landing pad
  aborts, as clang does for `noexcept` and Rust for `extern "C"` (`landingpad … cleanup` with
  the C library's `__gcc_personality_v0` on macOS, and on Linux with one the module defines,
  `velt_eh_stop_unwind`, as the musl kit has no libgcc and glibc's brings in the unwinder; a
  `cleanuppad` under
  `__C_specific_handler` on Windows); an `invoke` is never a tail call, so the frame always exists to stop at. Cranelift on
  Linux and macOS emits no unwind information for it, so the unwinder cannot pass it; Cranelift
  on Windows x64 names a language handler (`velt_eh_stop`, `crates/velt_codegen_cl/src/eh_seh.rs`)
  that ends the process when a Velt panic's search phase reaches the frame
  ([unwinding.md](unwinding.md)).
- **Async code in it**: on a thread that isn't one of the executor's workers (a C
  library's), the promises it starts, its timers and sleeps run on the executor's worker 0, handed
  over through its inbox (std/lang/hooks/sched_foreign.velt). The C function marks the call's start
  and end (`schedExportEnter`, `schedExportExit`), and such a thread's tasks wait for the
  outermost call's end, in the order they were made: the call's synchronous run comes first, as a
  JS callback's comes before its microtasks, so a rejection it handles later in that run is not
  reported meanwhile. A `spawn` there runs beside the call at once. Work handed over after `main`
  and the tasks left ended (a thread that outlives them) never runs: the process is exiting.
  The outermost call has a task id of its own (std/lang/hooks/sched_id.velt), from the counter
  tasks' ids come from, so a promise it settles for another call or a task is transferred as one
  settled by another task is, and the debug cell check sees its uses (#2907).
- **Its address**: `exportedAddress(f)` (std only, unsafe) is the C function's address as a
  `usize`, for C APIs that take a function pointer (`pthread_create`, `qsort`); its
  argument must name an `@export` function.
- **Linking**: a package's C `sources` call an export by name. Release builds link the static
  archive; debug builds link the shared library, which finds the symbol in the executable when
  it loads (macOS links the library with `-undefined dynamic_lookup`). On macOS a release
  program keeps every export of its packages, called or not (`@llvm.used`: Apple's linker, which
  strips what nothing calls, doesn't look at what a shared library calls), so a `system` library
  and one the program loads with `dlopen` find it (tests/c_export_loaded.rs). On Linux a release
  link keeps an export that a shared library of the link calls and strips any other; a library
  loaded later doesn't find the executable's functions there.
- **WebAssembly**: a module for a browser (`wasm32-unknown-unknown`, with `--threads` or without) keeps the
  program's exports as its own (LLVM's `wasm-export-name`), called or not. JavaScript calls one with
  numbers, an `i64` as a `BigInt` and for a `bool` anything but 0 as true, once `main` ran: what modules made stays after `main`'s end. Several
  threads of a page call in as [wasm-threads.md](wasm-threads.md) "A page with workers of its own" says.
  One that takes or gives a C struct, or is named `memory` as the module's memory is, is an error; so is
  any for WASI, whose modules have no C callers to link with.

### Buffers C keeps: `PinnedBuffer<T>` and leases

```ts
declare c("llama") function llama_decode_into(
  ctx: Ptr<llama_context>, batch: Ptr<llama_batch>, logits: Lease<f32>): i32;

const logits = new PinnedBuffer<f32>(vocab);
// SAFETY: llama writes `logits` only during this call.
unsafe { llama_decode_into(ctx, batch, logits.lend()) };
const top = argmax(logits.view);
```

A `PinnedBuffer<T>` (velt/ffi, `std/ffi/pinned_buffer.velt`) is `length` elements of `T` (a
number type, `bool` or a C struct) in a block outside the counted heap (`rawAlloc`), which never
moves or grows and starts zeroed. Its header holds two atomic counts (`pinned_block.velt`): the
block's holders (the buffer, each `PinnedView` and each owned lease), the last of which frees it,
and the leases out; and the block's home thread. A buffer or view is an ordinary object a task
may move to another thread while the block stays shared, so Velt code touching the elements on
another thread than the home stops the program, unless the buffer is the block's only holder
with no lease out (it moved there alone), and then that thread becomes the home. A view a caught
panic unwound past is dropped by the frame's cleanup pad ([unwinding](unwinding.md)). A view keeps
the elements alive after its buffer is disposed. Velt reads and writes the elements through `view` (`view[i]`,
`view[i] = x`, `fill`, `toArray`, `for...of`); C gets their address only through a lease:

| Lease | Made by | C type | Checked |
|---|---|---|---|
| `Lease<T>` for a call | `buf.lend()` (unsafe) | `T *` | compile time: a mutable borrow of `buf` |
| `ReadonlyLease<T>` for a call | `buf.lendReadonly()` (unsafe) | `const T *` (a `T *` without `const` too) | compile time: a shared borrow of `buf` |
| owned | `lendOwned(buf)` (unsafe), kept in a field | `owned.lease` is a `Lease<T>` | compile time (the buffer moves into it) and run time (the leases out) |

`Lease<T>` and `ReadonlyLease<T>` are `@repr("transparent")` structs of the elements' `Ptr<T>`,
so a lease crosses as the pointer and costs nothing; the header check takes a `Lease<T>` only
for a non-const `T *` (`C only reads the elements: declare it ReadonlyLease<T>`).

The borrows are sema's `ownership/leases.rs`, after every body is checked:

- A lease passed straight to a call borrows the buffer for that call; one bound to a `const`
  until the variable's last use, or to the end of a loop the variable is declared outside of and
  used in. A use of the buffer meanwhile is an error (`` `logits` is lent to native code until
  `lease` ends; it can't be read here ``), and so is a use of what holds it (`this` of
  `this.#logits`, which a method could read the buffer through); a shared borrow allows other
  `lendReadonly()`s.
- A lease from `lend()` (or an owned lease's `lease`) lives only for calls: it may be passed to
  C functions, and to Velt functions that are neither async nor generators whose parameter is a
  `Lease<T>` or `ReadonlyLease<T>` (their bodies are checked the same way, and they return before
  the call does), and bound to a `const`; that variable, or a parameter of a lease type, may only
  be passed on the same way. A generic parameter, a function value's or a dynamically dispatched
  method's can't take one, and returning, storing or capturing one is an error. A lease of a
  temporary buffer (`make().lend()`) may be passed to a call but not bound, since the buffer is
  dropped at the end of the statement.
- An owned lease's `lease` bound to a `const` borrows the owned lease as `lendReadonly()` does
  the buffer: `end()` or any other use of it while the variable lives is an error.
- `lendOwned(buf)` takes the buffer: a use of `buf` (or a part of it) after it, until `buf` is
  assigned again, is an error. At run time the buffer is empty (a use through another reference
  stops the program) and a view made before stops the program when touched while the lease is
  out; `end()` gives the buffer back, and `end()` twice or `lease` after `end()` stops the
  program. An owned lease dropped without `end()` lets go of the elements.

A lease passed to a `declare c async` function is **moved into the call**. The function sema
writes for it (`collect/c_async.rs`) binds each parameter whose type is written as a row of
`velt_syntax::CALL_HOLDS` to a hold first (`const held = __holdLease(p)`, std's
`held_lease.velt`), and the closure that runs on the library's pool passes `held.lease`: the
closure owns the hold, so the block counts as lent (and stays) until the closure is dropped, on
the pool's thread after C returns, or unrun when the task leaves the queue, whatever happened
to the task. Meanwhile `view` and another `lend()` stop the program, and `await buf.returned()`
waits: the last lease back takes the block's list of waiters under its lock and gives each its
`HandOff`. A hold checks the block's header for its magic word before it counts. The borrow the
checker sees ends with the call, as for any call. A non-blocking function (a `Completion<R>`,
below) holds its leases the same way: its closure, which `nativeComplete` keeps until C completed
the call and the waiting call left, owns the holds, so the buffer stays lent while C may write it
and is given back before the caller goes on.

Places are read as written (a variable and its fields), so a second name for the buffer is not
followed: the run-time checks and the `SAFETY` comment of the `unsafe` block that lends cover
those. `lendOwned` of a second name while a `lend()` lease of the same buffer lives is
undefined: such leases cost nothing at run time, so nothing counts them, and the owned lease's
`end()` may let the block go while the first lease is still passed to C. The pass runs only when the program has loaded `PinnedBuffer`, and looks at a function's
calls once before walking it.

### Checking declarations against C headers

Every declaration of a library that has headers is checked against them, so a wrong `int` for
`size_t` is a build error, not memory corruption.

```ts
native: {
  c: {
    c: { headers: ["<string.h>"] },
    sqlite3: { sources: ["native/sqlite3.c"], headers: ["native/sqlite3.h"] },
  },
  targets: ["x86_64-unknown-linux-gnu", "aarch64-apple-darwin"],
}
```

- **The parser** is clang from the pinned zig (`crates/velt_toolchain/src/zig.rs`, version
  0.17.1, downloaded with its checksum into `$VELT_HOME/cache/zig/` on first use, or `$VELT_ZIG`).
  `zig cc -###` gives the clang command for the target, which runs with `-ast-dump=json`
  **once per target**, since types differ by target (`long` is 32 bits on Windows). `<name.h>`
  means a header of zig's set, the C library's for each target; a library's own headers ship
  with the package (`native/sqlite3.h`). Windows targets read zig's MinGW headers, which have
  MSVC's type sizes.
- **Functions** must exist in the headers with as many parameters, variadic exactly when the
  declaration is, and each parameter and the result must match after typedefs resolve:

  | Velt | Matches |
  |---|---|
  | `i8`…`u64`, `f32`, `f64` | the C type of that width and signedness; a C enum by its underlying type |
  | `bool` | `_Bool` / `bool` only |
  | `isize`, `usize` | `ssize_t`, `ptrdiff_t`, `intptr_t` / `size_t`, `uintptr_t`, which require them, so a declaration right on one target is right on all |
  | `Ptr<T>`, `Out<T>` | `T *`, `T` the C type of that name (`Out<Ptr<T> \| null>` is `T **`; `Out<S>` of a C struct is `S *`, by the definition it names) |
  | read-only arrays, `StrBytes`, `CString` | `const T *` (a non-const `T *` is accepted: many APIs omit `const`); an array of C structs `S` by the definition it names, or `void *` |
  | a read-only array of a C struct with a `bool` or a non-null pointer field | `const S *` or `const void *` only: C writing such a struct could make no Velt value, so the pointer must promise it doesn't, as `Ref<S>` |
  | written arrays, `Out<T>` | non-const `T *` only |
  | `Ref<S>` | `const S *` only, `S` by the definition it names (a non-const one C may write through is `Out<S>` or `Ptr<S>`; stricter than read-only arrays, which accept a non-const `T *` because many APIs omit `const` on buffers: a struct pointer without `const` usually means C writes it, and `Ptr<S>` stays for the APIs that only forgot it) |
  | `Ptr<void>`, `null` | `void *` or a function pointer (`null`: any pointer) |
  | `CFunction<F>` | a function pointer whose parameters and result match `F`'s by this table, not variadic (`Out<CFunction<F> \| null>`: `R (**)(…)`) |

  A function whose type has a calling convention other than the target's C one (`vectorcall`,
  `preserve_most`, `ms_abi` off Windows) is refused. An enum whose width clang's dump does not
  show cannot cross.
- **C structs** (#2187 layer 4, `crates/veltc/src/native/headers/structs.rs`): each
  `declare c struct` a library's declarations reach (a pointer's pointee, an `Out<T>`'s `T`, a
  reached struct's field) is checked with that library. The headers' struct of that name is
  found by its tag (`struct point`) or a typedef, a definition winning over a declaration, and
  its fields must be the same, in order, by C name and by type through the table above (a nested
  struct by name, a function pointer as `Ptr<void>` or `CFunction<F>`). Unions, structs only declared, `packed`,
  bit-fields, C arrays and flexible array members are refused with the header line. The layout
  is clang's own: a second clang run reads `sizeof`, `_Alignof` and `__builtin_offsetof` of each
  struct as enumerators, compared with Velt's layout, so `#pragma pack` and `aligned(…)` are
  refused, naming each offset and size that differs. A struct's fields and layout are part of the
  remembered check's key and of `c-headers.json`'s digests.
- **A mismatch is a build error** naming the declaration and the header line.
- **Remembered**: a check that passed is kept in `$VELT_HOME/cache/headers/`, keyed by zig's
  version, the target, the headers' names, the library's `defines` and `includes` and the
  declarations, with a
  digest of every file the parse read, so clang runs again only when one changes. The package's
  files among them are build-stamp inputs, so a changed header rebuilds the program.
- **Hashed once**: the digest of a header is kept in the build cache (kind `header-digest`) under the
  file's path, size, number and times, the last change of any kind among them: a check or build of a
  program with a C library reads no header that is as it was. A header changed in the last two
  seconds is read each time, and so is every one where the file system has no such time. The build
  stamp records a header by its hash alone (`c-file`) and asks for it the same way. The key of a
  package's C libraries is kept likewise, beside the built ones.
- **Installs check what was checked.** `velt native headers` checks a package on every target
  with C headers (macOS, Linux gnu and musl, Windows; x86_64 and aarch64) and writes
  `c-headers.json` at the package root: per target and library, a digest of each declaration, of
  each of the package's own headers the parse read, and of the library's `defines` (with its
  `includes`, when it has any), plus the
  values of its `declare c const`s. `velt publish` runs it for a package with `native.c`. A git
  package may commit the file; one without it is checked where it is used, as one's own is, with the pinned
  zig and the headers of the commit, and what passed is remembered. Any other fetched package's declarations must be in the record for the
  build's target, and each recorded header it ships must have its digest. Users of a published package never run clang.
- **Phones in the record.** Android's headers come with its NDK and those of iOS with Xcode, so the record
  gets a phone's entry on a machine that has them: one key more in the same file. Elsewhere an entry that
  was there is kept while all it was read with is what it was (the package's headers and their list,
  `defines`, `includes`, `platforms`, the oldest system, the modules that declare C: a digest beside the
  entry), and the command says
  which phones are missing and where to run it. A package whose check fails for a phone alone is recorded
  without it, with a warning, unless `native.targets` names that phone. A build for a phone of a
  fetched package without an entry warns that its functions were not checked; a `declare c const` has no
  value then, which is an error. Both name the package and the machine its author publishes it from.
- **Every C library a package declares functions of lists `headers` or says `unchecked: true`.**
  `velt check` and the `allowNative` error show which libraries are unchecked.
- **std** has no manifest, so `velt native headers --std` checks the std files listed in
  `crates/veltc/src/native/headers/std_check.rs` against the C library headers listed there, on
  every target; CI's `c-headers` job runs it (`crates/xtask/src/c_headers.rs`). The list only
  grows.

The record is not a signature: it catches mistakes, not a hostile package, which is what
`allowNative` is for. What stays trusted is what no header expresses (what a returned pointer
points to and how long it lives, raw reads), and it lives in the `unsafe` blocks with their
stated reasons.

### The trust boundary

- **`allowNative`.** Installing or building with a package that has native code (C libraries in
  `native.c`) is an error until the root's `package.velt` lists it. An entry
  binds to a source: a bare name allows the registry and local paths, `{ name, git }` that
  repository at any commit, `{ name, url }` archives under an https prefix
  ([manifest.md](../contracts/manifest.md)). The check runs after resolution, on the source that
  won. The root's `allowNative` is recorded in `velt.lock.json`, so a change of trust shows in
  the lockfile's diff.
- **A package declaring C functions has `native.c`** (`c: {}` when it calls only the C library);
  without it, its first declaration is an error. So its manifest says it has native code.
- **`unsafe` code** is allowed only in std and in allowed packages with native code (the program's
  own files too, when its own `package.velt` declares native code). veltc checks the loaded
  modules' ASTs (`crates/veltc/src/native/trust.rs`); sema has already required an unsafe context
  for each unsafe call, so confining the contexts confines the calls. A file under
  `node_modules`, or under a directory with its own `package.json` or `package.velt`, has no
  package's trust.
- **The raw API stays among native packages.** `Ptr`, the `export` decorator,
  `declare c type`s and unsafe functions can be imported only there: by name, re-exported, or as
  a namespace member. A safe function of an allowed package can still return a `Ptr`; the code
  receiving it cannot read through it without `unsafe`.
- **What the AST check cannot see stays out of reach another way.** Dynamic dispatch (`any`,
  `Proxy`, `Reflect`) does not reach unsafe methods; the methods the language calls implicitly
  (symbol-keyed ones, `toString`, `valueOf`, `toJSON`, `then`) cannot be unsafe; generated
  source cannot contain `unsafe` code.
- **`velt check`** ends, when it passes, with each allowed package with native code: its C
  libraries (the system library each links on the target, or the sources it builds, and whether
  its headers were checked) and each piece of its unsafe code by file and line. `--json` has the same under `native`.

### Where libraries come from

Every library is a logical name in `native.c`, with one source per target:

- **`system`**: maps build conditions (`native`, `darwin`, `linux`, `win32`, `default`) to a
  library name or, under `darwin`, `framework:Name`; the first condition the build has applies.
  The name is checked to be at most 64 bytes and never a linker flag or a file. Every build links
  the libraries the program's declarations name (`-lname`, `-framework Name`, `name.lib`), and
  `velt dev` opens them (`dlopen` with `RTLD_GLOBAL`, `LoadLibraryA`). The bundled linker's kits
  have only the platform's own libraries; another one is searched on the host, after the kit
  (`velt_link` `host_libs.rs`): in `$LIBRARY_PATH` and the distribution's directories on Linux,
  in the SDK of the Xcode command line tools on macOS. A build for another target has none.
- **`sources`**: `.c` files under `native/` with optional `defines` and `includes` (directories
  under `native/` searched for `#include <...>` after the package root, for vendored sources
  written for an include path: `-Inative/glfw/include`), and `platforms`: by build condition
  (`darwin`, `linux`, `win32`, `native`, `default`), more `sources` (Objective-C `.m` only
  under `darwin`), `defines` and `includes` the targets with it add after the library's, every
  matching entry in the order written, and the system libraries (`links`: `gdi32`,
  `framework:Cocoa`) the library needs there, which a program's link adds after it and a
  Windows DLL links itself (`CLibraryConfig::for_target`, `links_for`; GLFW's per-OS window
  code). A library may have all its C files under `platforms`: a target that none of those
  with `sources` names has none of it, and a program that declares a function of it there is
  refused by `velt check --target` and every build, which name the package, the library and the
  targets it has (`CLibraryConfig::is_built_for`). Where a library has common sources too, only the
  linker can know that a target misses some: its message then names the package whose
  `platforms` have nothing for the target. The header check reads the headers with the target's lists. Built by `velt native build`
  with the pinned `zig cc` for any target from any machine (macOS 11 on arm64 and 10.12 on
  x86_64, glibc 2.17). The build is reproducible: `-O2 -g0 -fPIC -ffunction-sections`, run in the
  package root with relative paths and `SOURCE_DATE_EPOCH=0`, and shared libraries are linked with
  `-s` (zig's parts of glibc and its runtime bring debug information with its paths; the names of
  functions that aren't exported go with it), so two builds in other directories give the same
  bytes, on any Linux machine. On Windows zig rounds `long double` constants of its C library for
  x86_64 Windows, so libraries that others compare are built on Linux. A library that has
  Objective-C sources or a `framework:` link on an Apple
  target compiles against the macOS SDK (`SDKROOT`, else `xcrun --show-sdk-path`; Cocoa's headers
  and those they include are the SDK's, which zig does not ship): its headers come before zig's,
  its version is part of the bundle's key, and without one the build says so. A source may read
  only `native/`, zig's own headers and that SDK; anything else is refused, since the package
  would not ship it. A bundle is reused while a hash of its inputs
  (zig's version, flags, target, package, the target's sources, defines, includes and links,
  and every file under `native/`) is unchanged. For packages allowed to use native code,
  a build can start compiling C sources while it checks the program. Linking or loading waits
  for the result and checks the inputs again. In `--timings`, `c sources` gives the time the
  program waited, and `beside` the duration of the longest overlapping library build.
  A package containing a Rust crate waits for the check because Cargo can run build scripts.
  A speculative `velt dev` host starts no compiler. Installation builds no libraries.
  `velt publish` builds every
  `targets` entry, and installs fetch and verify the bundles
  ([native_abi.md](../contracts/native_abi.md)); a registry package's C sources are built on the user's
  machine only for a target it has no bundle for. Building a git or url package from source
  needs `VELT_NATIVE_FROM_SOURCE=1`, which runs zig on its C sources here.
- **`crate`**: a Rust crate under `native/` (`crate: "native/md"`, its `Cargo.toml` and
  `Cargo.lock`), whose `#[no_mangle] pub extern "C"` items are the library, declared with
  `declare c` like any other: Rust is a source language, not an ABI. `velt native build` runs
  `cargo rustc --lib --release --locked --crate-type cdylib,staticlib --target <triple>` into a
  target directory beside the bundle and copies the results under the library's names
  (`crates/vpm/src/native/crate_build.rs`): the shared library records that name (soname,
  install name), and on Windows the import library is written again from the DLL's exports
  (`DATA` for a variable) with `zig dlltool`, since the one cargo wrote names cargo's DLL. The
  key adds cargo's and rustc's versions to every file under `native/`. For Linux, from Linux or
  macOS, cargo links with the pinned zig for glibc 2.17, and build scripts compile their C and
  C++ with it (`crates/vpm/src/native/crate_tools.rs`), so the library runs where one of C
  `sources` does and the other architecture builds too (its Rust standard library is a
  `rustup target add` away); zig's C++ library goes into the static library of a crate that has C++. macOS and Windows
  build on a machine of their own. No path of the machine is in the files: rustc and the C
  compiler write `native/…`, `/cargo/…` and `/rustc/<hash>/…` instead, with the author's own
  `RUSTFLAGS` kept, and a shared library has no debug information. A path a crate asks for itself
  (`env!("CARGO_MANIFEST_DIR")`) stays. The static library is one object with no name for others but
  the crate's functions and variables, those of the shared one (`keep_names`, for Linux with rustc's `rust-objcopy`,
  for macOS with `ld -r`). Its Rust standard library, and C it has compiled in, are its own, so a
  program can have the crates of several packages, whichever rustc built each. Constructors, and the lists that crates as linkme gather by
  section, are kept in it as rustc keeps them in the shared library. Such a list is found by its section's name, so in a
  release the entries of two packages' crates under one name are one list. A crate built from a path
  outside `native/` is refused, as a C include is. A release build links the crate's static
  library, which carries Rust's standard library, beside `velt_support`. Building
  a git or url package's crate runs its build scripts, so it needs `VELT_NATIVE_FROM_SOURCE=1`
  as C sources do.
- **A crate's header**: a crate that lists no `headers` is checked against one written from it.
  cbindgen, used as a library in vpm (`crates/vpm/src/native/crate_header.rs`), writes the
  crate's `extern "C"` functions, `#[no_mangle]` statics and `#[repr(C)]` types as C (`usize` as
  `size_t`; every public type with a `#[repr(..)]` in the crate's own files, even one no signature
  names, as a completion's result `Completion<MdPoint>` hides its type from cbindgen) into `target/velt-native/headers/<library>.h`, when the check needs it and a file of
  the crate changed since (a key beside it), so the check is the same as for a listed header,
  constants and structs included, and a mismatch names that file. The header is the author's,
  never shipped: those who install the package compare the record (`c-headers.json`), as for any
  header a registry archive doesn't carry. A crate may still list its own `headers` (a
  hand-written one, or cbindgen with its own configuration).
- **Libraries of one package** may call each other: `native.c` with `canvas: { crate: "native/canvas" }`
  and `draw: { sources: ["native/draw.c"], headers: [...] }`, whose C calls the crate's functions by
  name. Nothing says so in the manifest (`crates/vpm/src/native/together.rs`). The C files are
  compiled and the crates built; what a library's objects leave undefined, neither the target's C library
  nor a system library it `links` has, and another library of the package exports, is taken from that
  one, and each is linked after those it calls. (A neighbour's own `strdup` is not taken: linkers are
  asked what the system has. A `links` library that isn't on the machine, as in a build for another
  system, can't be asked. In a static program, and on Linux in a debug one too, a name is that of the first library linked
  that has it, for every library in it.) So a
  shared library names them, and finds them beside it (`$ORIGIN`, `@loader_path`; Windows: through
  their import libraries, with every DLL beside the program). A link or `velt dev` reads those names, from a
  bundle built here or a published one, and takes what the program's libraries call as well, though
  no declaration names it: static libraries each before the ones it calls, `velt dev` in the other
  order. A library of another package is never taken: the symbol stays undefined. Errors, each naming the libraries and a function: two that need each other,
  a crate that calls the package's C (crates are built first), a function that two libraries
  define and a third calls.
- **System libraries of a crate** (`#[link]`, a build script's `rustc-link-lib`: `X11`,
  `framework:Metal`) need no `links`: rustc links its shared library with them, which names them, and a release,
  which has the static one, reads them there.
- **Completing calls from Rust: `velt_native`** (`sdk/rust/velt_native`, a crate outside the
  compiler's workspace, not published): velt.h in Rust. `Completion<R>` is
  `#[repr(transparent)]` over the `VeltCompletion *`, so a crate's `extern "C" fn
  md_render(text: *const c_char, done: Completion<Text>)` is the function `declare c("md") async
  function md_render(text: CString, done: Completion<string>): void` calls, and the generated
  header writes it as `typedef VeltCompletion *Completion_Text` (cbindgen reads `velt_native`
  alone among the dependencies, and the header includes `<velt.h>` for the opaque struct).
  `complete(self, value)` takes what `R` is: a number, `bool`, raw pointer or `#[repr(C)]`
  struct (the `unsafe trait Crossing`, which a crate implements for its own structs) as it is,
  the marker `Void` for `void` (completed with `()`), and a `&[u8]` or `&str` for the markers
  `Bytes` and `Text`, copied into a
  block from `velt_alloc`. `fail(self, code, message)`, `is_cancelled` and `from_raw`/`into_raw`
  complete the set; a `Completion` is `Send`, and one dropped without completing fails the call
  with `ECANCELED` instead of keeping the program alive. `is_cancelled` is velt.h's
  `velt_cancelled` (the awaiting task went away); a promise Velt drops without awaiting it is not
  cancelled, and completing it later is harmless. Every function calls through the table
  the completion points at, as velt.h's do (`#![no_std]`, nothing linked by name). A package
  keeps a copy under `native/` (a crate's path dependencies are all there): what it ships and
  what its build's key covers.
- **A worked example: `examples/apps/markdown`** wraps pulldown-cmark, a crate from crates.io,
  as the C library `cmark`. Its crate (`native/cmark`) exports
  `cmark_to_html(text: *const u8, len: usize, options: u32, out_len: *mut usize) -> *mut u8`
  with `cmark_free`, `cmark_render(text: *const c_char, options: u32, out: *mut CmarkHtml)` with
  `cmark_html_new` and `cmark_html_free`, and the option bits as `pub const`s, which the
  generated header writes as `#define`s and the package declares with `declare c const`. The
  synchronous call takes the Velt string's own bytes (`StrBytes`) and returns a block the crate
  allocated; the binding copies it out with `readUtf8` and gives it back with `cmark_free` in one
  `unsafe` block, so no pointer leaves the module. `cmark_render` blocks while it renders, so the
  package declares it `async` and each call runs on the `cmark` pool (no `velt_native`, no thread
  of the crate's), reading the `CString` in place. It writes the HTML into a cell, a
  `#[repr(C)]` struct of the block's pointer and length, rather than returning it: the binding
  holds the cell in a `NativeHandle` whose release is `cmark_html_free`, so when the task that
  awaits the call is cancelled while it renders (a `catchPanic` sibling's panic), the call still
  writes the cell, and the handle frees the cell and its HTML once C returned. A result returned
  by value would be dropped with the task, its block leaked. `bench/rows.sh` measures both calls
  against the crate called from Rust. The nightly builds and runs it (`c_crates.rs`, with a
  cancelled call on Unix), since cargo downloads the crate.
- **Linking**: debug builds link the shared library (with an rpath), release builds the static
  archive, and musl programs always the static one. Windows links the DLL in both modes: zig's
  Windows objects are MinGW's, and a DLL brings its own C runtime behind its import library.
  A shared library built on Linux doesn't record the system libraries it calls (`links`): the
  program that links it records them, though it calls none of them itself (`records_all` in
  velt_link).
  `velt dev` loads the shared library with `RTLD_GLOBAL`; a change under `native/` restarts the
  host.
- **`c`, the C library**, is predefined: libc, libSystem, or the UCRT on Windows; WASI's libc on
  `wasm32-wasip1`, the only library there ([wasi-libc.md](wasi-libc.md)). Since Visual Studio
  2015 the UCRT defines `printf`, `snprintf` and the rest of the stdio family inline in
  `<stdio.h>`, and `ucrt.lib` exports none of them, so a program that declares a function from
  `c` and targets `*-windows-msvc` also links `legacy_stdio_definitions.lib`
  (`crates/veltc/src/native/c_decls.rs`). A static library adds only what a program calls, so
  this costs nothing when unused.

The `velt/db/sqlite` package builds SQLite's amalgamation from its `native/` with the options rusqlite's
`bundled` build uses as `defines`, and declares its `SQLITE_*` constants with `declare c const`.

### std's system calls

std reaches the operating system through `declare c("c")` like any package: the file-descriptor
API (`std/fs/fd/`, chosen per target by the `#fd-system` conditional import), sockets and the
reactors, process and OS queries. The guards a system call needs live in Velt beside each unsafe
call, with their `SAFETY` comments: a path ends with its only 0 byte (`checkPath`), a buffer
range is clamped to the array and C gets the clamped length, `fcntl` takes only commands whose
argument is an `int` (`fcntlInt`). Each guard panics, since a failing one is a bug in std, never
bad input (`std/fs/fd/guards.velt`). Targets without the POSIX file API (Windows, WebAssembly)
get `std/fs/fd/unsupported.velt`, whose functions fail with `ENOSYS`.

### Per-platform backends

- **Same C API, different library**: one logical library mapped per target in `system` (CBLAS on
  Accelerate, OpenBLAS or MKL), one set of declarations.
- **Different APIs**: conditional imports. Each variant declares its own library's functions and
  exports the same names and signatures:
  `"#backend": { darwin: "./src/backend/accelerate.velt", linux: "./src/backend/openblas.velt" }`.
  Only the chosen variant's libraries link.

### C++

C++ libraries are reached through their C API (llama.cpp, ONNX Runtime, LLVM-C and wgpu-native
all have one). A C++-only library gets a small `extern "C"` wrapper that catches every
exception; one escaping into Velt is undefined behavior. Direct C++ interop (mangled names,
classes, templates) is a non-goal.

## Compilation

- **Syntax** (`crates/velt_syntax/src/parser/c_decls.rs`): `declare c` forms, `unsafe` blocks,
  expressions and modifiers.
- **Sema** (`crates/velt_sema`): C signatures (`collect/c_sig.rs`), C structs
  (`collect/c_struct.rs`), unsafe contexts (`body/unsafe_code.rs`), variadic arguments
  (`body/expr/c_varargs.rs`), the `@export` rules (`decorators/export.rs`).
- **Driver** (`crates/veltc/src/native/`): the trust boundary (`trust.rs`, `unsafe_sites.rs`),
  the header check and constants (`headers/`), libraries per target (`c_decls.rs`), C sources
  (`c_sources.rs`). The driver sets each `declare c const`'s value in HIR (`GlobalDef::c_const`)
  after sema.
- **VIR** (`crates/velt_vir`): a C call is a direct call of a `vir::ExternFn`; lowering
  (`lower/c_call.rs`, `lower/extern_args.rs`, `lower/system_views.rs`) takes addresses of
  borrowed arrays and strings, makes `Out` slots, casts between declarations of one C signature,
  promotes variadic arguments and stores `errno`.
- **Codegen**: a direct call with the target's C convention in both backends.
- **Link** (`crates/velt_link`): the libraries' archives or shared libraries and the system
  libraries.

## Runtime cost

- A `declare c` call is a direct C call. `StrBytes`, borrowed arrays and `subarray` arguments
  cost nothing beyond passing an address; an `Out<T>` is a slot the call writes. A pointer is
  one word in a register, with no conversion.
- `errno: true` adds a call to the C library's `errno` accessor and a store after each call.
- An async call allocates its closure, a queue node and a hand-off, takes the pool's spin lock
  twice and wakes a pool thread and then the waiting task, for calls that block far longer. A
  program without async C functions has none of it.
- A completed call allocates its record, its closures and a hand-off, takes the completions'
  spin lock twice (a block taken, one given back), and its completion is a compare-and-swap, a
  copy of the result and a wake; an owned `u8[]` or `string` result is one copy of its bytes.
- A `declare c const` is a constant compiled in; a C variable is a load or store per use.
- At compile time, the header check runs clang once per library and target when its inputs
  change (about 0.2 s per library), and is remembered otherwise; installs compare digests only.

## Diagnostics

Representative messages (notes after the first line):

```text
error: calling unsafe function `sqlite3_step` needs an `unsafe` block or function
  note: wrap the call in `unsafe { … }`, with a `// SAFETY:` comment before it saying why the
        call is sound
error: using C variable `environ` needs an `unsafe` block or function
error: `unsafe` code needs a native package
  note: only std and packages with native code that the program allows (`allowNative`) may
        use it
error: `unsafe` code needs a `// SAFETY:` comment directly before it
error: `Ptr` of `velt/ffi` is raw native API
error: package `llama` (through `chat-kit` → `llama`) has native code, which runs with no
       safety net
       allow it in package.velt, if you trust it: allowNative: ["llama"]
error: `string` cannot be passed to C: declare parameter `v` of `f` as `StrBytes` (velt/ffi)
       to pass its bytes, borrowed
error: C function `sqlite3_bindtext` is not declared in its library's headers (…)
error: parameter 4 of C function `sqlite3_bind_text` is `int` in sqlite3.h:…, not the
       declaration's `i64`
error: C function `abs` has two signatures: …
error: `sqlite3` has no library on wasm32-wasip1: only the C library `c` (wasi-libc) is
       linked there
error: `logits` is lent to native code until `lease` ends; it can't be read here
error: `lease` from `lend()` can only be passed to calls
error: `buf` was lent to native code by `lendOwned`; it can't be used after
```

## Alternatives considered

**A signature table in the compiler** for the C library. Safe, but closed to every other
library, and the guards it enforced are clearer as Velt code beside each unsafe call.

**A run-time marshalling layer** (P/Invoke's default). Conversions on every call, invisible in
the source. Here a `string` crosses only as `StrBytes` or a `CString` the binding made, so no
call allocates on the common path.

**`CVarArg` values made by a constructor** (Swift's `withVaList` route). An allocation per
argument for what is a register move, and nothing checked that the argument's own type does not
already say.

**Requiring identical Velt types for two declarations of one C function.** std and packages could
not be loaded together when they spell one C function differently though each is right. Merging
by VIR type alone fails too: `usize` is `u64` natively but `u32` on wasm32.

**`declare c("lib") var`, or an address-only form for C variables.** Velt has no `var`, and an
address-only form would make every use read through `addressLoad` by hand. Giving
`declare c const` a run-time meaning when a library is named would let one word decide between a
compile-time and a run-time value.

**Capturing `errno` when the program reads `lastOsError()` anywhere.** What a `declare c` call does
must not depend on code elsewhere.

## Limitations

- `declare c` calls are synchronous.
- C arrays in structs are not supported. An array of structs C writes (`S[]`) can't hold a `bool` or a non-null pointer
  field, which C could write as no Velt value; `readonly S[]` can, against a `const` pointer.
  An array of structs crosses from its first element only: `S[]` has no `subarray`, and a
  `slice` is a copy, so what C writes into it is not seen in the original.
- A callback's signature takes no C struct by value, and C's variadic functions can't be called
  back. A closure for C needs an API with user data (`NativeCallback<F>`); one without takes a
  `CFunction` of code that captures nothing.
- `declare c const` cannot be a string; a macro of a string literal is an error.
- `va_list` parameters (`vprintf`) cannot be declared.
- `sources` are C, and Objective-C under `platforms.darwin` and `platforms.ios`, which compiles
  only where a macOS SDK is (a Mac, or `SDKROOT`), for iOS only on a Mac with Xcode: its clang and
  its SDK compile every source there, C too, as zig has no C library headers for iOS. An `ios`
  entry stands for the `darwin` one, which isn't added to it (`android` for `linux` in the same
  way). Programs for iOS link the static library in debug builds too. A Rust crate for
  iOS is built on a Mac with Xcode too; rustc needs the target's standard library (`rustup target add
  aarch64-apple-ios-sim`). Frameworks cannot be built from `sources`, and header lists are
  not per build condition.
- On Windows, an export cannot be called by name from a package's C sources (the DLL cannot call
  into the executable), and `velt dev` cannot find the out-of-line stdio functions. Under
  `velt dev`, an export cannot be called by name (its address works).
- Registry packages without C `sources` do not ship their headers, so installs trust that the
  author ran the check on the headers they published.
- On WebAssembly only the library `c` exists.

## Not yet implemented

- **C arrays in C structs** become fields once Velt has fixed-size arrays.
- **A position in an array of C structs**, as `subarray` gives one in an array of numbers: a
  C function is given an `S[]` from its first element only.
- **A ring that keeps only the latest call.**
- **An owned result adopted without a copy**: a `u8[]`'s value differs between programs (a word
  or three), so `nativeComplete` copies the bytes out of native code's block; adopting the block
  needs an intrinsic that makes an array of a buffer.
- **Rust crates through `declare c`** (#2187 step 7; `crate` libraries, their generated
  headers, `velt_native` and the worked example are above): macOS and Windows from another system,
  and Linux from Windows. Called like any C
  library: blocking calls on the library's pool, non-blocking ones through `Completion<R>`, and
  no reactor API in `velt.h` (owner, 2026-12-03: Rust is treated as any FFI, like C; the
  Rust-specific native ABI this replaces is gone, #2563).
- **C++ and Zig sources**, and macOS frameworks built from
  sources with a publisher-supplied SDK (`--macos-sdk`).
- **Fetched sources**: `sources` read from a git repository or a URL pinned by hash.
- **Rebuild verification**: the registry or CI rebuilding a bundle from `sources` and comparing
  checksums, which the reproducible build makes possible.
- **Bindings from headers**: a source generator that reads clang's AST and writes declarations
  that pass the check by construction.
