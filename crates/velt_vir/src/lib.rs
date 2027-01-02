//! HIR → VIR lowering (monomorphization, drop elaboration, async state machines) + VIR verifier.
//! `vir.rs` and the `lower`/`verify` signatures are contracts (maintainer-owned).
//!
//! # Calling convention of lowered Velt functions
//!
//! VIR signatures are scalar-only (vir.rs invariant 2). A HIR `FnDef` becomes a VIR `Function` with:
//!
//! * **Params, in HIR order** (Unit-typed params are omitted entirely):
//!   - scalar type (ints, floats, bool), any `PassMode` → passed by value as that scalar type
//!     (`isize`/`usize` are `I64`/`U64`);
//!   - aggregate type (`string`, structs, arrays, … — see "Layouts") → one `Ptr` param:
//!     - `Borrow` / `BorrowMut`: pointer to the caller's value. The caller keeps ownership; the
//!       callee never drops it (a callee that assigns a new value — a `Mutex.with` callback —
//!       drops the old one in place, like `*p = v` in Rust).
//!     - `Owned`: pointer to a caller-made bitwise copy in a caller stack temporary. Ownership moves
//!       to the callee, which drops it through the pointer at its scope exit (unless moved on); the
//!       caller never touches that temporary again.
//!     - `Copy` (Copy structs and tuples): pointer to a caller-made copy; nobody drops it. An
//!       argument that nothing can change while the function runs (a variable never assigned,
//!       closures and nested functions included, that is not a cell or an alias of an element,
//!       or such a `Copy` param) is passed by its own address instead (lower/call.rs). The callee
//!       never writes through a `Copy` param's pointer (one it assigns is copied on entry), so
//!       the param is `readonly`. A `struct` value (#641) of at most 16 bytes, without padding
//!       between its numbers, passed to a named function (not a method, which a vtable or an
//!       interface table may call; not a closure; not a generated body) travels in registers
//!       instead: as its scalar fields, each its own param, when it has at most four and all
//!       are numbers or booleans (through nested structs), else as the `V128` of its bytes. Not
//!       on WebAssembly. The callee writes them to a slot of its frame and reads the param
//!       through a pointer to it (lower/reg_args.rs).
//!   - Inside the callee, an aggregate param local has VIR type `Ptr`; the value is accessed through
//!     `Place { local, proj: [Proj::Deref(Agg(..))] }`.
//!   - Class instances (`Ptr`) are scalars: `Borrow`/`BorrowMut` pass the object pointer; `Owned`
//!     moves the object (the callee drops it).
//! * **Return value**:
//!   - scalar → the VIR return type;
//!   - `void`/`never` → `Ty::Unit`;
//!   - a `struct` value of at most 16 bytes without padding between its numbers (not on
//!     WebAssembly, not from a throwing function) → the `V128` of its bytes, through a 16-byte
//!     slot on each side (lower/abi.rs `RegRet`); a padded one (`{ ok: boolean; v: f64 }`) is an
//!     aggregate, below: once inlined, LLVM splits its slot into fields only that way;
//!   - aggregate → an extra **trailing** `Ptr` param ("out pointer") to uninitialized caller memory;
//!     the callee writes the (owned) result there and returns `Unit`. The caller then owns it.
//!   - throwing function (`FnDef::throws`) → always an out-pointer to a `Result<ret, E>` aggregate
//!     (tag `u8` at offset 0: 0 = Ok, 1 = Err; payload in the variant view). Callers test the tag
//!     and route an error to the innermost `try` handler or propagate it (no unwinding).
//! * **Closures** (functions with captures) take a hidden **first** `Ptr` param: the environment.
//! * **Generic functions** are monomorphized: one VIR function per (def, concrete type args), symbol
//!   `<mangled name>_T<tyid>_<tyid>…`; only functions reachable from `main` are lowered.
//! * **Dynamic calls** (function values, virtual methods, interface methods) use the *borrow ABI*:
//!   `(first: ptr, args…, [out])`, every aggregate argument by pointer and never owned by the
//!   callee. `first` is the closure env / receiver data pointer. Callees that need adapting (named
//!   functions as values, owned params, scalar receivers) are reached through thunks.
//! * **Symbols**: user functions are `Linkage::Internal` with a mangled symbol (see [`mangle`]:
//!   `_V` + length-prefixed escaped segments, e.g. `User.greet` → `_V4UserM5greet`).
//!   The exported entry `velt_main() -> I32` calls the user `main` and returns its `i32` result, or 0
//!   for a `void` main.
//! * **`declare function` externs** use the same mapping (aggregates by pointer, aggregate results via
//!   a trailing out pointer); scalars follow the C ABI directly.
//!
//! # Other lowering conventions
//! * Integer `/` and `%` check the divisor for zero (branch to a per-function block that calls
//!   std's `panicExit("division by zero")`); signed `x / -1` is lowered as wrapping negation and
//!   `x % -1` as `0`, so backends never see the `MIN / -1` trap. Float `%` is emitted as
//!   `BinOp::Rem` on floats with C `fmod` semantics (codegen calls libm `fmod`/`fmodf`).
//! * `**` calls std's `powI64` hook on integers and its `powF64` hook on floats (operands widened
//!   to 64 bits, result cast back).
//! * String comparisons call std's `strCompare` (the `str_compare` hook) and compare its result
//!   with 0.
//! * Drops: owned non-Copy locals are dropped at every scope exit unless moved. A local whose
//!   ownership changes inside a conditional region gets a `Bool` drop-flag local (`<name>.dropflag`),
//!   initialized to `false` in the entry block. Owned temporaries (call/concat/to-string results that
//!   are only borrowed) are dropped at the end of the enclosing statement.
//!
//! # Layouts (M2)
//! Natural alignment, fields in declaration order (see `lower/layout.rs`, `lower/types.rs`):
//! * struct / anon object / tuple → inline aggregate; `void` fields (`IoResult<void>`) take no
//!   space and have no VIR field (later fields shift down);
//! * class → `Ptr` to a heap object `[vtable: ptr]? + fields` (base-class fields first; the vtable
//!   pointer exists when the class hierarchy has a subclass or a virtual method). Objects are
//!   allocated with `velt_heap_alloc`, zero-filled, then the constructors and field initializers
//!   run in JavaScript's order (`lower/ctor_init.rs`);
//! * C-like enum → `I64` discriminant; other enums → `{ tag: u32 }` base sized for the largest
//!   `{ tag, payload… }` variant view (tag = variant index);
//! * `T | null` → `Ptr` (null = none) for classes and `shared<T>`; otherwise `{ bool, T }`;
//! * `T[]` → `{ data: ptr, len: u64, cap: u64 }`; `shared<T>` → `Ptr` to `{ count: u64, value }`;
//! * function values → `{ code: ptr, env: ptr }`; the env is
//!   `{ drop: ptr, clone: ptr, transfer: ptr, captures… }` (null for named functions / capture-less
//!   closures; stack-allocated with null drop/clone when the closure only borrows);
//! * interface values → `{ data: ptr, vtable: ptr }` (data = the object for classes, else a heap box).
//! * Vtables are read-only tables of function addresses (static data with relocations): slot `k`
//!   at byte `8 * (k + 9)`; slots -1 to -6 are drop/clone/format/share/class name/transfer of
//!   the concrete value, -7 and -8 a `struct` value's content hash and equality (its interface
//!   tables only), and the first word (-9) is its class id for `instanceof`
//!   (`lower/glue/vtable.rs`, `lower/class_test.rs`).
//! * Every type's all-zero bit pattern is a valid "owns nothing" value for its drop glue. A
//!   struct/class with a `dispose()` hook runs it before its fields are dropped.
//! * `Promise<T>` values → `Ptr` to a heap future (`VeltFut*`, result at +16).
//!
//! # Async functions (M3, `lower/async_fn/`, rt ABI in `docs/internals/contracts/rt_abi_async.md`)
//! An async function instance `f` becomes three functions:
//! * `f$poll(state: ptr, cx: ptr) -> u32` (0 = pending, 1 = ready): the body lowered once; the
//!   entry block switches on the state's tag (`0` start, `k` resume after suspension `k`,
//!   `0x8000_0000 | k` cancel at suspension `k`, `0x7FFF_FFFF` finished). The result (a
//!   `Result<T, E>` for throwing functions) is written at `state + 0`.
//! * `f$drop(state: ptr)`: sets the cancel bit and runs the poll function, whose cancel blocks
//!   drop the pending child and every live value (never `finally` code, never the result).
//! * `f(args…) -> ptr` with the ordinary calling convention: the promise *value*, i.e. the
//!   initial state boxed by the executor's `schedBox` (for async closures: the closure's `code`). A
//!   throwing `f`'s value is wrapped so `+16` holds `T`; an `Err` there is an uncaught error.
//!
//! The state struct is `[result @0] tag: u32 @field 0, then the VIR locals that survive a
//! suspension` — computed after lowering by liveness at resume points plus points-to
//! (`async_fn/spill/`); locals never needed at the same time share bytes (interference, first
//! fit). `await` of a direct call to a compiled async function embeds the child's state in
//! the parent's (no allocation); other promises (rt leaf futures, join handles, boxed
//! promises) are polled through their header (`f->poll(f, cx)`, inline). `spawn` of a direct
//! call or an async closure literal copies its initial state into the task (`schedSpawn`).
//! `await Promise.all([…])` of an array literal polls its children in place (done flags in the
//! state); any other `Promise.all(ps)` wraps the executor's join (`schedAll`) in a small compiled
//! future whose result is the `T[]`. Each call of an async closure clones its owned captures
//! into the new state.
//! `async main`: `velt_main` builds the state on its stack and calls `schedBlockOn`.
//!
//! # Source locations (`lower_with`)
//! With a source map, every VIR statement and terminator records the location of the HIR
//! statement/expression it came from (`Function::locs`, `Program::files`; vir.rs invariant 8),
//! and compiler-emitted panics end in ` at <path>:<line>:<col>`: division by zero, index out of
//! bounds (the `Oob` helper takes the suffix as a third argument), `panic(msg)`, and panics
//! inside caller-tracking standard-library functions such as `unwrap()` (which report their
//! call site; `lower/track_caller.rs`). `throw`, `?` in a throwing function and `JSON.parse`
//! failures call std's `setThrownAt(" at …")` (std/lang/hooks/uncaught.velt), and an
//! `Uncaught …` report appends `thrownAt()`. Plain `lower` emits none of this (no locations,
//! empty suffixes).
//!
//! # JSON (`lower/json.rs`)
//! `JSON.parse<T>` and `JSON.stringify` are Velt code source generators write per type
//! (velt/encoding/json/generate); lowering only prints a `JsonValue` (through its
//! `[JSON_INSPECT]` method) and walks a `Record`'s entries in key order.

pub mod vir;

/// The name of the aggregate every array is (`{ data: Ptr, len: U64, cap: U64 }`), which no
/// user type can have: optimizations may rely on an array's `len` (field 1) being an element
/// count, at most [`MAX_ARRAY_LEN`].
pub const ARRAY_AGG_NAME: &str = "T[]";

/// The symbol prefix of the functions that append at an array's length (`xs[xs.length] = v`,
/// lowering's `Work::ArrayAppend`): `(arr: ptr, v)` pushes `v` onto the array at `arr` and
/// writes nothing else but that array's buffer and header (the reallocator's own memory aside),
/// so optimizations may treat a call of one as such an append.
pub const ARRAY_APPEND_PREFIX: &str = "_Garray_append_";

/// The most elements an array holds, and the most bytes its buffer holds: 2^52 - 1 (JS allows
/// 2^32 - 1 elements; Velt goes further, rt_abi.md "Array length limit"). Generated code checks
/// it where it chooses a length (`lower/array`), `velt_heap_realloc` where an array grows, and the
/// allocator, whose largest buffer is std's `MAX_ARRAY_BYTES` (std/lang/hooks/heap.velt), so
/// `numrep` can rely on it: an index that runs to `len` inclusive stays below 2^53. Far beyond any memory:
/// 2^52 bytes are 4 PiB.
pub const MAX_ARRAY_LEN: u64 = (1 << 52) - 1;

/// The panic message of an array that would pass [`MAX_ARRAY_LEN`] (elements or bytes).
pub const ARRAY_LEN_MESSAGE: &str =
    "RangeError: Invalid array length: an array holds at most 2^52 - 1 elements, and its elements at most 2^52 - 1 bytes";

/// The name of the one-byte aggregate (`{ byte: U8 }`) that lowering reads a string's UTF-8
/// bytes through (`(*p as string text).0`, `strByteAt` and `charCodeAt`'s ASCII
/// path), which no user type can have: the LLVM backend tags those loads as array element
/// reads for alias analysis (velt_codegen_llvm `tbaa.rs`, #1669). A string's text lives in its
/// own buffer or inline in the string value, never in a class object's scalar field or an
/// array header.
pub const STR_TEXT_AGG_NAME: &str = "string text";

/// The name of the aggregate that is the module state's block.
pub const STATE_AGG_NAME: &str = "module slots";

/// The end of the name of every class object's aggregate (`<class> object`), which no other
/// aggregate's name has: the LLVM backend tags the scalar fields of such objects for alias
/// analysis (velt_codegen_llvm `tbaa.rs`).
pub const OBJECT_AGG_SUFFIX: &str = " object";

pub mod arch;
pub mod atomic;
pub mod c_abi;
pub mod c_struct_abi;
pub mod eh;
pub mod field;
pub mod fingerprint;
pub mod heap;
mod lower;
mod plain_places;

/// The argument types of lowering's typed hook builders (`lower/hook_calls.rs`), generated from
/// velt_common's hook table: public only so that this doctest can show a call with the wrong
/// types does not compile. `intPush(buf, v)` takes the builder, then the integer:
///
/// ```
/// use velt_vir::hook_args::{int_push, ty, HookTy};
/// use velt_vir::vir::{Const, Operand, Ty};
/// let op = || Operand::Const(Const::int(0), Ty::I64);
/// let _: int_push::Args = (ty::Str::arg(op()), ty::I64::arg(op()));
/// ```
///
/// Swapped, or with a float, it is a type error:
///
/// ```compile_fail,E0308
/// use velt_vir::hook_args::{int_push, ty, HookTy};
/// use velt_vir::vir::{Const, Operand, Ty};
/// let op = || Operand::Const(Const::int(0), Ty::I64);
/// let _: int_push::Args = (ty::I64::arg(op()), ty::Str::arg(op()));
/// ```
///
/// ```compile_fail,E0308
/// use velt_vir::hook_args::{int_push, ty, HookTy};
/// use velt_vir::vir::{Const, Operand, Ty};
/// let op = || Operand::Const(Const::int(0), Ty::I64);
/// let _: int_push::Args = (ty::Str::arg(op()), ty::F64::arg(op()));
/// ```
#[doc(hidden)]
pub mod hook_args {
    pub use crate::lower::hook_calls::args::*;
    pub use crate::lower::hook_calls::{ty, HookTy};
}
/// Whether `symbol` names an extern the compiler gives its own meaning (SIMD, velt/arch's
/// instructions, atomics, field arithmetic, thread-local values, the math operations,
/// WebAssembly's instructions, the backends' unwinding functions): backends emit or define it,
/// and the verifier checks its signature against what it means. Only std may declare one; a
/// package's `declare c` of such a name is refused where it is declared (veltc `native`), which
/// would otherwise reach the verifier or a backend as an internal error.
pub fn compiler_symbol(symbol: &str) -> bool {
    const PREFIXES: [&str; 8] = [
        "velt_simd_",
        "velt_arch_",
        "velt_atomic_",
        "velt_field_",
        "velt_tls_",
        "velt_math_",
        "velt_wasm_",
        "velt_eh_",
    ];
    PREFIXES.iter().any(|p| symbol.starts_with(p)) || math::MathOp::of_symbol(symbol).is_some()
}

pub mod mangle;

/// Where an internal error of a stage working on `f` is (`velt_common::ice`).
pub fn working_on(doing: &'static str, f: &vir::Function) -> velt_common::ice::Place {
    velt_common::ice::Place {
        doing,
        name: mangle::reported(&f.symbol),
        span: velt_common::Span::DUMMY,
    }
}

pub use plain_places::plain_places;
pub use velt_common::ice::noting;
pub mod math;
pub mod notes;
pub mod parallel;
mod refusing;
pub use refusing::{refusing, Refusal};
pub mod scc;
pub mod simd;
pub mod slots;
pub mod start_up;
pub mod tls;
mod verify;
pub mod wasm;

#[cfg(test)]
mod tests;

use std::path::Path;

use velt_common::SourceMap;
use velt_sema::hir;

/// What a program calls one of its source files ([`LowerOptions::file_names`]), with `/` between the
/// parts on every system.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileName {
    /// In the texts it prints and in its symbols (`levels/src/lib.velt`). Two files that would have
    /// one name get two.
    pub shown: String,
    /// In its debug information, where a debugger finds the file by it from the build's directory;
    /// `None`: as `shown`.
    pub debug: Option<String>,
}

/// What names a program's files by their paths ([`LowerOptions::file_names`]).
pub type NamesFiles<'a> = dyn Fn(&Path) -> Option<FileName> + 'a;

/// Options for [`lower_with`].
#[derive(Clone, Copy, Default)]
pub struct LowerOptions<'a> {
    /// Sources of the program: fills `Function::locs` / `Program::files` and the locations in
    /// panic and uncaught-error messages. `None` = no location information (like [`lower`]).
    pub source_map: Option<&'a SourceMap>,
    /// Root of the standard library: its functions that panic on behalf of their caller
    /// (`unwrap`, `assert`, …) report the call site instead of their own location.
    pub std_root: Option<&'a Path>,
    /// A panic in std's own code is ` at std`, with neither the file nor the line: a program on
    /// WebAssembly is downloaded, and those places, of checks std's code passes by itself, were a good
    /// part of the texts in it. A place in the program's code is as in any other build. (Std's ready objects
    /// for WebAssembly are made so whichever build links them: there a debug build has it too, of a hook
    /// or the executor.)
    pub std_places_short: bool,
    /// What the program calls a file that isn't std's ([`FileName`]); `None`, also of a file: its
    /// path as loaded.
    pub file_names: Option<&'a NamesFiles<'a>>,
    /// `velt dev`: is a file that isn't std's one that is edited while the program runs, its own or that of
    /// a package it uses by path? Each function of one counts as one that throws in a program with views
    /// (lower/can_throw/array_views.rs `is_edited`). `None`: the program isn't edited.
    pub edited_files: Option<&'a (dyn Fn(&Path) -> bool + 'a)>,
    /// Debug information calls every file what the texts do, std's too: a program to give away.
    pub debug_as_shown: bool,
    /// Debug builds against a debug runtime: report the creation, count changes and transfers
    /// of captured variables' cells, and calls of closures assigning them, to the executor in
    /// Velt's check (std/lang/hooks/sched_cells.velt, rt_abi.md "Counted objects"), which stops
    /// the program when two tasks use one cell (#916). Off, the generated code is unchanged.
    pub cell_checks: bool,
    /// Debug builds: a `with` inside a `with` of the same `Mutex` stops the program with a message, where a
    /// release build's waits for itself (std/lang/hooks/mutex_slow.velt `mutexLockHeld`).
    pub lock_checks: bool,
    /// Describe source variables for debuggers (`Program::debug_types`, `LocalDecl::debug`;
    /// vir/debug.rs). Needs `source_map`. Off, the program is the same without them.
    pub debug_info: bool,
    /// Std's functions too: without it their variables are left out.
    pub debug_std: bool,
    /// The target triple: C calls follow its conventions (where `errno` is, [`c_abi`]).
    /// `None`: the host's.
    pub target: Option<&'a str>,
    /// Share generic instances by shape (docs/internals/design/shape-sharing.md): debug builds.
    /// `VELT_SHAPES=off` / `all` overrides it. The members of a value held as `any` are found in a
    /// table of names then too, whatever that says (lower/key_rows.rs).
    pub shapes: bool,
    /// Calls get cleanup pads whether or not the program catches a panic: for builds that keep code, as a
    /// function's code then doesn't depend on it and is found by programs that do and don't (#5249).
    /// Without a catch a panic ends the process where it is raised: no pad runs then.
    pub pads: bool,
    /// The code generator has no CPU extension's instructions (Cranelift): every
    /// `velt_simd_has_<ext>` is false in this build, so what only such a check reaches is not
    /// lowered (lower/cpu_checks.rs). `false` leaves only the target's architecture to decide.
    pub no_cpu_extensions: bool,
    /// The counted types of the previous version of this program ([`lower_seeded`], `velt dev`):
    /// the first pass starts from them, so it is often the only one.
    pub counted_seed: Option<&'a CountedSeed>,
    /// Once a pass has built so many functions their bodies are put away, and those of further ones as
    /// soon as they are built (`vir::Packed`), and the program has them so. `None`: every body is there, for a
    /// caller that reads `Function::blocks` as they are.
    pub packs_after: Option<usize>,
    /// The most threads each C library's pool runs as the manifests set it (the root's
    /// `nativeThreads`, else the package's `native.c.<lib>.threads`), by library name: what
    /// `Intrinsic::NativeThreads` folds to (0 for a library not listed). Empty: none set.
    pub native_threads: &'a [(String, usize)],
    /// What std's pattern compiler made of the regular expressions of the program (`hir::Program::std_noted`,
    /// [`velt_sema::regex_noted`]), which the program then reads in place of compiling them: what
    /// `Intrinsic::RegexImages` folds to. `None`: it compiles each when it runs.
    pub regex_images: Option<&'a str>,
    /// The program runs in this process under the JIT (`velt dev`), not linked: a C variable is
    /// named by its own symbol, whose address the host resolves, also on Windows, where a linked
    /// program reaches it through the import library's `__imp_<name>` pointer (lower/c_global.rs).
    pub jit: bool,
    /// Lower std's allocator hooks (velt_common `std_hooks.rs` `heap_alloc`, `heap_realloc`,
    /// `heap_free`: mimalloc through `declare c`) next to the runtime allocator calls a program
    /// makes, for `velt_opt::heap_calls` to call in their place once the optimizer is done:
    /// every AOT build for a native target or WASI (veltc's driver/heap_hooks.rs). A native
    /// `velt_main` starts with `heap_start`, which sets mimalloc up. Off, the program is the same
    /// without them.
    pub heap_hooks: bool,
    /// With `heap_hooks`, the build links a debug runtime, whose builds load std's checking
    /// allocator (`#heap-c`'s `debug-runtime` variant), whose `heap_start` reads its variables:
    /// `velt_main` ends with its report and check
    /// (`heap_end`), and every exit runs them first (`heap_exit`, which `velt_opt::heap_calls`
    /// calls in place of `endProcess`). Off, the program is the same without them.
    pub heap_checks: bool,
    /// The program is a library: `velt_main` hands the root of `main` to std's `schedLibraryMain`
    /// and returns (std/lang/hooks/sched_library.velt).
    pub library: bool,
    /// Record where each cycle-capable type's values are made (allocation sites), for
    /// [`lower_with_cycle_sites`]. The facts the cycle analysis itself reads (closure
    /// environments, interface tables, generator frames) are recorded in every build; the
    /// program is the same either way.
    pub cycle_sites: bool,
    /// This lowering is of the program the user built, not of a build the compiler makes for
    /// itself (a source generator's host, a prebuilt std object): with `VELT_DEBUG_COUNTED` or
    /// `VELT_DEBUG_PROXY` set, it prints its counted, weak-capable, cycle-capable and proxiable
    /// types. Off, nothing is printed, so those lines are always the program's own (#3633).
    pub debug_report: bool,
    /// A native build that may link the executor's prebuilt object (velt_common
    /// `prebuilt::executor_object`), or the object's own world: the executor's hooks are entry
    /// points, which track no caller (lower/track_caller.rs), and the process statics it shares
    /// go by their symbols (lower/static_atomic.rs), whether or not the build finds the object.
    /// WebAssembly's programs always are.
    pub executor_object: bool,
    /// The program is the world of std's prebuilt object: the functions that can be its entries
    /// (`velt_sema::entries::is_entry`) are lowered whether or not anything calls them, one that
    /// tracks its caller also as the instance that takes the call site as its last argument.
    pub entries: bool,
    /// What each function asked about the whole program (lower/record.rs), given here.
    pub asked: Option<&'a std::cell::RefCell<AskedProgram>>,
}

/// A cycle-capable entry of a program, for the `perf/cycle-capable` lint
/// (docs/internals/design/cycles.md "The lint"). Additive.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CycleSite {
    /// The entry as the analysis names it: `class TreeNode`, `TreeNode[]`, `closure
    /// environments of `() => void``.
    pub entry: String,
    /// A class's declaration; `None` for the other entries.
    pub decl: Option<velt_common::Span>,
    /// The cyclic component of the ownership graph the entry is in: entries of one component
    /// share their cycles (a class and the array of it its field holds).
    pub component: u32,
    /// A shortest cycle through the entry, as the names of the nodes it passes, the entry first
    /// and last.
    pub cycle: Vec<String>,
    /// The edges out of the entry that stay in its component (each closes a cycle through it)
    /// as the source writes them, in the order of the entry's fields.
    pub edges: Vec<CycleEdge>,
}

/// An edge of an ownership cycle as the source writes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CycleEdge {
    /// A strong field of a class (the class that declares it, for an inherited one).
    Field {
        class: String,
        class_span: velt_common::Span,
        field: String,
        /// The field is a back link (`velt_sema::back_links`: its type is `C | null`, `C` holds
        /// the field's class through another field, and every write of it is paired with that
        /// holding), it is neither optional nor out of line, and nothing the program does with
        /// it stops `weak C | null` from checking.
        weak_fix: bool,
        /// A back link that cannot be `weak` as the program stands: why, for the finding.
        no_fix: Option<NoWeak>,
    },
    /// A strong capture of a closure.
    Capture {
        closure_span: velt_common::Span,
        var: String,
        /// The capture can close a cycle in the function that declares the variable (through
        /// the closures between, for a capture of a capture): the variable is a local `const` or
        /// `let` there, not a parameter (whose value is the caller's). When it holds a function
        /// value, a closure put in it captures, itself or through other locals holding closures,
        /// a local that holds this closure; otherwise (an array, an object) this closure, or a
        /// local holding it, is put into its value (`velt_sema::closure_sites`).
        closes: bool,
        /// The captured variable holds a function value (`T | null` of one too): two closures
        /// held by such locals hold each other.
        function: bool,
    },
}

/// Why a back link cannot be `weak` as the program stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NoWeak {
    /// A test narrows a read of it here, which a `weak` field's does not.
    Narrowed(velt_common::Span),
    /// It is destructured here, not implemented for a `weak` field.
    Destructured(velt_common::Span),
    /// A value of its class crosses to another task, a lock or a copy, which a class with a
    /// `weak` field cannot.
    Crossed,
}

/// [`lower_checked`], also returning the program's cycle-capable entries with the cycles that
/// make them so (`opts.cycle_sites` is implied).
pub fn lower_with_cycle_sites(
    program: &hir::Program,
    opts: &LowerOptions,
) -> Result<(vir::Program, Vec<CycleSite>), Vec<velt_common::Diagnostic>> {
    let opts = LowerOptions {
        cycle_sites: true,
        ..*opts
    };
    let (p, diags, sites) = lower::lower_program_cycle_sites(program, &opts);
    match diags.is_empty() {
        true => Ok((p, sites)),
        false => Err(diags),
    }
}

pub use lower::entries::PREFIX as ENTRY_PREFIX;

/// What the symbol of the function that gives back a function wrapper's environment starts with in code for
/// `velt dev`: after it comes where in it the function is that it wraps, in bytes.
pub const ENV_DROP_WRAPPER: &str = "_Genv_drop_wraps";
pub use lower::{
    other_types, AskedProgram, Changed, CountedSeed, Delta, FnAsked, KeptLowering, Refused,
    MODULE_ACCESS, MODULE_COPY, RECORDS_ASKED, REFRESH, SLOT_INIT,
};

/// CONTRACT: lower a checked program. Infallible for any `Program` sema accepted
/// (internal bugs may panic with a clear "ICE:" message).
pub fn lower(program: &hir::Program) -> vir::Program {
    lower_with(program, &LowerOptions::default())
}

/// CONTRACT: [`lower`] with options (source locations for panics and debug info). Panics
/// (`ICE:`) where [`lower_checked`] reports an error.
pub fn lower_with(program: &hir::Program, opts: &LowerOptions) -> vir::Program {
    match lower_checked(program, opts) {
        Ok(p) => p,
        Err(diags) => panic!("ICE: {}", diags[0].message),
    }
}

/// CONTRACT: [`lower_with`], reporting what a checked program can still ask for that lowering
/// cannot represent yet: an instance that would hold both `null` and `undefined` in one value
/// (issue #930; sema reports the cases it can see, `undefined_args.rs`).
pub fn lower_checked(
    program: &hir::Program,
    opts: &LowerOptions,
) -> Result<vir::Program, Vec<velt_common::Diagnostic>> {
    let (p, diags) = lower::lower_program(program, opts);
    if diags.is_empty() {
        Ok(p)
    } else {
        Err(diags)
    }
}

/// [`lower_checked`], also returning the program's counted types as a seed for lowering its next
/// version (`LowerOptions::counted_seed`). For `velt dev`: a seed that names a type the next
/// version no longer needs keeps it counted (lower/boxing/seed.rs), so the next version's code
/// may differ from a lowering without the seed in representation (more counting), not in
/// behavior: what would change behavior (an `RwLock`'s exclusive `read`) is never seeded.
pub fn lower_seeded(
    program: &hir::Program,
    opts: &LowerOptions,
) -> Result<(vir::Program, CountedSeed), Vec<velt_common::Diagnostic>> {
    let lower = |opts: &LowerOptions| lower::lower_program_seeded(program, opts, true);
    let (p, diags, seed) = from_start(opts, lower, |done| done.1.is_empty());
    match diags.is_empty() {
        true => Ok((p, seed.unwrap_or_default())),
        false => Err(diags),
    }
}

/// [`lower_checked`] starting from the counted types of the program's last build
/// (`LowerOptions::counted_seed`), and the program's own for the next one. For debug builds: one
/// pass when that build counted all the program needs. What it counted beyond that stays counted
/// ([`CountedSeed::count`]), so the program may differ from the one a first build gives, in
/// what it counts and never in what it does. An empty seed says that the next build is to start from
/// nothing.
pub fn lower_started(
    program: &hir::Program,
    opts: &LowerOptions,
) -> Result<(vir::Program, CountedSeed), Vec<velt_common::Diagnostic>> {
    let (p, diags, seed) = started(program, opts);
    match diags.is_empty() {
        true => Ok((p, seed.unwrap_or_default())),
        false => Err(diags),
    }
}

/// [`lower_started`], its errors apart.
fn started(
    program: &hir::Program,
    opts: &LowerOptions,
) -> (
    vir::Program,
    Vec<velt_common::Diagnostic>,
    Option<CountedSeed>,
) {
    let lower = |opts: &LowerOptions| lower::passes::lower_program_started(program, opts);
    from_start(opts, lower, |done| done.1.is_empty())
}

/// `lower` with `opts`, and without its seed where that fails or gives something that isn't `good`.
/// The seed may be of a program that had more: views, a proxy, a lock. Lowering then needs a std
/// function the check didn't load for this one, or reports a shared type that isn't one.
fn from_start<T>(
    opts: &LowerOptions,
    lower: impl Fn(&LowerOptions) -> T,
    good: impl Fn(&T) -> bool,
) -> T {
    if opts.counted_seed.is_some() {
        let seeded = || refusing::refusing(|| lower(opts));
        match velt_common::ice::caught(seeded) {
            Ok(Ok(done)) if good(&done) => return done,
            // A debug compiler's proof that the seed's types were enough: not to be passed over.
            Ok(Err(refusal)) if lower::not_counted(&refusal) => refusing::ice(refusal.0),
            // Nor is a panic that isn't one of lowering's own (`ICE:`): the seed names something of
            // another program, and the program without it would hide that.
            Err(panic) if cfg!(debug_assertions) => std::panic::resume_unwind(panic),
            other => {
                if std::env::var_os("VELT_LOWER_PROFILE").is_some() {
                    let why = match other {
                        Ok(Err(refusal)) => refusal.0,
                        Ok(Ok(_)) => "an error".to_string(),
                        Err(_) => "an internal error".to_string(),
                    };
                    eprintln!("velt-lower: lowered again without its start: {why}");
                }
            }
        }
    }
    let cold = LowerOptions {
        counted_seed: None,
        ..*opts
    };
    lower(&cold)
}

/// [`verify`]'s checks of what isn't in one function, for a program whose functions are checked by themselves.
pub fn verify_tables(program: &vir::Program) -> Result<(), Vec<String>> {
    verify::verify_tables(program)
}

/// [`verify`] of a program that passed it before but for what is `changed` since (`velt dev`'s
/// spliced versions, `KeptLowering`).
pub fn verify_changed(program: &vir::Program, changed: &Changed) -> Result<(), Vec<String>> {
    verify::verify_changed(program, changed)
}

/// [`verify`]'s checks of `func`, function `id` of `program`, of whose other functions they read the
/// declarations: a function that is optimized and compiled by itself (`velt_opt::DebugPlan`).
pub fn verify_function(
    program: &vir::Program,
    id: vir::FuncId,
    func: &vir::Function,
) -> Result<(), Vec<String>> {
    verify::verify_function(program, id.0 as usize, func)
}

/// CONTRACT: check VIR invariants (see vir.rs header). Returns human-readable errors.
pub fn verify(program: &vir::Program) -> Result<(), Vec<String>> {
    verify::verify_program(program)
}
