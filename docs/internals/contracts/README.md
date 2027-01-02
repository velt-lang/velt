# Contracts

Contracts are the interfaces between crates. Code against them; a change to one is deliberate
and reviewed. When one must change, propose it in an issue or in your pull request (see
`CONTRIBUTING.md`), and work around it locally meanwhile where possible (a private helper).

| Contract | File | Producer → Consumer |
|---|---|---|
| Spans & diagnostics | `crates/velt_common/src/lib.rs` | everyone |
| Well-known std modules | `crates/velt_common/src/std_modules.rs`: the std modules the compiler names (`std_module!`, `std_item!`, …; docs/internals/design/std-layout.md §5) | std ↔ every compiler crate |
| Compiler hooks | `crates/velt_common/src/std_hooks.rs`: the std functions and classes the compiler calls (`std_hook!`), with their signatures (docs/internals/design/std-layout.md §10b); `hook_demand.rs`: the HIR constructs whose lowering calls a hook, and the set of hooks sema demands (`hir::Program::hooks_demanded`); `std_hooks/prebuilt.rs`: the `prebuilt` flag (a hook a build may call in its module's object, compiled once and cached, instead of loading the module; only numbers and `&string`s in, a number, `string` or `void` out, `prebuilt::scalar`, checked when the compiler is built), the entry point's symbol `velt_hook_<entry>` (`prebuilt::symbol`), and how values cross: numbers by value, a `&string` as the address of the caller's string, borrowed for the call, a `string` result through a trailing out-pointer the callee fills and the caller owns (fresh memory nothing else points at: `noalias` on both sides) | std ↔ sema, lowering; `prebuilt`: velt_common ↔ sema, veltc and the cached objects |
| AST | `crates/velt_syntax/src/ast.rs` (with `ast/blocks.rs`, `ast/type_parts.rs`, `ast/type_level.rs`, `ast/jsx.rs`, `ast/num_array.rs`: `ExprKind::NumArray`, a packed array literal of 16 or more number literals, `Expr::unpacked` giving back the `Array` it stands for) + `parse_file` (`parse_file_unpacked`: the same without packing, for the formatter; `parse_with` for the loader: `define`, ambient declarations; `encode_module`/`decode_module`: a module in a compact binary form, `AST_FORMAT` first, spans stored without their file and decoded for the file id given, a damaged value `None`). A program holds hundreds of thousands of nodes and an enum is as large as its largest variant, so what only rare kinds have is behind a `Box`, or a `Few` for a list (`ast/few.rs`); `ast/size_tests.rs` holds the sizes | frontend → sema |
| Program loader | `crates/velt_loader/src/lib.rs`: `load_program(sm, root, LoadOptions, diags) -> Result<Loaded, String>` and the resolution rules a tool must share with it (§ Program loader below) | loader → driver, language server, tests and tools that load programs as `velt build` does |
| HIR | `crates/velt_sema/src/hir/mod.rs`, `hir/intrinsic.rs`, `hir/module_state.rs`, `hir/const_array.rs` (`ExprKind::ConstArray`: an array of number literals of one number type, as the `ArrayLit` of its elements) + `hir_encodings.md` + `check`, `SourceModule` (`is_std`: loaded from the std root; `package`: the name of the package the program depends on that it was loaded from, which makes it a library like std for the analyses that report at the program's call into one (`is_dependency()`), with no privilege; drivers set both, sema never derives them from the path; `extra`, additive: a std module in the load only because a check by units, or one that loads up front what a check demands, holds it; with `CheckOptions::std_stubs` (additive) a std module the program does not load may be a stub: its path, `is_std` and file with its text, an empty `ast` and no `imports`, which std's unit on disk serves, #2943), `effects::may_change_memory` (can evaluating an expression run code that changes memory: a call other than an intrinsic, an intrinsic handed a place to modify or move, an assignment, `new`, `await`; IR lowering holds earlier operands and re-forms element addresses on it) | sema → IR |
| VIR | `crates/velt_vir/src/vir.rs` + `lower`, `verify`, `fingerprint::{Canon, Mode, Fingerprint, fingerprint, attrs_hold, is_state_layout}` (function fingerprints for `velt dev` and the cached std object; `Canon::reaches_mutable_static`); values are built with `Function::new`, `LocalDecl::new` and `Program::default()` (struct update for the rest), where a new field gets its "no information" default, an integer constant with `Const::int` (read with `Int::get`; `Const::ZERO` and `Const::ONE` in patterns) and an indirect call with `Callee::ptr`. A lowered program is the most memory a build holds, so what few statements or locals have is behind a pointer, and nothing in an operand is aligned to more than 8 bytes (a test in `vir/int.rs` holds the sizes) | IR → codegen |
| Codegen API | `crates/velt_codegen_cl/src/lib.rs` (`emit_object`, `emit_object_cached`, `emit_object_timed`, `emit_entry_object`, `host_triple`), `crates/velt_codegen_llvm/src/lib.rs` (`emit_object`, `emit_objects_timed`, `emit_objects_cached`, `emit_objects_packing` (the caller is done with the program: its functions are put away, `vir::Function::pack`, before the clang processes start), `emit_ir`, `required_features`, `host_triple`) | codegen → driver |
| Link API | `crates/velt_link/src/lib.rs` (`link`, `link_bundled`, `find_runtime_lib`, `linker_report`, `linker_identity`, `link_hook_library`, `hook_library_extension`), `velt_link::wasm::link` | tooling → driver |
| Runtime ABI | `docs/internals/contracts/rt_abi.md` + `rt_abi_async.md` | runtime ↔ IR lowering |
| CLI | `docs/internals/contracts/cli.md` | tooling ↔ golden tests |
| Manifest, lockfile, registry | `docs/internals/contracts/manifest.md` | vpm ↔ tooling, registries |
| Prebuilt C libraries of packages | `docs/internals/contracts/native_abi.md` | bundles ↔ vpm, registries, compiler, linker |
| Host builds | `docs/internals/contracts/workers.md`: `velt build --host <package>`'s output, host packages, the glue's server core, the host module `velt:worker` | glue ↔ host packages' entries, the Velt code serving through `velt:worker`, packages' host modules |
| Language semantics | https://veltlang.com/docs/reference/ + `tests/golden/**` | everyone |

## Pipeline
```
velt build main.velt
  └─ driver (veltc)
      ├─ velt_loader::load_program     main.velt + imports → SourceModules, SourceMap
      │   └─ velt_syntax::parse_with   per file      → ast::Module (+ ambient declarations;
      │                                                 parse_file for std and the formatter;
      │                                                 std's parses come from the build cache)
      ├─ velt_sema::check              whole program → hir::Program (check_with: library roots)
      ├─ velt_vir::lower_checked (+ verify)           → vir::Program (with source locations)
      │    (`velt dev`: velt_vir::lower_seeded, with LowerOptions::counted_seed: the previous
      │     version's counted types in, the new version's out; design/dev-warm-front-end.md;
      │     debug builds: velt_vir::lower_started, the last build's from the build cache;
      │     `velt check --perf`: velt_vir::lower_with_cycle_sites, the cycle-capable entries
      │     for the `perf/cycle-capable` lint, design/cycles.md "The lint")
      ├─ velt_opt::optimize                           → vir::Program (release: all passes)
      ├─ velt_codegen_cl::emit_object                 → main.o / main.obj (debug builds)
      │  or velt_codegen_llvm::emit_objects_timed     → one object per codegen unit (release)
      └─ velt_link::link  (+ velt_support archive)    → executable
```
Diagnostics from any stage are rendered with `Diagnostic::render` to stderr; exit code 1 on errors.
A `velt_common::Diagnostic` may carry a lint `code` (`Option<Box<str>>`: `perf/number-double`,
`ts-compat/bool-type`; `None` for the compiler's own) and `fixes: Vec<Fix>`
(docs/internals/design/lint-profiles.md). A `Fix` is a `title`, `edits: Vec<(Span,
String)>` (replacements, possibly in several files, applied together or not at all) and an
`applicability`: `Safe` (the program behaves the same; `velt check --fix` and editors' "fix all"
apply it), `Review` (it may change what the program does; `--fix=review`) or `Manual` (right
only under a condition the compiler cannot prove; shown, never applied by a `--fix` mode, and not
preferred in editors). `render` does not
print them; a lint adds its code as the last note (`perf(number-double)`).

## Program loader
`crates/velt_loader` loads a program: the root file and every module it needs (the prelude, the
globals loaded on demand with their `// load when` conditions and the two `// load for:` ones
(docs/internals/design/lazy-std.md says why those two stay syntactic), std, packages,
npm sources, `#name` variants), parsed, in the order sema expects. It depends on `velt_common`,
`velt_syntax`, `velt_sema` (for `SourceModule`), `vpm`, `velt_build_cache` and
`velt_toolchain`, never on veltc, VIR or a backend, so whatever must load programs exactly as
`velt build` does (velt_vir's tests, the language server, a per-package cache) can depend on it.
Its public API is kept small:
- `load_program(sm: &mut SourceMap, root: &Path, opts: LoadOptions, diags: &mut Diagnostics)
  -> Result<Loaded, String>`: `Err` only when the root cannot be read; syntax and import problems
  go into `diags`. `Loaded { modules: Vec<SourceModule>, root: usize, state: LoadState }`: the
  prelude first, then the root, its imports breadth-first, then the extra roots, then (without
  `demand_std`) the modules a check could demand.
- `load_more(sm, state: &mut LoadState, base: &[SourceModule], demanded: &[String], opts:
  &LoadOptions, diags) -> velt_sema::StdBatch`: goes on from a load with the std modules a check
  demands (canonical paths) and what they import; each must follow `std_index`'s rule. Sema calls
  it through the driver's `velt_sema::LoadFn` (design/lazy-std.md "Loading on demand").
  `demand_std_on()`: whether the environment lets a check do that. `executor_module(path)`:
  whether a std module is one of the executor in Velt's, which a load with std up front still
  leaves to `load_more`.
- `reparse(path, file, src, main) -> Option<ast::Module>`: a program's own file parsed again as
  `load_program` parses it (`velt dev`'s reload of an edit of function bodies alone); `None` when
  the load would read more from the parse than the module (ambient declarations) or on syntax
  errors, and the caller loads the program again.
- `LoadOptions` (all fields default to "none"): `demand_std` (leave what a check demands to
  `load_more`), `demand_executor` (without `demand_std`, still leave the executor's modules to
  `load_more`), `std_root`, `packages: Option<&dyn
  PackageResolver>` (implemented for `vpm::PackageGraph`), `extra_roots`, `root_source`,
  `overlay` (unsaved editor buffers), `std_root_as_std`, `test_harness`, `target`,
  `host_condition`, `check_variants`, `std_ast_cache: Option<StdAstCache { cache, compiler }>`
  (std's parses kept in the build cache; the caller names the cache and the compiler identity).
- The resolution rules tools must share with the loader: `std_root()`, `prelude_files`,
  `in_std`, `resolve_spec` → `ModuleRef`, `resolve_module`, `module_path`, and
  `PackageResolver` / `PackageImports`.
- The std index (`std_index`): `std_index::load(std_root, Option<StdAstCache>)
  -> StdIndex`, per std package (`std/<module>/`) and module: the hook table's entries it
  defines, its `extend` members as (type, member, static), its exports and imports, and the
  (a1) rule's `violations` (`ModuleIndex::in_place`). Stored per package in the build cache (kind
  `pkg-interface`, `std_index::KIND`: the first fields of a unit's interface,
  design/build-architecture.md; versioned by `std_index::FORMAT`). No build reads the stored index; `load_more` checks each module it
  serves against the (a1) rule (`std_index::violations`).

Everything else (resolution, globals, visibility, variants, the std parse cache) is private to
the crate. The same inputs give the same modules, diagnostics and order for every caller.

## Source locations (additive VIR extension)
- `vir::SrcLoc { file: u32, line: u32, col: u32 }` (1-based line, 1-based byte column).
- `vir::Program::files: Vec<String>` — source path per `FileId` (`SrcLoc::file` indexes it).
- `vir::Function::locs: Vec<Vec<Option<SrcLoc>>>` — per block, one entry per statement plus a
  last one for the terminator; empty = no information (vir.rs invariant 8, checked by `verify`).
  Helpers: `Function::loc(block, stmt)`, `term_loc(block)`, `first_loc()`.
- `velt_vir::lower_with(&hir, &LowerOptions { source_map, std_root, .. })` fills them
  (`LowerOptions` also holds `file_names`, `debug_as_shown`, `cell_checks`, `debug_info`, `target`, `shapes`,
  `no_cpu_extensions`, `counted_seed`, `jit`, `heap_hooks`, `heap_checks`, `cycle_sites` and
  `debug_report` (additive); each
  defaults to off; the driver
  calls `lower_checked`, the same with errors for what lowering cannot represent yet, see
  hir_encodings.md "Undefined"); `velt_vir::lower` keeps its signature and output (no locations).
  With a source map, compiler-emitted panics end in ` at <path>:<line>:<col>` (bounds checks,
  division by zero, `panic()`, and standard-library helpers such as `unwrap()`/`assert*` report
  their caller; a location in a standard-library file reads `std/<path below the std root>`, the
  same on every machine; `LowerOptions::file_names` names the other files, for the texts and for debug
  info (cli.md); `debug_as_shown` gives debug info the names of the texts), and an uncaught error reports
  the location of its `throw` (std's `setThrownAt`/`thrownAt`, std/lang/hooks/uncaught.velt;
  rt_abi.md "Control").
- `velt_opt` keeps `locs` aligned with every statement it moves, splits or deletes; inlined code
  keeps the callee's locations.
- Backends emit debug info exactly when the VIR has locations: the driver keeps them for debug
  builds and `-g`, and strips them for plain `--release`. LLVM: `DICompileUnit`/`DIFile`/
  `DISubprogram`/`DILocation` per statement (CodeView on Windows → PDB via `link /DEBUG`; DWARF 4
  elsewhere). Cranelift: DWARF 4 line tables (`DW_TAG_subprogram` per function and a line
  program; no types or variables) in ELF and Mach-O objects (debuggers checked on Linux; macOS
  untested), and for JIT code an in-memory ELF image per version registered through the GDB JIT
  interface (Linux; macOS untested, LLDB needs `plugin.jit-loader.gdb.enable on`); on COFF no line
  tables, and internal functions become external symbols so the PDB names them.

## Unsaturated truncation (additive VIR extension, #4315)
- `vir::Intrinsic::TruncI64 { f32 }`: an `F64` (`F32` when `f32`) truncated toward zero to an
  `I64`, unlike `Rvalue::Cast` without saturation. Exact in `i64`'s range
  (`Intrinsic::trunc_i64`); for `NaN` and out of range the target defines the value, and both
  backends give the same one for a target: `i64::MIN` on x86-64 (the bare `cvttsd2si`), the
  saturated value elsewhere. It declares no extern (vir.rs invariant 12).
- Only the hash of a number key uses it (`number_key_hash`), which needs one value within a
  process, not one value on every target: a debug (Cranelift) and a release (LLVM) build of a
  program on one machine run the same lowering.
- `velt_opt` folds and interprets it only for an operand in range; out of range the constant
  folder leaves it to run time and the reference interpreter traps (`Trap::Invalid`).

## Namespaces and call signatures (additive AST extension)
- `ItemKind::Namespace(Namespace)` (`ast/blocks.rs`): `[declare] namespace N { … }` with its
  items (type aliases, interfaces, nested namespaces; each `Item::exported` as written).
  `namespace A.B { … }` is `A` holding the exported namespace `B`. `declare global { … }` (an
  `ItemKind::Augment`) may hold namespaces too. Sema flattens them into items named `N.T`.
- `CallSig { sig: FnSig, construct, span }` (`ast/type_parts.rs`): a call signature
  `(x: T): R` / `<T>(x: T): R`, or with `construct` a construct signature `new (x: T): C`, in an
  interface or object type, as written (`sig.name` is empty; parameters keep their names, `?`
  and initializers). `InterfaceDecl::call_sigs` holds an interface's;
  `TypeExprKind::Callable { sigs, members }` is an object type with signatures (`members`: the
  `Object` or `IndexSig` of its other members). Sema gives them TypeScript's type: one
  signature alone is that function type, otherwise the intersection of the signatures and the
  members (and an interface's bases).

## Declared intrinsics (additive AST extension)
- `@intrinsic declare function name<T>(…): R;`
  ([#2203](https://github.com/velt-lang/velt/issues/2203)): an `ItemKind::ExternFn` with the
  compile-time decorator std declares in `std/lang/intrinsics/decorators.velt`, which sema finds by
  its hook role (`std_hooks`: `decorator_intrinsic`), never by name; `declare unsafe function`
  (`FnSig::is_unsafe`) only with it. Only std declares them, in `std/lang/intrinsics/`
  (`std_modules`: `lang_intrinsics`); elsewhere sema reports the declaration. A call is checked
  against the declaration and is a HIR `Call { Intrinsic(..) }` (hir_encodings.md); the name maps to
  the `Intrinsic` in `velt_sema::intrinsic_decls`, whose test fails on a declaration without a table
  entry or an entry without a declaration (docs/internals/design/std-layout.md §10).

## Weak references (additive AST extension, #3119)
- `TypeExprKind::Weak(Box<TypeExpr>)`: `weak T` in a written type (docs/internals/design/cycles.md
  "`weak T`"), the operator before a type name or `(` on the same line, binding tighter than `|`
  (`weak Node | null` is a union of `Weak(Node)` and `null`); `weak` stays a name everywhere else.
  Its meaning is sema's (`velt_sema` `weak_types`): only at the top of the type of a field or a
  variable, as the read type `T | null`. The AST encoding's version (`AST_FORMAT`) is `0x11` with
  it (variant 25). A lowered `weak` class field is `FieldDef::weak` in HIR, a lowered `weak`
  local `LocalDef::weak` and a lowered `weak` module `let` `GlobalDef::weak`, their reads
  `Intrinsic::WeakRead` (hir_encodings.md).

## Comma operator (additive AST extension, #4232)
- `ExprKind::Comma(Vec<Expr>)`: `a, b, …` with at least two operands, where the grammar has an
  `Expression` (statements, parentheses, conditions, templates); arguments, elements and
  initializers take an assignment expression, and in `a[i, j]` the commas separate keys. The AST
  encoding's version (`AST_FORMAT`) is `0x12` with it (variant 29). Sema lowers it to a HIR `Block`.

## Read-only tuple types (AST change, #4885)
- `TypeExprKind::Tuple { elems, readonly }` (it was `Tuple(Vec<TypeExpr>)`): `readonly` is whether
  `readonly` is written before the `[`. Only a tuple type with an array rest (`readonly [X,
  ...T[]]`, velt_sema `array_rest`) reads it; one of a fixed length is the same type with and
  without it. The AST encoding's version (`AST_FORMAT`) is `0x14` with it.

## Host functions (additive AST, HIR and VIR extension, #1735)
- Decorators (`ast.rs`, https://github.com/velt-lang/velt/issues/2203): `Decorator { expr, span }`
  on `FnSig`, `Param`, `Field`, `TypeDecl` and `EnumDecl` (`decorators`, empty without any), and
  `FnSig::is_decorator` for `declare decorator function name(…): Target;`, where `Target` says where
  it may be used (`FunctionDecorator`, `MethodDecorator`, `TypeDecorator`, `FieldDecorator`,
  `ParamDecorator`, a union of them, `Repeatable<…>` around them). Those names mean this only there.
  A function's decorators are on its implementation's `FnSig`, wherever they are written among its
  overloads. `Method::is_property` marks the getter and setter of an abstract property (`abstract x:
  T;`), whose decorators are a field's. Sema records the uses in `Program::decorators`
  (hir_encodings.md "Decorators") and `DefKind::Decorator` names the declarations for editors.
- `FnSig::host: Option<HostModule { module, span }>` (`ast.rs`): `declare host("<module>")
  function name(…): R;`, an `ItemKind::ExternFn` like `declare c("lib") function` (`host` is a
  word only between `declare` and `(`). Any module may declare one
  (https://veltlang.com/docs/reference/host-functions/).
- `hir::ExternFnDef::host: Option<HostImport { module, params: Vec<HostTy>, ret: HostTy }>`
  (`hir/extern_fn.rs`): a function the JS host provides, the WebAssembly import
  `module`.`symbol`, with what crosses per parameter and for the result (`HostTy`: an integer,
  `F64`, `Bool`, `Str`, `Bytes { readonly }`, `Ref { nullable }` for std's `HostRef`, `Void`). Not
  an extern of the link: sema has checked the types, and every declaration of one import has the
  same ones. Calls pass `u8[]` parameters `BorrowMut` and take views of bytes there, as for
  C functions (hir_encodings.md).
- `vir::ExternFn::host: Option<HostImport { module, name, params: Vec<HostValue>, ret }>`
  (`vir/host.rs`): the extern is that import, not a link symbol; its `symbol` only names it in
  the object. The extern's signature per value and the manifest the glue reads (the custom
  section `velt.host`, a line per import) are in `vir/host.rs`. Lowering makes one only for
  `wasm32-unknown-unknown`; on any other target a reachable call is an error, as for a C
  function the target can't call. The LLVM backend declares it with `wasm-import-module` /
  `wasm-import-name` and writes the manifest; other backends never see one.
- Async host functions (#1737): `declare host("m") async function f(…): Promise<T>` has
  `ExternFnDef::is_async` with `host` (`HostImport::ret` is what `T` crosses as) and `ret`
  `Promise<T, IoError>`; `vir::HostImport::is_async` (additive) marks its import, which returns
  the `u32` id of the JS promise (manifest result `async:<type>`). Its call is the import, the
  leaf `schedHostPromise` (std's `schedHostPromise` on the executor in Velt) and std's hook
  awaiting it (rt_abi_async.md §1.4), whose
  `HostSettled<W>`, `hostAwait<T>`, `hostAwaitVoid`, `hostAwaitRef` and `hostAwaitRefOrNull`
  (std/host/promise.velt) are `std_hooks` entries; the global std/prelude/global/host_async.velt
  loads them for a module declaring one. On JS hosts `velt_main` hands `main`'s root to
  `schedHostMain` (std's `schedHostMain`, std/lang/hooks/sched_host.velt) with the code
  after it (VIR `Work::MainFinish`) instead of blocking on it (rt_abi_async.md §2.5).
- C pointers (#3094, docs/internals/design/c-ffi.md "As built" 11): `hir::TyKind::Ptr(T)` is
  velt/ffi's `Ptr<T>`, resolved from std's declaration through the `std_hooks` entry kind
  `type_kind` (`ffi_ptr_type`); it lowers to `Ty::Ptr` with the null niche, so `Ptr<T> | null`
  is one word with 0 for `null`. `hir::CTy::OutPtr` is removed (`Out<Ptr<T> | null>` is a
  `T **`, `CTy::Out`); the `std_hooks` rows `ffi_ptr_of`, `ffi_ptr_or_null`, `ffi_ptr_address`
  and `ffi_ptr_address_or_zero` are removed; `Intrinsic::PtrAtomic*` are `AddressAtomic*`,
  taking an address, and `PtrFromAddress` / `PtrToAddress` are added. VIR types are unchanged.
  A C struct's field may be a pointer (#3094 pull request 3), its aggregate C's layout on the
  64-bit targets (lowering checks it); `Intrinsic::PtrRead` / `PtrWrite` (additive) are
  velt/ffi's `Ptr.read` and `Ptr.write`, a read checking the element's non-null pointers.
  `CheckOptions::wasm32` (additive) tells sema the target is wasm32, where they refuse a type
  holding a pointer, `usize` or `isize`.
  `Out<T>` takes a C struct `T` too (#2187): velt/ffi's `Out` keeps the value in a private
  field `held`, whose address a call passes (`c_call.rs`), and `value` is a getter through
  `Intrinsic::CArrived` (additive), which checks the value's non-null pointers where it is read.
  `hir::CTy::Ref { nullable }` (additive) is a `Ref<S>` parameter (velt/ffi's alias of a C
  struct `S`, `velt_common` std module `ffi_ref`, additive): the address of a copy of the struct,
  borrowed for the call, `NULL` for `null` when `nullable`; a plain `Ptr` in VIR.
  `hir::CTy::Buf` takes an array of C structs too (#2187): `readonly S[]` / `S[]`, the first
  element's address, as for an array of numbers.
  C function pointers (#2187 step 5, c-ffi.md "Function pointers"): `TyKind::Ptr(F)` with `F` a
  `TyKind::FnPtr` is velt/ffi's `CFunction<F>` (`std_hooks` `ffi_c_function_type`, std module
  `ffi_c_function`, additive), a C pointer like any other (`CTy::Ptr`, `Ty::Ptr`).
  `Intrinsic::CFunctionOf` (additive; one argument, the `FnRef` or capture-less `Closure` it
  converts, not evaluated) is the address of the C function lowering builds for it
  (`Work::CThunk`); `Intrinsic::CFunctionCall` (additive; the pointer, then `F`'s arguments) is a
  call through one (`vir::Callee::Ptr`). No VIR type changes.
  `NativeCallback<F>` (#2187 step 5, c-ffi.md "Native callbacks"): sema makes `new
  NativeCallback<F>(closure)` a call of std's `nativeCallbackOf<F, C>` (`std_hooks`
  `ffi_native_callback_of`), whose first two arguments are `Intrinsic::NativeCallbackTrampoline`
  and `NativeCallbackDrain` (additive; args: the closure held in a temporary, read for its type
  only, and the `Lit::Int` position of `F`'s `CallbackContext`), the addresses lowering builds
  (`Work::CTrampoline`, `Work::CDrain`) as `usize`. The lowered hooks `ffi_callback_enter`,
  `ffi_callback_leave` and `ffi_callback_publish` (std/ffi/callback_slots.velt) are what a
  trampoline calls.
- C structs by value (#2187 layer 3, docs/internals/design/c-ffi.md "C structs"): `hir::CTy::Struct`
  (additive) is a `declare c struct` parameter or result, the declaration's type naming which.
  `vir::ExternFn::c_abi` (additive, `None` for every other extern) is the target's C calling
  convention's classification (`velt_vir::c_struct_abi`): a struct in registers is already its
  `I64`/`F64` eightbytes or an AAPCS64 HFA's `F32`/`F64` fields as parameters (after zeros
  that use up the registers a struct on the AAPCS64 stack leaves), and a struct passed by
  reference (Win64, AAPCS64 over 16 bytes) a plain `Ptr` parameter to a copy; `CParam::ByVal` is a `Ptr` to a copy passed on the stack (LLVM
  `byval`, Cranelift `StructArgument`), `CParam::Sret` the first parameter, a `Ptr` to the
  result's slot (`sret`, `StructReturn`), with `ret` `Unit`; `CRet::Words` makes `ret` an `Agg` of
  one to four scalar words of one size, packed, the only `Agg` an extern signature may have (invariant 2
  otherwise), which the call's destination receives whole. The verifier checks each.
  `vir::Function::c_abi` (additive, `None` for every other function) is the same for an
  `@export` function taking or returning C structs (`hir::CTy::Struct` in `hir::CExport`): its
  parameters are a struct's words, its `ByVal` copy's pointer or its `Sret` slot as a call of it
  passes them, and a `CRet::Words` result is an `Agg` its `Return` gives whole (LLVM a `{ a, b }`
  result, Cranelift a return per word).
- Variadic C functions (#2187, docs/internals/design/c-ffi.md "Variadic functions"):
  `hir::CImport::variadic` (additive) marks a `declare c` function ending with `...args:
  CVarArgs`; its `CImport::params` and `ExternFnDef::params` are the fixed parameters, and a
  call's `args` are those followed by the variadic arguments (integers, `f32`, `f64`, `bool`,
  `Ptr<T>`, `Ptr<T> | null`, `null`). `vir::ExternFn::variadic` (additive) marks the extern:
  `params` are the fixed ones, and a call passes further scalars of type `I32`, `U32`, `I64`,
  `U64`, `F64` or `Ptr`, C's default argument promotions done (the verifier checks both).
  Backends call it with the target's variadic convention. A call passing a C struct among the
  variadic arguments (`hir::CTy::Struct` there too) calls an extern of its own shape, with the
  function's symbol: `vir::CAbi::fixed` (additive, `None` for every other extern) is how many of
  its `params` are the declared ones, and `params`/`c_abi.params` cover every argument of the
  call, struct words expanded as the target's variadic convention passes them (an `F32` word, or
  a `ByVal` pointer, among them). Backends declare the symbol once, with its fixed parameters.
- The C library: std's functions of the C library are `declare c("c")` declarations
  (std/fs/fd/posix.velt), guarded by std's Velt wrappers; the compiler keeps no table of them.
  velt_vir's `c_abi` gives `errno`'s accessor per target (`errno_source`), `host_triple` and
  `base_name`. `lastOsError()` is std's
  `ThreadLocal` `OS_ERROR` (std/os/rt.velt), which lowering stores `errno` into after a
  `declare c("c", { errno: true })` call (`c_abi::ERRNO_SLOT`; on Windows the C runtime's
  `_errno()`, and `GetLastError()` for another library).
- std's own host functions (#1785): the import modules `velt:fetch`
  (std/net/http/fetch/client/transport/js_host.velt), `fetch`'s transport on JS hosts, and
  `velt:random` (std/lang/random/os_js.velt), the random bytes of `Math.random()`'s seed,
  velt/crypto and UUIDs, and `velt:clock`
  (std/lang/hooks/clock_js.velt), `Date.now()`'s and `performance.now()`'s clocks, which the glue
  provides itself (rt_abi.md "Host values").

## Who owns what
| Area | Crates / files |
|---|---|
| maintainers | contracts above, `tests/golden/**`, `CLAUDE.md`, `docs/**`, root `Cargo.toml` |
| frontend | `crates/velt_syntax` (except `ast.rs`) |
| semantics | `crates/velt_sema` (except `hir/`) |
| ir | `crates/velt_vir` (except `vir.rs` data types — `Display` impl may be improved) |
| optimizer | `crates/velt_opt` |
| codegen | `crates/velt_codegen_cl`, `crates/velt_codegen_llvm` |
| runtime | `std/**`, `crates/velt_support` |
| tooling | `crates/veltc` (except `tests/golden.rs`), `crates/velt_loader`, `crates/velt_link`, `crates/vpm`, `crates/velt_build_cache`, `crates/velt_toolchain`, `crates/velt_doc`, `crates/velt_tscompat`, `crates/velt_lint`, `crates/velt_js`, `crates/velt_lsp`, `crates/velt_fmt`, `crates/xtask` |
| the CLI and package manager | `packages/velt-cli`, `packages/vpm`, `packages/velt-launcher`, `packages/registry-server`, `packages/registry-core` |
| packages | the rest of `packages/**` |
| the archive programs link | `crates/velt_support` |

## SIMD (additive VIR and HIR extension)
- `vir::Ty::V128`: a 128-bit vector, a scalar (registers, signatures) of 16 bytes aligned to 8
  (`Ty::scalar_align`). Only moved, loaded and stored; its one constant is `Const::ZERO`;
  `Rvalue::Unary`, `Binary` and `Cast` on it are rejected by `verify`. Operations are calls of
  `velt_simd_*` externs, which backends emit inline (`velt_vir::simd`, rt_abi.md "SIMD").
- `hir::TyKind::Simd(SimdTy)`: the vector and mask types; Copy, no drop, not equatable.

## Intrinsics (additive VIR extension)
- `vir::Rvalue::Intrinsic(Intrinsic, Vec<Operand>)` and `vir::Intrinsic` (#1981; vir.rs
  invariant 12): a pure operation the compiler knows, as a statement instead of a call: it reads
  only its operands and touches no memory, so passes may fold, move, duplicate or delete it like
  arithmetic. `Intrinsic::signature` gives operand and result types, `Intrinsic::name` its
  spelling in dumps (`math.sqrt(_3)`). `verify` checks the types.
- `Intrinsic::Math(MathOp)` (`velt_vir::math`): means exactly the call of the runtime function
  `MathOp::symbol`, which the program must declare (checked by `verify`); backends emit it
  inline as they do the call, and call that function for `pow` and ToInt32's cold path.
  Lowering emits every call of a math operation's runtime function in this form (`call` in
  `lower/cfg.rs`), and `verify` rejects a direct call of one, so passes and backends know math
  operations in this form only (an indirect call through the function's address is an
  ordinary call). `velt_opt`'s `constfold` evaluates it on
  constants (`MathOp::eval`) and `numrep` narrows through it; the interpreters run it as the
  call.

## Parameter attributes (additive VIR extension)
- `vir::Function::param_attrs: Vec<ParamAttrs>` — empty (no information) or one entry per param
  (checked by `verify`); `ParamAttrs` (`noalias`, `readonly`, `frozen`, `nonnull`,
  `dereferenceable: u64`), only on `Ptr` params. `Function::param_attr(i)` tolerates the empty list.
- Invariant (vir.rs 9): set only where sema's exclusivity guarantees hold, and every caller
  upholds them. Lowering sets them on user functions: `BorrowMut` (inferred-modified) aggregate
  other than `string` (or class `this` borrowed mutably) → `noalias`; `Borrow` aggregate → `readonly` (not for
  values holding a `Mutex` inline, nor params the body modifies — `LocalDef::mutable`, e.g.
  closure params); the same `Borrow` params → `frozen` also when the value holds an `Atomic`
  (nothing changes the pointee during the call but atomics' words, which only `velt_atomic_*`
  calls access); neither `noalias` nor `frozen` for a type whose values module state can reach
  (a module-level `const` / `let`, a `static` field or an imported module's variable may hold
  the argument, and a callee may write it through that variable; `readonly` still holds, as it
  covers only writes through the param); aggregate / `Result` out-pointer → `noalias`; all of
  these `nonnull` + `dereferenceable(size)`.
- `velt_opt` keeps them on clones/specializations (inlined bodies simply lose them) and uses
  `noalias` and `frozen` for redundant-load elimination; LLVM emits them as parameter
  attributes (`frozen` has no LLVM counterpart); Cranelift ignores them.

## Pointer arguments
- A callee only borrows a `Ptr` argument for the duration of the call: it carries the
  argument's address, or one computed from it, out of the call only through a `Ptr` result,
  never by storing it in memory (module state, memory it was given, an aggregate it returns
  through its out-pointer). Both backends rely on this to let locals share stack slots
  (`velt_vir::slots`: `velt_codegen_cl` `function/slots`, `velt_codegen_llvm`
  `function/lifetimes.rs`): a local whose address a call receives is live up to the call, or up
  to the last use of a `Ptr` the call returns.
- A function's out-pointer (its last param, which lowering names `ret.out`) points to memory
  the caller has not initialized: the callee writes its whole result there before it reads it,
  so a call that passes `&x` there writes all of `x` (lowering passes a local of the result's type).

## Cold functions (additive VIR extension)
- `vir::Function::cold: bool` — no call of the function returns normally: its declared result
  is `never` (it panics, throws, exits or loops forever). False promises nothing; `Function::new`
  sets it false. Set by lowering on every `never` function instance; `velt_opt` keeps it on
  clones.
- A call of one that throws (its result through an out-pointer) is followed, as for any
  throwing callee, by a branch on the result's tag; the Ok side of that branch is
  `Unreachable`, so the code after the call is the error path only.
- `velt_opt` never inlines a cold function (and `cold_calls` makes a function's calls of one a
  single call); the LLVM backend marks it `cold noinline` (as it does the helpers that never return,
  such as `_Goob_u64`); Cranelift ignores it.

## Functions C calls (additive VIR extension)
- `vir::Function::stops_unwind: bool`: the function lowering builds for an `@export("c_name")`
  (`hir::Program::c_exports`, #2203), with `Linkage::Export`, the symbol `c_name` and the C
  signature, on every native target. An unwind started below it must not pass it into C: the
  process aborts. LLVM makes its calls `invoke`s whose landing pad calls `abort` (personality
  `__gcc_personality_v0` on macOS, the module's own on Linux; on Windows
  a `cleanuppad` under `__C_specific_handler`), and gives its
  `i8`/`i16`/`bool` parameters no `signext`/`zeroext`; Cranelift gives it no unwind entry, except
  on Windows (its unwinder takes such a function for a leaf; c-ffi.md "Exported functions").
  `Function::new` sets `false`.

- `hir::Program::c_callbacks: bool` (additive): the program's own code (not std's) has an
  `@export`, converts a function to a `CFunction<F>` or makes a `NativeCallback` (#2187). Lowering then publishes the calling
  thread's output before each of a package's C calls (the hook `publish_output`), so a C thread
  that ends the process meanwhile finds it; `false` leaves programs without callbacks as before.

## Inlining decorators (additive VIR extension)
- `vir::Function::inline: vir::Inline` (`Default`, `Always`, `Never`): a std function's or method's
  decorator `@inline` (`Always`) or `@noInline` (`Never`, #1884), declared in
  `std/lang/intrinsics/decorators.velt` and found by their hook roles (`std_hooks`:
  `decorator_inline`, `decorator_no_inline`) in `hir::Program::decorators` (#2203). One field, so
  "both" cannot be represented. Sema rejects both on one function, either on a `declare function`, a
  generator or an async function (whose body lowering compiles into a resume function), and
  `@inline` on a function on a cycle of direct calls. `Function::new` sets `Default`; lowering sets
  it from the decorators; `velt_opt` keeps it on clones.
- `velt_opt`'s inliner inlines an `Always` function at every direct call site, whatever its
  size and the caller's, without charging the program's growth budget (the recursion and
  gated-target rules still apply), and never inlines a `Never` one. A debug build runs only the
  inlining of std's trivial forwarders (`inline::std_forwarders`), which skips `Never` functions
  and does not honour `Always`: debug code keeps its calls, so a debugger steps into them.
- The LLVM backend marks `Always` `alwaysinline` and `Never` `noinline` (not `cold`); a
  function that never returns stays `cold noinline` whatever its marker. Cranelift ignores the
  field.
- `vir::Function::rare: bool`: the decorator `@cold` (`std_hooks` `decorator_cold`): calls of the
  function are rare, though they return. It is not `Function::cold`, which says no call returns
  normally and lets `velt_opt` end a call of it with `Unreachable`; nothing may assume that of a
  `rare` one. Sema rejects `@cold` with `@inline`, and where it rejects `@inline` (a `declare
  function`, an abstract method, a generator, an async function); `@cold @noInline` is allowed.
  `velt_opt`'s inliner inlines a `rare` function only where it is trivial; the LLVM backend marks
  it `cold` (`cold noinline` with `Never`, or where it would be `noinline` for its size).
  Cranelift ignores it. `Function::new` sets `false`; lowering sets it from the decorators;
  `velt_opt` keeps it on clones.
- `vir::Function::inline_calls: Vec<FuncId>` (#4304): a call-site hint, the functions whose
  direct calls in this body a backend should inline. Lowering sets it on the poll function of an
  async function for the polls of an inline `Promise.all`'s children (`async_fn/all_child.rs`
  `poll_unless_done`): each child is polled at its element and at the join, two call sites where
  there was one, which put the child over LLVM's once-called bonus. `Function::new` sets it
  empty; `velt_opt` keeps it on clones, adds a function's hints to each caller its inliner
  splices it into (the calls it brings are the same join's), drops once inlining is done every
  hint of a callee that functions hint for more than one join (`inline::hints::settle`: two
  functions that each join it, or copies of both in one), renumbers it in `dead_funcs`, and
  at the end of `optimize` (`inline::hints::check`) keeps a hint only for a callee other than
  the function itself that only functions hinting it call (only the hinting function, where no
  inlining ran), whose address is not taken, with internal linkage, not `Never`, and no larger
  than the inliner's once-called limit. The LLVM backend's inlining model
  (`inlining::Caps`) marks each hinted call that fits the caller's size limit `alwaysinline` at
  the call site and counts its size into the caller; one that doesn't fit is `noinline` like any
  other kept call. The std object cache's fingerprint includes the hints. Cranelift ignores
  them.

## Debug variables (additive VIR extension)
- `vir::Program::debug_types: Vec<DebugTy>` and `vir::LocalDecl::debug: Option<Box<LocalDebug>>`
  (vir/debug.rs): which source variable a local holds (declaration, end of its scope, debug
  type, held by reference, param) and how each source type is laid out, in terms of existing
  aggregates (fields are VIR field indexes; a local's own VIR type gives the encoding of a scalar
  or of an enum without payloads, which may be narrower than its natural one).
- Filled only by `velt_vir::lower_with` with `LowerOptions::debug_info`, which the driver sets for
  debug builds made for debugging (`velt build`, `velt dev --exe`; not `velt run` or `velt test`);
  empty otherwise. Invariant (vir.rs 10): every reference resolves (checked by `verify`).
- `velt_opt`: dead-code elimination keeps described locals; `numrep` moves a description to
  the narrowed local; inlined locals lose theirs. Backends turn them into debugger variables
  or ignore them.

## Imported functions (additive VIR extension)
- `vir::Linkage::Import` (vir.rs invariant 11; #1728, design/std-object.md): a function defined
  in another object of the same executable, such as the cached std object. It has no blocks (a
  declaration; the only functions without an entry block) or a body kept only for `velt_opt` to
  inline; the printer shows a declaration as `fn#<i> import <symbol>(<params>) -> <ret>`.
- Backends declare it under its symbol and never emit its body: LLVM `declare hidden` with its
  param attributes, in every codegen unit that refers to it (no unit defines or copies it);
  Cranelift a `Linkage::Import` function.
- `velt_opt`: treated as `Export` for anything that rewrites a signature, param attributes or caller
  assumptions (`numrep` param facts, the inline-once rule, specializations); a pass may clone one
  only when its body is kept, and the clone is the program's own `Internal` function.
  `keys::disambiguate` never renames an `Import` symbol.
- A body-less `Import` is opaque to every pass (#1862): it may write through any pointer it is
  given and call back; per-function passes skip it.
- **A declared entry** (#1728): code compiled on its own to link into a program (the std
  cache, cli.md "Std cache") declares `velt_main` (`Import`, `() -> I32`) instead of defining
  it; verification accepts that (vir.rs invariant 5). A program still defines it.

## Lowering's own writable words (additive VIR extension)
- `vir::StaticData::mutable` (#4320): besides a static atomic's word, lowering may make a one-word
  writable static of its own, with a fixed id and no relocations, which code reads and writes only
  through the `velt_atomic_*` externs, as a static atomic's. The one so far holds the address of
  the immortal `undefined` box of the arrays a constructor leaves unset (velt_vir
  `lower/undefined_array.rs`), stored first thing in `velt_main`.

## Named statics (additive VIR extension)
- `vir::StaticData::symbol` and `::linkage` (vir.rs invariant 13; #2189, design/std-object.md "The
  std cache"): a static is private to the program's objects (`Internal`, no symbol) unless it is
  `Export` (defined here, visible to the link's other objects under its symbol) or `Import` (defined
  by another object under its symbol; its `bytes`, `relocs` and `mutable` are its contents there,
  for reading only). Symbols are unique among the program's statics, functions and externs, and an
  `Import` static's relocations name only `Export`/`Import` functions and statics or externs (both
  checked by `verify`).
- Backends: LLVM emits a named static under its symbol, `hidden` (`Export`) or
  `available_externally hidden` (`Import`), in every unit that refers to it, as units already
  share statics under `.s<n>`; Cranelift declares it as `Hidden` or `Import` data under its
  symbol and defines only the `Export` one.
- `fingerprint` (both modes) prints a named static's symbol and linkage with its contents.
- Lowering never names a static; only the std cache does (release builds with
  `VELT_STD_OBJECT` set to `1` or `noinline`, and debug builds that find objects in
  it); without it every static is `Internal`.
