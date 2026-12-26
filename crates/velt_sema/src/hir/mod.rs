//! HIR: fully name-resolved, type-checked, ownership-annotated program. Produced by `velt_sema::check`, consumed
//! by `velt_vir::lower`. CONTRACT FILE — maintainer-owned (see docs/internals/contracts/README.md).
//!
//! Sections marked "M1" are frozen. Sections marked "M2+ draft" exist so downstream code can be
//! written against them, but they may still change at a milestone boundary.
//!
//! Desugarings sema performs (so lowering never sees them):
//! - Template literals → `Intrinsic::StrConcat` / `Intrinsic::ToString` calls.
//! - C-style `for` → `Block { init; While { cond, body, step } }`.
//! - `do { } while (c)` → `While { cond: true, body: { body; if (!c) break; } }`, or, when the body
//!   contains a `continue` targeting this loop, `While { cond: true, body, step: Some({ if (!c) break; }) }`
//!   — so lowering must support `break` inside `step` (it targets the same loop).
//! - `++x` as a value → `Block { [CompoundAssign], value: Local(x) }`; `x++` as a value →
//!   `Block { [Let tmp = x; CompoundAssign], value: Local(tmp) }`.
//! - Assignment places are `Local(id, UseMode::BorrowMut)` (a write, not a read).
//! - `StrConcat`/`ToString` operands may be owned temporaries; lowering drops them after the call.
//! - Values are shared (semantics stage 2): a place of a shared value (`Ctx::is_shared_value`:
//!   strings, objects, arrays, maps, closures) is never left moved-from where it is used again or
//!   cannot be moved from (borrowed params, fields of classes, array / `for...of` elements); such
//!   uses are `Intrinsic::Share` calls (a count increment at most, hir_encodings.md "Sharing")
//!   or `Capture::share` captures. Moves remain where the source is dead (no count traffic).
//! - Compound assignment on locals/fields stays as `CompoundAssign` (place evaluated once).
//! - `x++`/`x--` → `CompoundAssign` (+ value read for postfix via a temp `Let`).
//! - Ternary `c ? a : b` → `ExprKind::If`.
//! - Implicit `return` of `Unit` at end of `void` functions is NOT inserted; lowering handles it.
//!
//! M2/M3 encodings (classes, vtables, interfaces, closures, errors, async, …) are specified in
//! `docs/internals/contracts/hir_encodings.md` — part of this contract.

mod const_array;
mod decorators;
mod extern_fn;
mod fields;
mod fresh;
mod impl_bound;
mod interface_enum;
mod intrinsic;
mod local_def;
mod modes;
mod module_state;
mod nothing;
mod numeric;
mod object_views;
mod ops;
mod pattern;
pub mod set_flags;
pub mod spread_lit;
mod stmt;
mod table;
mod ty_op;

use std::collections::{HashMap, HashSet};

use velt_common::Span;

pub use const_array::{ConstArray, ConstElem};
pub use decorators::{CExport, ConstTree, Decorator, DecoratorTarget};
pub use extern_fn::{CImport, CTy, ExternFnDef, HostImport, HostTy};
pub use fields::{AccessorDef, DynMember, DynMemberKind, FieldDef, FieldInit};
pub use fresh::{FnShape, FnWrapped, FreshClosure};
pub use impl_bound::{ImplBound, ImplDef};
pub use interface_enum::{EnumDef, InterfaceDef, InterfaceMethodDef, VariantDef};
pub use intrinsic::Intrinsic;
pub use local_def::LocalDef;
pub use modes::{failed_assertion, failed_conversion, Conversion, PassMode, ThisUse, UseMode};
pub use module_state::{is_made, CConst, CGlobal, CValue, GlobalDef, ModuleState};
pub use nothing::Nothing;
pub use numeric::{
    arch_check, cpu_check, cpu_check_call, CpuTarget, CpuTargets, FloatTy, IntTy, SimdTy,
};
pub use object_views::ObjectViews;
pub use ops::{BinOp, Lit, LitValue, LogicOp, UnOp};
pub use pattern::{Arm, Pat, PatKind};
pub use stmt::{Block, Stmt, StmtKind};
pub use table::{Mentions, TyTable};
pub use ty_op::TyOp;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DefId(pub u32);

/// Index into `Body::locals` of the enclosing function.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct LocalId(pub u32);

/// Index into `TyTable`. Types are interned: equal types ⇔ equal ids.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TyId(pub u32);

// ───────────────────────────── Types (M1) ─────────────────────────────

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum TyKind {
    // M1
    Int(IntTy),
    Float(FloatTy),
    Bool,
    /// Owned UTF-8 string, rt layout `VeltStr { ptr, len, cap }` (see rt_abi.md).
    Str,
    /// `void`
    Unit,
    /// Type of `return`/`break`/`throw`/panicking expressions.
    Never,
    /// Placeholder after a reported type error; lowering never sees it (check fails first).
    Error,
    // M2+ draft
    /// Instance of a struct/class/enum (`DefId` points at `Def::Adt`/`Def::Enum`) with type args.
    Adt(DefId, Vec<TyId>),
    Array(TyId),
    Map(TyId, TyId),
    Tuple(Vec<TyId>),
    /// `T | null`, `T | undefined` or `T | null | undefined` (which nothings: `Nothing`).
    Option(TyId, Nothing),
    /// Lowering-internal `Result<ret, E>` ABI of throwing functions (sema never produces it).
    Result(TyId, TyId),
    /// `Promise<T, E>`: resolves to `T` or rejects with `E` (`Never`: never rejects).
    Promise(TyId, TyId),
    /// `shared<T>` — atomically reference counted.
    Shared(TyId),
    /// Function value (closure or named function, hir_encodings.md); may throw `throws`.
    FnPtr {
        params: Vec<TyId>,
        ret: TyId,
        throws: TyId,
        /// The last parameter is a rest parameter (`(...xs: T[]) => R`; hir_encodings.md).
        rest: bool,
    },
    /// Closure value: unique type per closure expression (`DefId` of its `Def::Fn`).
    Closure(DefId),
    /// Generic parameter #n of the enclosing generic definition.
    Param(u32),
    /// Interface value (`Named` used as a type): fat pointer (data, vtable). M2.
    Dyn(DefId, Vec<TyId>),
    /// Literal type (`"circle"`, `42`, `true`; see hir_encodings.md "Literal types"): its only
    /// value is `LitValue`. Zero-sized: a value carries no bits (like `Unit`).
    Literal(LitValue),
    /// `symbol`: Copy, the address of a symbol record (rt_abi.md "Symbols"), compared by identity.
    Symbol,
    /// `Ptr<T>` (velt/ffi, #3094): a C pointer to a `T`, Copy, never counted, compared by
    /// address. One machine word, never `NULL`: `Ptr<T> | null` is the same word with 0 as `null`
    /// (lowering's null niche). The pointee is checked where it is concrete (`c_sig::c_pointee`).
    Ptr(TyId),
    /// A SIMD vector or mask: Copy, 16 bytes.
    Simd(SimdTy),
    /// A type operator that can't be evaluated yet because an argument it inspects is still a
    /// type parameter (docs/internals/design/deferred-types.md, #934 phase 2). Only in generic
    /// definitions: once its arguments are concrete, sema reduces it, and lowering replaces it by
    /// its entry in `Program::type_ops`.
    Op(TyOp, Vec<TyId>),
}

// ─────────────────────────── Program & defs ───────────────────────────

/// How a program calls a function of std that a prebuilt object the build links defines
/// (`Program::entries`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Entry {
    /// A plain function (`velt_obj_…`).
    Plain,
    /// One that takes its caller's site as its last parameter.
    Sites,
    /// A prebuilt hook (`velt_hook_…`), in a check by units, whose std has the hook itself.
    Hook,
}

#[derive(Clone, Debug)]
pub struct Program {
    pub types: TyTable,
    /// Indexed by `DefId`.
    pub defs: Vec<Def>,
    /// The user's `main` (M1: `function main(): void | i32`; M3: may be async). `None` only for
    /// a library root checked with `require_main: false` (`velt check`); lowering needs `Some`.
    pub entry: Option<DefId>,
    /// Interface implementations (M2): which concrete type implements which interface, with
    /// the method defs in `InterfaceDef::methods` order (defaults already substituted).
    pub impls: Vec<ImplDef>,
    /// The anonymous object def of each concrete shape (per field, in order: name, type,
    /// `optional`, `presence`) that lowering sees: no type parameters, and none replaced by a
    /// twin before lowering (readonly erasure). Lowering maps every instance of a generic
    /// anonymous def onto these, so one shape is one type (velt_vir `Cx::canon`).
    pub anon_shapes: HashMap<Vec<(String, TyId, bool, bool)>, DefId>,
    /// The concrete union def of each member list after readonly erasure (deduplicated, sorted
    /// by type id), for generic unions and unions erasure made alike (velt_vir `Cx::canon`).
    pub union_shapes: HashMap<Vec<TyId>, DefId>,
    /// Object types lowering counts from its first pass (hir_encodings.md "Sharing").
    pub counted_objects: Vec<TyId>,
    /// The object types (`Def::Adt`) some field of which is assigned somewhere in the program
    /// (`x.f = …`, `x.f += …`): two references to one value must see the same fields, so sharing
    /// one needs one counted object (hir_encodings.md "Sharing"); a share of another may copy it
    /// field by field. A fact of the whole program, kept out of the definitions so a definition's
    /// checked form doesn't depend on what else the program does (#2943).
    pub assigned_objects: HashSet<DefId>,
    /// The class fields (class, field index) that may hold nothing when read: `this` escapes a
    /// constructor before it assigns them (velt_sema `ctor_reads`). Only fields of a class
    /// instance, `Map`, function or type parameter, listed for every subclass too. Lowering
    /// tests the slot at every read, and stops with a `TypeError` where it holds nothing (a
    /// type parameter only where it is one of those types); stores aren't tested. Additive.
    pub unset_fields: HashSet<(DefId, u32)>,
    /// Closures lent to a callee that may keep them (velt_sema `ownership/kept_closures.rs`): where
    /// functions are compared, all it keeps of one is one function (#1417). Additive.
    pub kept_closures: HashSet<DefId>,
    /// The object types (`Def::Adt`) whose values may be frozen at run time (#2623): a type `Object.freeze`
    /// is given a value of that the program writes, or whose values reach `Object.isFrozen`, and the types
    /// sharing its storage (`same_layout`). Each is a counted object (hir_encodings.md "Sharing") with a
    /// frozen mark in its count word (rt_abi.md "Counted objects", `RC_FROZEN`), set by `Intrinsic::Freeze`
    /// and read by `Intrinsic::IsFrozen`; sema checks each field write `o.f = v` of one against the mark.
    /// It may be weak-capable (its weak release masks the mark), never lock-set. A fact of the whole
    /// program, kept out of the definitions (#2943).
    pub freezable: HashSet<DefId>,
    /// The classes the program calls `x[Symbol.dispose]()` on (`body/expr/dispose_call.rs`).
    pub disposed_explicitly: HashSet<DefId>,
    /// The closures that change what they captured, and the classes' `clone()`s that may change
    /// their object (all but the standard library's that don't). Made when the program puts a
    /// function in `shared(...)` (`crate::ownership::local_async::record`): each call of one runs
    /// on a copy of what it captured, so a change would be lost, and the many-threads check panics
    /// on it (velt_vir glue/many.rs). A fact of the whole program (it follows the program's
    /// fields), kept out of the definitions (#2943).
    pub changes_held: HashSet<DefId>,
    /// Closures that change what they captured, each with the variables it changes and the first
    /// place it does (none, for one that only calls a closure that does). The check keeps such a
    /// closure on the task that made it wherever it sees it cross; on a way it doesn't follow (a
    /// value thrown out of a task, a store through a type an object is seen as), the transfer to the
    /// other task reports one that is still held there, or whose variable is (velt_vir
    /// glue/closure_left.rs). `false`: a plain closure of a library, or of a program in which
    /// nothing leaves its task, only reported with an async one that changes something through it.
    pub closure_changes: HashMap<DefId, (bool, Vec<(String, Span)>)>,
    /// One of those reported by itself changes `this` alone: an arrow in a field of its object. The
    /// two hold each other, so the transfer says how it is handed over (velt_vir transfer_map.rs).
    pub own_object_changes: bool,
    /// The functions that may run code of the program not known where they are called (a conversion of a
    /// value that may be an object, an operation on an `any`, a call of a function value, an `await`, or a
    /// call of such a function), and the classes and structs whose objects such code may write: those with
    /// a hook (`toString`, `valueOf`, `[Symbol.toPrimitive]`, `toJSON`, the inspect hook) whose `this` is
    /// inferred `BorrowMut` (declared by them, a base or a subclass), those of the params a function value
    /// writes, and those whose objects either may reach below them (`crate::ownership::exclusive`
    /// runs_code.rs `code_written`). Such a function may change an object of such a class it borrows
    /// through that code, while sema infers the parameter unchanged: lowering marks no such parameter
    /// read-only (velt_vir `param_attrs.rs`, #4475, #4580).
    ///
    /// Code known where it is called counts too when it changes a param it only borrows (a
    /// closure's, one written through an upcast): the caller may hold the same object in another
    /// param, and no mode tells it (#5375).
    pub runs_code: HashSet<DefId>,
    pub code_written: HashSet<DefId>,
    /// Such code may write an array or a tuple, which no definition names in `code_written`.
    pub code_writes_values: bool,
    /// The classes and interfaces whose values a value crossing to another task, a lock or a
    /// copy may hold (`crate::weak_threads`): a `weak` field in one of them would not check. For
    /// the `perf/cycle-capable` lint's fix (velt_vir `CycleEdge::Field`); nothing lowers by it.
    pub weak_crossed: HashSet<DefId>,
    /// The library functions (std's, a package's) whose checked bodies sema writes for this
    /// program: a dispatch over the program's classes (`String(x)`, `x + ""`, `x.constructor`,
    /// `Object.prototype.toString` of an `any`; velt_sema `dynamic_class_match_where`). They are
    /// the program's glue, the same in no two programs: a cache of checked or compiled library
    /// code leaves them to each program (#2943).
    pub glue_bodies: HashSet<DefId>,
    /// The program calls `Object.create(null)`: a record may have no prototype (its map is
    /// marked, std/prelude/map.velt `[RECORD_MARK_NULL_PROTO]`), which printing and cloning look at.
    pub null_proto_records: bool,
    /// `R | Promise<R>` at `R = void` stays a union with a `void` member: the program writes one
    /// beside `null`. Else it is an option of the others (velt_sema `anon_unions.rs`).
    pub void_members_kept: bool,
    /// The program builds an object type known per instantiation with `{} as D` (a record of
    /// `any` values, hir_encodings.md "Spreads and conversions in generic bodies"): lowering's
    /// `AnyTo` of a record to an object type builds the object from the record's entries. Additive.
    pub record_fills: bool,
    /// What each function says of itself as a value, by `FnDef::span`: a closure made from another to fit a
    /// function type has the span of the one it stands for, so it reads the same. Additive.
    pub fn_shapes: HashMap<velt_common::Span, FnShape>,
    /// The program's module state (module-level `let`s), `None` when it has none
    /// (hir_encodings.md "Module state").
    pub module_state: Option<ModuleState>,
    /// Every deferred type (`TyKind::Op`) with concrete arguments that an instantiation of a
    /// generic definition reaches, and the type it reduces to (no `Op` in it).
    pub type_ops: HashMap<TyId, TyId>,
    /// `impls` index of `impl<T> any for T` (hir_encodings.md "any and unknown"), if used.
    pub any_impl: Option<u32>,
    /// The prelude's `unknown` interface when `any_impl` is set: `Dyn(unknown, [])` is the
    /// other dynamic type (`Dyn(impls[any_impl].iface, [])` is `any`).
    pub unknown: Option<DefId>,
    /// The prelude's `object` and `Function` when `any_impl` is set (issue #926): dynamic types
    /// too (`Dyn(object, [])`), with the same representation and tables as `any`.
    pub object: Option<DefId>,
    pub function: Option<DefId>,
    /// The operations that throw by themselves, not as a call of a function that does: a `throw`,
    /// a write a proxy's trap or a view's source refuses, a read whose trap throws, a
    /// `JSON.stringify` of a value whose `toJSON` does, a closed handle given to C. A call of a
    /// function value isn't one: its type says what it throws. Additive.
    pub throwing_ops: HashSet<Span>,
    /// The spans of the `super.m(args)` calls (hir_encodings.md "Classes"): each is a
    /// `Callee::Def` call of the base implementation with `this` as `args[0]`, which JavaScript
    /// makes without reading `m` from `this` (so no proxy trap runs, typed proxies, #823).
    pub super_calls: HashSet<Span>,
    /// The methods and accessors of each struct / class / object type by name, own ones before
    /// inherited ones, when the program reads or calls a member of an `any`
    /// (`Intrinsic::AnyGet`, `AnyIndex`, `AnyCall`, `AnyApply`); `None` otherwise, and then
    /// the `any` tables have no member slots (hir_encodings.md "any and unknown").
    pub dyn_members: Option<HashMap<DefId, Vec<DynMember>>>,
    /// The program can hold an array method under another name (`proxy_method_values.rs`).
    pub array_methods_open: bool,
    /// The literal names the program's own code calls through `any`, where lowering starts, and,
    /// after U+0001 as lowering keeps them, the `stdUsed` names the check alone decides
    /// (`lazy_std::program_notes`).
    pub any_call_names: Vec<String>,
    /// The program may call a generator's `throw()` (hir_encodings.md "Generators"): a generator's resume
    /// function then also handles an error thrown in at each `yield`; otherwise it has no code for that.
    pub generator_throw: bool,
    /// The program's own code converts a literal `null` or `undefined` to a type that may not
    /// hold it (`null!`, `null as any`; hir_encodings.md "A nothing in a slot"): the targets of
    /// `AnyTo` then hold it as a view of it, as in a program with `new Proxy`. Additive.
    pub nothing_slots: bool,
    /// A call through `any` in a user module (`AnyApply`, `AnyCall`) throws `any`: the program
    /// converts to `any` a function that throws (hir_encodings.md "Member reads and calls").
    /// The member slots then return status 4 with the function's error, boxed, in `*out`.
    pub any_calls_throw: bool,
    /// The program writes or calls through `any` in a `try` with a `catch`: a value or an argument
    /// of the wrong type is refused with its `TypeError` there (velt_vir `any_errors.rs`, #6622).
    pub refusals_caught: bool,
    /// A user body counts a typed proxy's field read or write as throwing what its trap throws (#4396,
    /// velt_sema `FnCx::proxy_field_src`): velt_vir then routes those reads' and writes' errors
    /// (`lower/proxy_routed.rs`). Never in a program whose proxies all have an empty handler. Additive.
    pub proxy_field_errors: bool,
    /// A value of the program's that converts to `any` may hold a generator (a `Generator` or an
    /// `AsyncGenerator`: itself, or in a field, an element, a type argument, an implementation of
    /// an interface it converts as; sema's `throws/any_generators.rs`). Without it, and without
    /// a call through `any` by name, a generic union (`IteratorResult<T>`) isn't boxed for `any`.
    pub any_generators: bool,
    /// The program converts an `any` to a type that is or holds a generator type that throws
    /// `any` (#5864): a generator of another error type is one as it is, and its table then has
    /// an entry giving its error as an `any` (velt_vir `lower/async_fn/gen_error.rs`). Additive.
    pub any_generator_casts: bool,
    /// A `yield*` passes on the values of a sync generator that is a value (`delegate_close.rs`):
    /// others may hold it, so it is closed where the outer generator is closed, not where that
    /// one is dropped. Leaving a loop over an embedded generator then closes it. Additive.
    pub closes_delegates: bool,
    /// The program may give an error a `cause` (sema's `names_cause.rs` `gives_cause`). Without it
    /// what an error keeps of one is always `null`, and no edge of the cycle graph. Additive.
    pub gives_cause: bool,
    /// Interface upcasts (hir_encodings.md "Interface intersections and upcasts"): per
    /// interface whose values convert to other interfaces (`Upcast` of a `Dyn(A)` to a
    /// `Dyn(B)`), the targets, in table order. Additive.
    pub upcasts: HashMap<DefId, Vec<DefId>>,
    /// Per implementation (`impls` index) of an interface in `upcasts`: the implementation of
    /// each target for the same type, in `upcasts` order. Additive.
    pub upcast_impls: HashMap<u32, Vec<u32>>,
    /// Gated functions (`@targetFeature`) and the CPU extension each is compiled for
    /// (#1330): lowering gives the VIR function its target.
    pub cpu_targets: HashMap<DefId, CpuTargets>,
    /// Names of structural types for messages: aliases' and field-only interfaces'. Additive.
    pub type_names: HashMap<TyId, String>,
    /// The generic interface methods called with type arguments of their own through tables:
    /// only their vtable slots hold instantiation tables (hir_encodings.md). Additive.
    pub generic_dyn_methods: HashSet<String>,
    /// The generic function types' interfaces whose method doesn't mention the interface's type parameters
    /// and whose own type parameters are bounded only by string types: all their instances share one list
    /// of a call's type arguments, and an instance converts to another as the same value where sema opens
    /// it (hir_encodings.md "Generic function values"). Additive.
    pub arg_free_generic_fns: HashSet<DefId>,
    /// Closures each evaluation of which is a new function value where JavaScript has one
    /// function, and the conversions of function values to other function types (#943,
    /// [`FreshClosure`], hir_encodings.md "Generic function values"). Additive.
    pub fresh_closures: HashMap<DefId, FreshClosure>,
    /// Closures sema made around a function value to fit another function type (a callback
    /// taking fewer parameters, a parameter wider than the type's, a result dropped, a function
    /// that doesn't throw where one may), with the function each stands for ([`FnWrapped`],
    /// hir_encodings.md "Function wrappers", #2688): `===`, `Object.is` and `Set` / `Map` keys
    /// see that function, as in JavaScript, where the conversion is the same object. Additive.
    pub fn_wrappers: HashMap<DefId, FnWrapped>,
    /// The keys `Object.defineProperty` adds to `object` / `any` values, sorted. Additive.
    pub added_keys: Vec<String>,
    /// The object types whose objects keep the keys their type lacks, sorted (#5360): the
    /// targets of the program's conversions of an `any` to an object type and their object
    /// fields' types. Lowering gives each object of such a type one more field after its order
    /// word, a nullable reference to std's `ExtraKeys` (std/lang/hooks/extra_keys.velt), which
    /// a conversion fills with the source's other keys and the `any` slots read. Additive.
    pub extra_keys: Vec<DefId>,
    /// Per class whose instances a literal of such a type spreads (`{ ...p }`), though its type hides
    /// some of their keys (a `private` field, one a subclass adds; #6860): the method copying them all
    /// into a new object, an `any`, whether an instance of just that class has a hidden one, and the names of
    /// those. Additive.
    pub whole_copies: HashMap<DefId, (DefId, bool, Vec<String>)>,
    /// The object and record types held as `any`, which objects of those types may come from.
    pub extra_sources: Vec<TyId>,
    /// Value types whose promises, whatever they reject with, are one type (a type parameter: all).
    pub any_rejecting: Vec<TyId>,
    /// The class, object and function types a value of which an `any` of the program can hold
    /// (velt_sema `any_held.rs`), where one error type makes `any_calls_throw` true of every program;
    /// `None`: any type. Additive.
    pub any_held: Option<Vec<TyId>>,
    /// The members of the program's own types that matter where an object keeps its source's keys
    /// (velt_vir `extra_members.rs`): the accessors, and the methods using `this`. Sorted.
    pub source_members: Vec<(DefId, ThisUse)>,
    /// The key names of members, each with the symbol constant naming it (with `record_fills`).
    pub symbol_members: Vec<(String, DefId)>,
    /// The impls of `extend … implements I` blocks (by index into `impls`) with the bounds on
    /// their type parameters: such an impl fits a type only where they hold, and a type without
    /// an impl of its own (or a base class's) gets the most specific that fits (A over B when
    /// A's target is an instance of B's and not the reverse, or only A has bounds). Additive.
    pub extension_impls: HashMap<u32, Vec<ImplBound>>,
    /// Per interface, the `extend` bounds its values meet themselves (hir_encodings.md). Additive.
    pub dyn_bounds: HashMap<DefId, Vec<(DefId, Vec<TyId>)>>,
    /// The `with` / `read` / `write` callbacks (closures and named functions, by `DefId`) that
    /// never reach a function's properties held as `any` (hir_encodings.md "Module state"):
    /// lowering takes the module lock before the lock of every other such call in a program
    /// whose functions may have properties. Additive.
    pub lock_free_callbacks: HashSet<DefId>,
    /// With one error type, the functions whose callers take no error: C calls them, or glue does
    /// (a class's `toString`). What a call through a value throws in one, uncaught there, ends the
    /// program. Additive.
    pub ends_uncaught: HashSet<DefId>,
    /// Those known not to convert an `any` to a record, which may be the live view of a declared
    /// function (`locked_plain.rs`): lowering takes the module lock before the lock of every other such call in a program
    /// that makes record views and holds functions as `any`. Additive.
    pub viewless_callbacks: HashSet<DefId>,
    /// The files with a function or a module constant that a shader's text was put in (`gpuCode`,
    /// `crate::gpu::fill`), each with a hash of the texts it got: `velt dev` lowers such a file
    /// again when a function of another one changed them. Additive.
    pub gpu_code: Vec<(velt_common::FileId, u64)>,
    /// Standard-library functions and module constants that no checked code reaches, left
    /// unchecked (hir_encodings.md "Unchecked definitions"): each has a stub definition (an
    /// empty body, a `void` constant) that lowering never builds or reads. Additive.
    pub unchecked: HashSet<DefId>,
    /// With one error type (`TyTable::one_error`) and every std body checked (`eager_std`): the
    /// errors each hook of std throws by name, itself or through the functions it calls by name; what
    /// a function value it calls may throw is in no type. What the test of the table reads. Additive.
    pub named_errors: HashMap<DefId, TyId>,
    /// Std's functions the build calls in its prebuilt object, and whether each takes its caller's
    /// site (hir_encodings.md "Entries"), and the facts that object notes. Additive.
    pub entries: HashMap<DefId, Entry>,
    pub entry_facts: Vec<String>,
    /// The hooks lowering may call (velt_common `hook_demand.rs`): those the constructs of live
    /// code demand, and those no construct lists (hir_encodings.md "Unchecked definitions").
    /// Additive.
    pub hooks_demanded: velt_common::std_hooks::HookSet,
    /// The live definitions, in a debug compiler or with `VELT_LIVE_CHECK=1`: lowering asserts
    /// that each function it builds is one (hir_encodings.md "Unchecked definitions"). `None`
    /// otherwise. Additive.
    pub live: Option<HashSet<DefId>>,
    /// The functions `(f: any) => T` converting a function held as `any` to the function type
    /// `T` (their result type) inside a conversion lowering makes (hir_encodings.md). Additive.
    pub any_fn_views: Vec<DefId>,
    /// Where an object is converted to an object type of another layout as a view of it. Additive.
    pub object_views: ObjectViews,
    /// The instances of generated functions (`declare generated(…) function`,
    /// docs/internals/design/source-generators.md): `(function, concrete type arguments)` →
    /// the generated, non-generic definition lowering builds for that instance instead of the
    /// function's own body (which it never builds). Additive.
    pub generated: HashMap<(DefId, Vec<TyId>), DefId>,
    /// Every use of a compile-time decorator, by what it is written on, in source order
    /// (hir_encodings.md "Decorators"). Empty in a program without decorators. Additive.
    pub decorators: HashMap<DecoratorTarget, Vec<Decorator>>,
    /// The functions C calls (`@export("c_name")`), in the order sema checked them. Empty in a
    /// program without. Additive.
    pub c_exports: Vec<CExport>,
    /// The program hands C Velt code to call (#2187 step 5): an `@export` outside std, or a
    /// function converted to a `CFunction`. Lowering then publishes the calling thread's output
    /// before each of a package's C calls, so a C thread ending the process (an uncaught error)
    /// finds it published. Additive.
    pub c_callbacks: bool,
    /// The orders the object literals of struct and object types write their keys in, each
    /// `(type, field indices in written order)` once (std's literals as the program's), sorted. A
    /// spread into a literal of the type is written as `u32::MAX`: the keys it adds have no
    /// order of their own there. Lowering lists a type's keys in the order these agree on
    /// (`Intrinsic::KeysInOrder`, `console.log`), as JavaScript lists an object's keys in the
    /// order they were added (#1593). Additive.
    pub key_orders: Vec<(DefId, Vec<u32>)>,
    /// The object literals that write their keys out of declaration order or leave one out:
    /// `(span, field indices in written order)`, sorted. One of a type whose objects carry their
    /// own key order (velt_sema `key_order`) stores the order it writes (#1593). Additive.
    pub literal_orders: Vec<(Span, Vec<u32>)>,
    /// `(arrow's span, parameter, function giving its default)`, sorted (`any_defaults::arrows`).
    pub arrow_defaults: Vec<(Span, u32, DefId)>,
}

impl Program {
    pub fn def(&self, id: DefId) -> &Def {
        &self.defs[id.0 as usize]
    }
}

#[derive(Clone, Debug)]
pub enum Def {
    Fn(FnDef),
    /// `declare function` — external C-ABI symbol provided by std, the C library or a native lib.
    ExternFn(ExternFnDef),
    // M2+ draft
    Adt(AdtDef),
    Enum(EnumDef),
    Global(GlobalDef),
    Interface(InterfaceDef),
    /// A function or constant of std's unit in a std module the program doesn't load, in a build
    /// by units (`VELT_UNITS=2`, #2943): a whole-program build with std loaded on demand has none
    /// of them, so nothing the program has names it. Lowering skips it (hir_encodings.md "Absent
    /// definitions").
    Absent,
}

#[derive(Clone, Debug)]
pub struct Param {
    pub local: LocalId,
    pub ty: TyId,
    pub mode: PassMode,
}

/// What the qualified name of a declared function says `name` is: `f` of `std/fs::f` and of
/// `User.f`, also of `f#1` (an overload's signature); nothing for a closure, whose name is in its
/// [`FnShape`].
pub fn declared_fn_name(full: &str) -> &str {
    let last = full.rsplit("::").next().unwrap_or(full);
    let last = last.rsplit('.').next().unwrap_or(last);
    match last.starts_with('{') {
        true => "",
        false => last.split('#').next().unwrap_or(last),
    }
}

#[derive(Clone, Debug)]
pub struct FnDef {
    /// Fully qualified, unique, human-readable name: `main`, `User.greet`, `std/fs::readFile`,
    /// `main::{closure#0}`. Lowering mangles it into a symbol.
    pub name: String,
    /// Number of generic type params (`TyKind::Param(0..n)`).
    pub generics: u32,
    pub params: Vec<Param>,
    pub ret: TyId,
    pub is_async: bool,
    /// `function*` / `*name()` (hir_encodings.md "Generators"): `ret` is the declared result
    /// (`Generator<T, E>`, `Iterator<T, E>` or `Iterable<T, E>`, with `E` = `throws` or `never`);
    /// the body yields `T` (`Intrinsic::Yield`) and its `return`s carry no value.
    pub is_generator: bool,
    /// For methods: the `this` type (first param is `this`).
    pub self_ty: Option<TyId>,
    /// For closures: captured variables become the leading params, in this order.
    pub captures: Vec<Capture>,
    /// A local async closure (#208, hir_encodings.md "Async closures, locks and JSON"): it never
    /// reaches a thread boundary, so each call shares its by-value captures with the closure
    /// (another reference, or the cell of a `LocalDef::boxed` capture) instead of copying them.
    /// False for everything else, including async closures that may run on another thread.
    pub shares_captures: bool,
    pub body: Body,
    /// Thrown error type (a union when several types can be thrown; see hir_encodings.md
    /// "Errors"). May mention type params; `Some(Never)` after substitution means non-throwing.
    pub throws: Option<TyId>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct Body {
    /// Params are the first `params.len()` locals.
    pub locals: Vec<LocalDef>,
    pub block: Block,
}

// M2+ draft ------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AdtKind {
    /// Value type, stored inline.
    Struct,
    /// Heap allocated, uniquely owned, moved.
    Class,
    /// Anonymous object literal type synthesized by sema.
    Anon,
}

#[derive(Clone, Debug)]
pub struct AdtDef {
    pub name: String,
    pub kind: AdtKind,
    pub generics: u32,
    pub fields: Vec<FieldDef>,
    /// Sema's verdict: bitwise-copyable (all fields Copy, kind Struct/Anon).
    pub is_copy: bool,
    /// Declared with `struct` (kind `Struct`, but not a field-only interface or a struct sema
    /// made for an interface literal or a brand): a Velt value type, so its `Map` and `Set`
    /// keys, `==` and `===` compare and hash it by content, numbers by their bits: a struct is
    /// an immutable value with no identity (#641). False for the prelude's `Mutex`, `RwLock`,
    /// `Atomic` and `ThreadLocal`, which are places.
    pub declared_struct: bool,
    /// `declare c struct` (c-ffi.md "C structs"): a Copy value with C's layout and no identity,
    /// never counted or boxed, compared by content. Additive.
    pub c_struct: bool,
    /// `declare c type` (design/c-ffi.md): a type only C knows, used behind `Ptr<T>`.
    /// Never a Velt object with a class header, so it has no class id and no arm in a dispatch
    /// over classes: which C bindings std has loaded doesn't change a program's classes (#4125).
    /// Kind `Class`. Additive.
    pub c_type: bool,
    /// By units, a class of a std module the program does not load: a type without values or
    /// code, which lowering does not find by name. Additive.
    pub absent: bool,
    /// Some field (own or inherited) is `private` or an ES private field (`#x`, whose name keeps
    /// the `#`). `JSON.parse` cannot build such a type: decoding does not run the constructor,
    /// and could forge the runtime handles std types keep in private fields.
    pub private_fields: bool,
    /// Some private field (own or inherited) is declared by a std type: a runtime handle or
    /// other internal state. Such a type has no JSON form at all (sema rejects writing it, and
    /// `JSON.stringify` of a base class value holding one writes the static class). Other
    /// `private` fields are written, as in Node, and `#` fields never are.
    pub opaque: bool,
    /// Classes: base class type (its fields are a prefix of `fields`).
    pub base: Option<TyId>,
    /// Classes: initializers this class and its base classes give fields they inherit, base
    /// classes' first, each class's in declaration order (inherited ones with the base's type
    /// arguments substituted, as `FieldDef::default`). The field's own `default` stays the
    /// declaring class's; a constructor or `new` runs these where `at` says, as the
    /// assignment `this.<field> = init` there would.
    pub inherited_inits: Vec<FieldInit>,
    /// Classes: constructor `Def::Fn` (None: every field has a default).
    pub ctor: Option<DefId>,
    /// Drop hook: the type's `[Symbol.dispose]()` method (modifies `this`, no params, void). Drop glue calls it
    /// first, then drops the fields. Types with a dispose hook are never Copy.
    pub dispose: Option<DefId>,
    /// Classes: the `toString()`, `toJSON()` and `[INSPECT]()` hooks, own or inherited, that
    /// `String(x)`, `JSON.stringify` and `console.log` call from glue (hir_encodings.md).
    pub to_string: Option<DefId>,
    pub to_json: Option<DefId>,
    pub inspect: Option<DefId>,
    /// Classes declared by the program: the accessor properties of the class and its base
    /// classes, the class's own first, each class's in declaration order, a name once (Node's
    /// `showHidden` lists a non-builtin prototype chain's accessors after the own properties).
    /// Static, `#` and std classes' accessors are left out, as Node leaves out builtins'. Additive.
    pub accessors: Vec<AccessorDef>,
    /// Classes: virtual method slots (only methods overridden somewhere), base slots first.
    /// For a subclass, the slot holds its own override or the inherited method.
    pub vtable: Vec<DefId>,
    pub span: Span,
}

#[derive(Clone, Copy, Debug)]
pub struct Capture {
    /// Local in the *enclosing* function.
    pub outer: LocalId,
    /// Corresponding param local in the closure body.
    pub inner: LocalId,
    pub mode: PassMode,
    /// An `Owned` capture that shares instead of moving (`Intrinsic::Share` semantics): the
    /// enclosing variable is used after the closure is created, or cannot be moved from (a
    /// borrowed param, a `for...of` element). The enclosing local stays initialized.
    pub share: bool,
    /// The closure changes the captured class instance and may be called again while it runs
    /// (`ownership/exclusive/reentrant.rs`): the class is counted, also where only the closure
    /// holds the object, so that what its outer run borrows of it is held.
    pub counted: bool,
}

// ───────────────────────────── Expressions ─────────────────────────────

#[derive(Clone, Debug)]
pub struct Expr {
    pub kind: ExprKind,
    pub ty: TyId,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum Callee {
    /// Direct call to a `Def::Fn` or `Def::ExternFn`, with generic args (empty in M1).
    Def(DefId, Vec<TyId>),
    /// Call through a function value (closure), M2.
    Indirect(Box<Expr>),
    /// Virtual method call: receiver is `args[0]` (a class instance, borrowed); `slot` indexes
    /// `AdtDef::vtable` of the receiver's static class. M2.
    Virtual {
        slot: u32,
    },
    /// Interface method call on a `Dyn` receiver `args[0]`; `slot` indexes `InterfaceDef::methods`.
    Dyn {
        slot: u32,
        /// Type arguments of a generic interface method's own type params (empty for
        /// non-generic methods): the table holds one entry per instantiation lowering reaches
        /// (hir_encodings.md "Generic methods").
        method_type_args: Vec<TyId>,
    },
    /// Method call on a receiver of type `TyKind::Param(n)` bounded by `iface` (`<T extends I>`);
    /// resolved statically via `Program::impls` after monomorphization. M2.
    ParamMethod {
        iface: DefId,
        iface_args: Vec<TyId>,
        slot: u32,
        /// Type arguments of a generic interface method's own type params; they follow the
        /// implementing method's owner type args (empty for non-generic methods).
        method_type_args: Vec<TyId>,
    },
    Intrinsic(Intrinsic),
}

#[derive(Clone, Debug)]
pub enum ExprKind {
    // M1
    Lit(Lit),
    Local(LocalId, UseMode),
    Unary {
        op: UnOp,
        expr: Box<Expr>,
    },
    Binary {
        op: BinOp,
        lhs: Box<Expr>,
        rhs: Box<Expr>,
    },
    /// Short-circuit `&&` / `||` on Bool.
    Logical {
        op: LogicOp,
        lhs: Box<Expr>,
        rhs: Box<Expr>,
    },
    /// `place = value`. `place` is a place expression (Local/Field/Index). Old value is dropped.
    Assign {
        place: Box<Expr>,
        value: Box<Expr>,
    },
    /// `place op= value`, type Unit.
    CompoundAssign {
        op: BinOp,
        place: Box<Expr>,
        value: Box<Expr>,
    },
    /// Args already reordered/defaulted to match params; each arg's use mode matches the param's PassMode.
    Call {
        callee: Callee,
        args: Vec<Expr>,
    },
    /// Numeric casts `x as f64`, `x as u8` (truncating/saturating like Rust `as`).
    Cast(Box<Expr>),
    /// Value-producing if (from ternary). Both branches have `Expr::ty`.
    If {
        cond: Box<Expr>,
        then: Box<Expr>,
        els: Box<Expr>,
    },
    Block(Block),

    // M2+ draft
    Global(DefId),
    /// Function item used as a value (fn pointer).
    FnRef(DefId, Vec<TyId>),
    Field {
        base: Box<Expr>,
        index: u32,
        mode: UseMode,
    },
    Index {
        base: Box<Expr>,
        index: Box<Expr>,
        mode: UseMode,
    },
    /// Struct/class/anon literal; `fields` in declaration order.
    AdtLit {
        def: DefId,
        type_args: Vec<TyId>,
        fields: Vec<Expr>,
        /// Whether the literal converts an object to another object type by copying its
        /// fields (hir_encodings.md "Object conversions").
        converted: Conversion,
        /// What only a spread literal (`{ ...a, k: v }`) has. Additive (#5565).
        spread: Option<Box<spread_lit::SpreadLit>>,
    },
    Variant {
        def: DefId,
        type_args: Vec<TyId>,
        variant: u32,
        args: Vec<Expr>,
    },
    ArrayLit(Vec<Expr>),
    /// An `ArrayLit` of many number literals of one type, packed (see [`ConstArray`]): what
    /// sema makes of a large literal table. Additive (#2421).
    ConstArray(Box<ConstArray>),
    Tuple(Vec<Expr>),
    /// Closure creation: `def` is its `Def::Fn`; captures listed in `FnDef::captures`.
    Closure(DefId),
    Match {
        scrutinee: Box<Expr>,
        arms: Vec<Arm>,
    },
    Await(Box<Expr>),
    /// `Some(e)` wrapper inserted by sema when a `T` flows into `T | null`.
    WrapSome(Box<Expr>),
    /// Payload of an Option known to be Some (flow-narrowed); `mode` as for `Field`.
    UnwrapSome(Box<Expr>, UseMode),
    /// Single payload of the enum value `expr` known to be in variant `variant` (a flow-narrowed
    /// union local); a place projection like `UnwrapSome`, `mode` as for `Field`.
    UnwrapVariant {
        expr: Box<Expr>,
        variant: u32,
        mode: UseMode,
    },
    /// `new C<T>(args)` (see header); `args` exclude `this`.
    New {
        def: DefId,
        type_args: Vec<TyId>,
        args: Vec<Expr>,
    },
    /// Subclass instance -> base class (no-op on the pointer); `Expr::ty` is the base type. Also
    /// an object type -> one that differs only in `readonly` fields, which are the same type
    /// once the program is finished (docs/internals/design/shared-models.md).
    Upcast(Box<Expr>),
    /// Base class value -> subclass, or interface value -> class, known to hold an instance of
    /// that class (`Expr::ty`) because a `PatKind::InstanceOf` test succeeded (flow narrowing);
    /// nothing is checked at run time. On a class value it is a no-op on the pointer; on an
    /// interface value it is the data pointer (the object), and a moved interface value hands
    /// its object over.
    Downcast(Box<Expr>),
    /// Concrete value -> interface value via `Program::impls[impl_index]`; the value is moved.
    ToDyn {
        expr: Box<Expr>,
        impl_index: u32,
    },
    /// `throw e` (type Never).
    Throw(Box<Expr>),
}
