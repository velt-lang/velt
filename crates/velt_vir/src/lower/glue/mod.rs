//! Compiler-generated per-type functions ("glue"), built on demand through the worklist and
//! shared by every use of the type (which also makes recursive types work):
//!
//! | glue      | signature                          | meaning                                  |
//! |-----------|------------------------------------|------------------------------------------|
//! | Drop      | `(p: ptr)`                         | release the value at `p`                 |
//! | Clone     | `(src: ptr, dst: ptr)`             | deep copy `*src` into uninit `*dst`      |
//! | Share     | `(src: ptr, dst: ptr)`             | copy of a value type sharing its parts (share.rs) |
//! | Format    | `(buf: ptr, p: ptr, depth: u32)`   | append console.log text (nested style) at node's depth `depth` |
//! | Eq        | `(a: ptr, b: ptr) -> bool`         | structural equality                      |
//! | Same      | `(a: ptr, b: ptr) -> bool`         | JS `===`: objects inside by identity (same.rs) |
//! | SameValue | `(a: ptr, b: ptr) -> bool`         | `Object.is`: Same with floats by SameValue (same.rs) |
//! | KeySame   | `(a: ptr, b: ptr) -> bool`         | Same with floats compared by SameValueZero: `Map` keys (same.rs) |
//! | Hash      | `(p: ptr) -> u64`                  | FxHash-style combine                     |
//! | ObjDrop   | `(obj: ptr)`                       | drop a class object's fields and free it |
//! | ObjDropDisposed | `(obj: ptr)`                 | the same without its `[Symbol.dispose]()` hook, which ran already (`using`) |
//! | CycleDispose | `(obj: ptr)`                    | a cycle-capable class object's `[Symbol.dispose]()` hook, alone (a collection's second pass, cycle_desc.rs) |
//! | CycleFields | `(obj: ptr)`                     | its fields dropped, the block kept (the third pass) |
//! | CycleGone | `(obj: ptr)`                       | the weak references to it cleared, for a class they may refer to |
//! | CycleFree | `(obj: ptr)`                       | its block freed, the fields gone |
//! | QueuedDrop | `(b: ptr)`                        | drop the value in heap box `b` and free it, or the boxed value `b` (drop_depth.rs) |
//! | AnyArrayLoop | `(b: ptr)`                      | drop the `any[]` box `b` (its last reference) and the ones it holds, in a loop (any_array_drop.rs) |
//! | ObjClone  | `(obj: ptr) -> ptr`                | deep copy of a class object              |
//! | ObjFormat | `(buf: ptr, obj: ptr, depth: u32)` | append `Name { field: value, … }`        |
//! | ObjToString | `(buf: ptr, obj: ptr, default: bool, err: ptr) -> u8` | append `String(obj)` through the class's `valueOf()` (hint `"default"`) or `toString()`; 0: nothing written, 2: threw, the error in `*err` (hooks.rs) |
//! | DynDrop/DynClone/DynFormat | as Obj*, on the data pointer of an interface value |
//! | DynShare  | `(data: ptr) -> ptr`               | data of another reference (share.rs)     |
//! | Transfer  | `(p: ptr)`                         | make `*p` safe for another thread, in place (transfer.rs) |
//! | TransferRoot | `(p: ptr)`                      | Transfer of a whole value: one copy per object reached twice (std's transfer map) |
//! | ObjTransfer/DynTransfer | `(obj: ptr) -> ptr`  | the same for a class object / interface data (a tagged pointer: check for many threads, many.rs) |
//! | UntoldClone/UntoldTransfer | `(obj: ptr) -> ptr` | DynClone/DynTransfer in the `any` table of a type with functions: they are no copies by design (transfer_map.rs) |
//! | ManyCheck | `(p: ptr)`                         | panic if `*p` holds a function value that cannot be called from several threads, and in the strict walk what a call's copy would break (many.rs) |
//! | Trace     | `(obj: ptr, visit: ptr, ctx: ptr)` | weak maps: visit the counted objects `obj` refers to (trace.rs) |
//! | TraceIn   | `(p: ptr, visit: ptr, ctx: ptr)`   | the same for an inline value at `p`      |
//! | ObjTrace  | `(obj: ptr, visit: ptr, ctx: ptr)` | Trace of exactly a class with a vtable, in its table (trace_dyn.rs) |
//! | WeakRetain / WeakRelease | `(word: u64)`       | retain / release a weak map value word   |
//! | WeakBoxTrace | `(box: ptr, visit: ptr, ctx: ptr)` | Trace of a boxed weak map value       |
//! | ProxyGet / ProxySet | `(proxy: ptr, key: ptr, v: ptr)` | a field of type `ty` through a typed proxy's `get` / `set` trap (proxy_typed.rs) |
//! | ProxyGetTry / ProxySetTry | `(proxy: ptr, key: ptr, v: ptr, err: ptr) -> bool` | ProxyGet / ProxySet, or `false` with what the trap threw (or a refused write's `TypeError`) at `err` (proxy_routed.rs) |
//! | UncaughtTypeError | `(before: ptr, key: ptr, after: ptr)` | the report of a `TypeError` nothing catches whose message is the three strings joined, and the end of the process; of the type `string` (entry.rs) |
//! | SpreadCopy | `(fields: ptr, uses: ptr, order: ptr, lacks: ptr, kept: bool) -> ptr` | the object of type `ty` a spread of a typed proxy reads (spread_source.rs) |
//! | SpreadFields, SpreadKeep, SpreadTake | `(to: ptr, from: ptr)` | the optional fields a spread copies from an object of type `ty` (spread_run.rs) |
//! | KeptCopy | `(obj: ptr) -> ptr` | another object with its fields and the keys it keeps that its type lacks (held_order.rs) |
//! | SpreadTaken | `(e: ptr, at: ptr, fields: ptr)` | the keys of the object at `at`, spread next, to those kept in `e` (extra_spread.rs) |
//! | JsText    | `(p: ptr, buf: ptr, err: ptr) -> bool` | append `String(*p)` of an array that may hold itself; true: threw, the error in `*err` (template/js_list.rs) |
//! | ViewDrop  | `(p: ptr)`                         | release the array or tuple view whose header is at `p` (array_view.rs, tuple_view.rs) |
//! | MirrorDrop | `(p: ptr)`                        | Drop of an array that is not a view: a view's mirror (array_view.rs) |
//! | WatchLocked | `(ask: ptr)`                     | what a transfer asks of the object a lock counts at `ask`, by the word after it (closure_left.rs) |
//! | EnvReplaced | `(slot: ptr)`                    | release the closure environment in `slot`, a copy of which took its place (closure_left.rs) |
//! | CellRelease | `(p: ptr)`                       | release one reference to the captured variable's cell (holding a `ty`) at slot `p` (transfer_env.rs `own_cell`) |
//!
//! Class objects in a hierarchy with a vtable are dropped/cloned/formatted/transferred through
//! their vtable (slots -1/-2/-3/-6, glue/vtable.rs), so a `Dog` held as an `Animal` releases
//! the whole `Dog`.

mod any_array_drop;
mod calls;
mod clone;
pub(in crate::lower) mod closure_left;
mod cycle_desc;
mod demand;
mod dispose_keeps;
mod drop;
mod drop_chain;
mod drop_depth;
mod eq;
mod eq_cycles;
mod eq_numbers;
mod eq_objects;
mod eq_strings;
mod format;
mod format_array;
mod format_inspect;
mod format_iterator;
mod format_map;
mod format_object;
mod format_promise;
mod generic_slots;
mod hash_words;
mod literals;
mod many;
mod one_for_functions;
mod rc;
mod slot_uses;
mod thunk;
mod trace;
mod trace_dyn;
mod trace_env;
mod transfer;
mod transfer_env;
pub(in crate::lower) use transfer_env::callers_captures;
mod transfer_settle;
pub(in crate::lower) mod vtable;

pub(in crate::lower) use cycle_desc::static_addr;
pub(super) use demand::demand_off;
pub(super) use generic_slots::{GenericSlot, SlotKey};
pub(super) use literals::int_literal_text;
#[cfg(test)]
pub(crate) use literals::{inspect_key, inspect_quote};
pub(super) use slot_uses::GlueSlots;
pub(super) use vtable::{VtableKey, SLOT_GENERIC_TABLE, SLOT_GENERIC_TYPE};

use velt_sema::hir::TyId;

use super::any_number::Numeric;
use super::{Cx, FnLower};
use crate::vir::{self, Function, Operand, Place, Proj, Ty};

/// Kinds of per-type glue functions (see the module table).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Glue {
    /// `(code) -> f64`: `length` of the function with that code (fn_shapes.rs).
    FnLength,
    /// `(code, out)`: `name` of the function with that code, a string at `out` (fn_shapes.rs).
    FnName,
    /// `(code) -> u8`: what `console.log` calls the function with that code (fn_shapes.rs).
    FnKind,
    /// `(code, out) -> bool`: the default of parameter `.0`, of the glue's type, of the arrow
    /// with that code into `out`; false when it has none (fn_shapes.rs).
    ArrowDefault(u32),
    /// `(code) -> u32`: which of the defaults of `ArrowDefault` the arrow has, from 1, or 0.
    ArrowCode(u32),
    Drop,
    Clone,
    Share,
    /// `(src, dst) -> u32`: another reference to the value at `src` (`share_into`), returning 1,
    /// the result glue of a shared promise (#212), for std code to call with `statePoll`'s
    /// signature (a shared promise's hub, sched_share.velt, #2854).
    SharePoll,
    Format,
    Eq,
    Same,
    SameValue,
    KeySame,
    Hash,
    /// `(a, b) -> bool`: a `struct` value's `==`, its fields by content, floats by bits (#641).
    BitsEq,
    /// `(p) -> u64`: a `struct` value's hash, agreeing with `BitsEq`.
    BitsHash,
    /// `(a, b) -> bool`, `(p) -> u64`: `BitsEq` and `BitsHash` of a counted `struct`, given the
    /// data pointers of `any` or interface values holding it (its boxes).
    DataBitsEq,
    DataBitsHash,
    ObjDrop,
    /// `(obj)`: `ObjDrop` without the dispose hook, which a `using` cleanup called (drop.rs).
    ObjDropDisposed,
    /// `(obj)`: a cycle-capable class's dispose hook alone, for its descriptor (cycle_desc.rs).
    CycleDispose,
    /// `(obj)`: its fields dropped, the block kept, for its descriptor.
    CycleFields,
    /// `(obj)`: its block freed, for its descriptor.
    CycleFree,
    /// `(obj)`: the weak references to it cleared, for its descriptor.
    CycleGone,
    QueuedDrop,
    /// `(b)`: the `any[]` box `b`, its last reference, dropped in a loop (any_array_drop.rs).
    AnyArrayLoop,
    /// `(p)`: the keys an object keeps that its type lacks (extra_keys.rs), not null, dropped:
    /// out of the code that drops an object without any (drop.rs).
    ExtrasDrop,
    /// `(obj) -> obj`: the object with its fields and the keys it keeps that its type lacks, which
    /// it has, as another (held_order.rs).
    KeptCopy,
    /// `(e, at, fields)`: the keys of the object at `at`, spread next, to `e` (extra_spread.rs).
    SpreadTaken,
    ObjClone,
    ObjFormat,
    /// `(buf, obj, default) -> wrote`: `String(obj)` of a class with a `toString()` or a
    /// `valueOf()` (with the hint `"default"`), in its table, for a base
    /// class without one (`SLOT_TO_STRING`, hooks.rs).
    ObjToString,
    DynDrop,
    DynClone,
    DynFormat,
    DynShare,
    Transfer,
    TransferRoot,
    ObjTransfer,
    DynTransfer,
    UntoldClone,
    UntoldTransfer,
    ManyCheck,
    /// `ManyCheck`'s strict walk, for a function in `shared(...)` (many.rs).
    ManyCheckStrict,
    /// `ManyCheck`'s scoped walk, past the plain walk's budget (many.rs, #2438).
    ManyCheckScoped,
    /// The scoped walk's check of a boxed value's contents, given the box: an entry the walk's
    /// work list calls (many.rs).
    ManyBoxScoped,
    Trace,
    TraceIn,
    /// The trace glue of exactly a class with a vtable, in its table (trace_dyn.rs).
    ObjTrace,
    WeakRetain,
    WeakRelease,
    WeakBoxTrace,
    AnyTruthy,
    AnySame,
    AnyNumber,
    AnyHash,
    AnyGet,
    /// `AnyGet` of a record with string keys, the key one of `Object.prototype`'s names, which that
    /// one leaves to it (any_named_get.rs).
    AnyGetNamed,
    AnyIndex,
    AnyCall,
    AnyApply,
    /// `(data, desc, this: *any, argv, argc, out) -> u8`: `AnyApply` passing `this` to a function
    /// expression taking it (`ThisFn`), once per program, for its type (this_fn.rs).
    AnyApplyThis,
    /// `(held: *any, this: *any, argv, argc, out) -> u8`: `AnyApply` of a member of `this` read into
    /// `*held`, which it drops, once for each dynamic type (`FnLower::call_held_body`).
    AnyCallHeld,
    /// What a slot does with a key that is no member of its type, once for all types
    /// (slot_rest.rs): `(data, key: *string, out: *any) -> u8`,
    AnyGetRest,
    /// `(data, key: *string, v: *any, after: *string) -> u8`,
    AnySetRest,
    /// `(data, desc, key: *string, argv, argc, out) -> u8`.
    AnyCallRest,
    /// `(argv, from: u64, argc)`: drops the arguments of a call from `from` on, once for all types.
    AnyDropArgs,
    AnySet,
    AnySetIndex,
    /// `(data, key: *string, v: *any) -> u8`: `AnySet` of a value the member takes as it is, or
    /// a status with `*v` left to the caller (any_set.rs `any_try_set_body`).
    AnyTrySet,
    AnyHas,
    AnyDelete,
    /// `(data, key: *string) -> u8`: what a key of the type is (extra_members.rs).
    AnyMember,
    /// `(data, key: *string, setter: bool, out: *any) -> u8`: an accessor as a function
    /// (any_receiver.rs).
    AnyAccessor,
    /// A promise held as `any`: the promise that awaits it (any_await.rs).
    AnyAwait,
    AnyKeys,
    /// `(data, op, index, text, value) -> u64`: reflection (any_reflect.rs).
    AnyReflect,
    ProxyGet,
    /// `ProxyGet` that gives back what the trap throws (proxy_routed.rs).
    ProxyGetTry,
    /// The object a spread of a proxy reads (spread_source.rs `spread_copy_glue`).
    SpreadCopy,
    /// `(made, from)`: the optional fields the object `from` has, to `made` (spread_run.rs).
    SpreadFields,
    /// `(out, from)`: an object with those alone, at `out` (spread_run.rs).
    SpreadKeep,
    /// `(made, from)`: the fields of such an object moved to `made` (spread_run.rs).
    SpreadTake,
    ProxySet,
    /// `ProxySet` that gives back what the trap throws, or the `TypeError` of a write it refuses
    /// (proxy_routed.rs).
    ProxySetTry,
    /// `Uncaught TypeError: <message>` and the end of the process (entry.rs
    /// `uncaught_type_error`).
    UncaughtTypeError,
    /// `(data, desc, out) -> bool`: an `any` as the interface type (any_iface.rs).
    AnyIface,
    /// [`Glue::AnyIface`] as a member of a union told apart by literals: not from an object whose
    /// own field of such a name may hold another value later (any_iface.rs `union_iface`).
    AnyIfaceMember,
    /// `(code) -> bool`: does the function with that code take another value than the function type
    /// says (never_seen.rs)?
    FnTakesValue,
    /// `(data, desc, out) -> bool`: a number of another numeric type in an `any`, converted
    /// (any_number.rs).
    AnyNumeric,
    /// `(data, desc, out)`: as `AnyNumeric`, stopping with the `TypeError` on a value that is
    /// not a number (any_number.rs).
    AnyNumericOrError,
    /// `(desc)`, never returning: the `TypeError` of a value that is not a number, for
    /// `AnyNumericOrError` (any_number.rs).
    AnyNumberError,
    /// `(err: ptr)`, never returning: Node's uncaught report of the owned error of type `ty` at
    /// `err`, then the process's end with 1: one copy per error type for the frozen writes
    /// outside a `catch` that takes their error (frozen_mark.rs `frozen_fault`).
    Uncaught,
    /// `(f: *fn)`: calls the function value `*f`, which takes and gives nothing, for a caller that
    /// takes no error (attempt.rs `catch_unwind`).
    CallPlain,
    /// `(src, out)`: the `any` error at `src` (taken), of a call through `any`, as the error type at
    /// `out`, or reported as uncaught (widen.rs `any_error_into`).
    AnyErrorInto,
    /// `(data, desc, out)`: as `AnyNumericOrError`, for a write or an argument
    /// through `any`: a number the integer type can't hold stops too (any_number.rs).
    AnyNumericExact,
    /// `(data, desc, out) -> bool`: as `AnyNumericExact`, giving `false`, the `any` kept, where
    /// that stops: the key of a lookup (any_number.rs).
    AnyNumericFits,
    /// `(data, desc, out) -> bool`: a function with properties held as another type of the same
    /// ones, as the one whose call can't be made (any_unbox_slow/never_call.rs).
    AnyNeverCall,
    /// `(data, desc, out, memo)`: the slow path of an `any` converted to the type, taking the
    /// `any` and writing the value or stopping with the `TypeError` (any_unbox_slow.rs); `memo`
    /// is the word of the calling conversion's memo (any_memo.velt), or null in the outermost.
    AnyUnbox,
    /// `(data, desc, out, memo, msg) -> ok`: as `AnyUnbox`, giving back `false` and the
    /// `TypeError`'s message at `msg` instead of stopping, for a `catch` of the caller to take
    /// (#4712).
    AnyUnboxTry,
    /// `AnyUnbox` and `AnyUnboxTry` of a value a write or an argument passes: an object built from
    /// its members keeps their numbers, or stops (any_kept.rs).
    AnyUnboxKept,
    AnyUnboxTryKept,
    /// `AnyUnboxTryKept` in a slot of a write or a call through `any` (any_errors.rs
    /// `CastFail::written`): an array's or a record's view converts its values when they are read.
    AnyUnboxTryWritten,
    /// `(argv, argc, from, out) -> status`: the new elements among the arguments of an array's
    /// method called through `any`, converted, or refused (any_builtin.rs `refuse_elements`).
    AnyElements,
    /// `(any, up) -> ok`: does the element type take each element of the array, or entry of the
    /// object, the `any` at `any` holds (any_fits.rs)? `up`: the calls it is asked from.
    AnyItemsFit,
    /// `(any, depth) -> ok`: does the object or tuple the `any` at `any` holds have what the type
    /// requires, `depth` objects in objects looked into (any_union_object.rs)?
    AnyMembersFit,
    /// `(value)`: the array, tuple and record views in the value keep their numbers, or stop with
    /// the `TypeError` where a read reaches one the integer type can't hold (any_kept.rs).
    AnyNumbersKept,
    JsText,
    ViewDrop,
    MirrorDrop,
    CellRelease,
    WatchLocked,
    EnvReplaced,
    /// `(src, out)`: the value at `src` (taken) as an `any` at `out`; `ToAnyParam` as a type
    /// parameter's value, which an option or union unpacks into (shape/glue.rs).
    ToAny,
    ToAnyParam,
    /// `(src, out)`: the `any` at `src` (taken) converted to the type at `out`, or the
    /// `TypeError` (shape/glue.rs).
    FromAny,
    /// [`Glue::FromAny`] at a conversion that may make a view (any_view.rs `any_unbox_view`).
    FromAnyView,
    /// [`Glue::FromAny`] of a value whose numbers are kept or stop (any_kept.rs).
    FromAnyKept,
    /// Both of these.
    FromAnyViewKept,
}

/// Vtable slots below 0 (interface/virtual methods use slots 0..n).
pub(super) const SLOT_DROP: i128 = -1;
pub(super) const SLOT_CLONE: i128 = -2;
pub(super) const SLOT_FORMAT: i128 = -3;
pub(super) const SLOT_SHARE: i128 = -4;
/// A class's `Glue::ObjToString`, in its class table only (interface tables hold `SLOT_SHARE`
/// there): for a class with a `toString()` or a `valueOf()` below a base class without it, 0
/// for any other (hooks.rs `push_sub_to_string`).
pub(in crate::lower) const SLOT_TO_STRING: i128 = -4;
/// A class's name, as a static string object (not a function): `Uncaught <Class>` reports the
/// dynamic class of an error typed as one of its bases.
pub(in crate::lower) const SLOT_NAME: i128 = -5;
/// Transfer of the concrete value to another thread (`ObjTransfer` / `DynTransfer`).
pub(super) const SLOT_TRANSFER: i128 = -6;

impl Glue {
    fn name(self) -> &'static str {
        match self {
            Glue::Drop => "drop",
            Glue::Clone => "clone",
            Glue::Share => "share",
            Glue::SharePoll => "sharepoll",
            Glue::Format => "format",
            Glue::Eq => "eq",
            Glue::Same => "same",
            Glue::SameValue => "samevalue",
            Glue::KeySame => "keysame",
            Glue::Hash => "hash",
            Glue::BitsEq => "bitseq",
            Glue::BitsHash => "bitshash",
            Glue::DataBitsEq => "databitseq",
            Glue::DataBitsHash => "databitshash",
            Glue::ObjDrop => "objdrop",
            Glue::ObjDropDisposed => "objdropdisposed",
            Glue::CycleDispose => "cycledispose",
            Glue::CycleFields => "cyclefields",
            Glue::CycleFree => "cyclefree",
            Glue::CycleGone => "cyclegone",
            Glue::QueuedDrop => "queueddrop",
            Glue::AnyArrayLoop => "anyarrayloop",
            Glue::ExtrasDrop => "extrasdrop",
            Glue::KeptCopy => "keptcopy",
            Glue::SpreadTaken => "spreadtaken",
            Glue::ObjClone => "objclone",
            Glue::ObjFormat => "objformat",
            Glue::ObjToString => "objtostring",
            Glue::DynDrop => "dyndrop",
            Glue::DynClone => "dynclone",
            Glue::DynFormat => "dynformat",
            Glue::DynShare => "dynshare",
            Glue::Transfer => "transfer",
            Glue::TransferRoot => "transferroot",
            Glue::ObjTransfer => "objtransfer",
            Glue::DynTransfer => "dyntransfer",
            Glue::UntoldClone => "untoldclone",
            Glue::UntoldTransfer => "untoldtransfer",
            Glue::ManyCheck => "manycheck",
            Glue::ManyCheckStrict => "manycheckstrict",
            Glue::ManyCheckScoped => "manycheckscoped",
            Glue::ManyBoxScoped => "manyboxscoped",
            Glue::Trace => "trace",
            Glue::TraceIn => "tracein",
            Glue::ObjTrace => "objtrace",
            Glue::WeakRetain => "weakretain",
            Glue::WeakRelease => "weakrelease",
            Glue::WeakBoxTrace => "weakboxtrace",
            Glue::AnyTruthy => "anytruthy",
            Glue::AnySame => "anysame",
            Glue::AnyNumber => "anynumber",
            Glue::AnyHash => "anyhash",
            Glue::AnyGet => "anyget",
            Glue::AnyGetNamed => "anygetnamed",
            Glue::AnyIndex => "anyindex",
            Glue::AnyCall => "anycall",
            Glue::AnyApply => "anyapply",
            Glue::AnyApplyThis => "anyapplythis",
            Glue::AnyCallHeld => "anycallheld",
            Glue::AnyGetRest => "anygetrest",
            Glue::AnySetRest => "anysetrest",
            Glue::AnyCallRest => "anycallrest",
            Glue::AnyDropArgs => "anydropargs",
            Glue::AnySet => "anyset",
            Glue::AnySetIndex => "anysetindex",
            Glue::AnyTrySet => "anytryset",
            Glue::AnyHas => "anyhas",
            Glue::AnyDelete => "anydelete",
            Glue::AnyMember => "anymember",
            Glue::AnyAwait => "anyawait",
            Glue::AnyKeys => "anykeys",
            Glue::AnyReflect => "anyreflect",
            Glue::AnyAccessor => "anyaccessor",
            Glue::ProxyGet => "proxyget",
            Glue::ProxyGetTry => "proxygettry",
            Glue::SpreadCopy => "spreadcopy",
            Glue::SpreadFields => "spreadfields",
            Glue::SpreadKeep => "spreadkeep",
            Glue::SpreadTake => "spreadtake",
            Glue::ProxySet => "proxyset",
            Glue::ProxySetTry => "proxysettry",
            Glue::UncaughtTypeError => "uncaughttypeerror",
            Glue::AnyIface => "anyiface",
            Glue::AnyIfaceMember => "anyifacemember",
            Glue::FnTakesValue => "fntakesvalue",
            Glue::FnLength => "fnlength",
            Glue::FnName => "fnname",
            Glue::FnKind => "fnkind",
            Glue::ArrowDefault(_) => "arrowdefault",
            Glue::ArrowCode(_) => "arrowcode",
            Glue::AnyNumeric => "anynumeric",
            Glue::AnyNumericOrError => "anynumericorerror",
            Glue::AnyNumberError => "anynumbererror",
            Glue::Uncaught => "uncaught",
            Glue::CallPlain => "callplain",
            Glue::AnyErrorInto => "anyerrorinto",
            Glue::AnyNumericExact => "anynumericexact",
            Glue::AnyNumericFits => "anynumericfits",
            Glue::AnyNeverCall => "anynevercall",
            Glue::AnyUnbox => "anyunbox",
            Glue::AnyUnboxTry => "anyunboxtry",
            Glue::AnyUnboxKept => "anyunboxkept",
            Glue::AnyUnboxTryKept => "anyunboxtrykept",
            Glue::AnyUnboxTryWritten => "anyunboxtrywritten",
            Glue::AnyElements => "anyelements",
            Glue::AnyItemsFit => "anyitemsfit",
            Glue::AnyMembersFit => "anymembersfit",
            Glue::AnyNumbersKept => "anynumberskept",
            Glue::JsText => "jstext",
            Glue::ViewDrop => "viewdrop",
            Glue::MirrorDrop => "mirrordrop",
            Glue::CellRelease => "cellrelease",
            Glue::WatchLocked => "watchlocked",
            Glue::EnvReplaced => "envreplaced",
            Glue::ToAny => "toany",
            Glue::ToAnyParam => "toanyparam",
            Glue::FromAny => "fromany",
            Glue::FromAnyView => "fromanyview",
            Glue::FromAnyKept => "fromanykept",
            Glue::FromAnyViewKept => "fromanyviewkept",
        }
    }

    /// (VIR params, VIR return type).
    fn sig(self) -> (Vec<Ty>, Ty) {
        use Ty::*;
        match self {
            Glue::Drop
            | Glue::ObjDrop
            | Glue::ObjDropDisposed
            | Glue::QueuedDrop
            | Glue::AnyArrayLoop
            | Glue::ExtrasDrop
            | Glue::DynDrop
            | Glue::Transfer
            | Glue::TransferRoot
            | Glue::ManyCheck
            | Glue::ManyCheckStrict
            | Glue::ManyCheckScoped
            | Glue::ViewDrop
            | Glue::MirrorDrop
            | Glue::CellRelease
            | Glue::WatchLocked
            | Glue::EnvReplaced
            | Glue::AnyNumbersKept => (vec![Ptr], Unit),
            Glue::Clone | Glue::Share => (vec![Ptr, Ptr], Unit),
            Glue::SharePoll => (vec![Ptr, Ptr], U32),
            Glue::ToAny
            | Glue::ToAnyParam
            | Glue::AnyErrorInto
            | Glue::FromAny
            | Glue::FromAnyView
            | Glue::FromAnyKept
            | Glue::FromAnyViewKept => (vec![Ptr, Ptr], Unit),
            Glue::ObjClone
            | Glue::KeptCopy
            | Glue::DynClone
            | Glue::DynShare
            | Glue::ObjTransfer
            | Glue::ManyBoxScoped
            | Glue::UntoldClone
            | Glue::UntoldTransfer
            | Glue::DynTransfer => (vec![Ptr], Ptr),
            Glue::Format | Glue::ObjFormat | Glue::DynFormat => (vec![Ptr, Ptr, U32], Unit),
            Glue::Eq
            | Glue::Same
            | Glue::SameValue
            | Glue::KeySame
            | Glue::BitsEq
            | Glue::DataBitsEq => (vec![Ptr, Ptr], Bool),
            Glue::Hash | Glue::BitsHash | Glue::DataBitsHash => (vec![Ptr], U64),
            Glue::Trace | Glue::TraceIn | Glue::ObjTrace | Glue::WeakBoxTrace => {
                (vec![Ptr, Ptr, Ptr], Unit)
            }
            // Called at their address by std with the object as one 64-bit word on every target
            // (cycles_collect.velt), as wasm32 checks an indirect call's signature.
            Glue::CycleDispose | Glue::CycleFields | Glue::CycleFree | Glue::CycleGone => {
                (vec![U64], Unit)
            }
            Glue::WeakRetain | Glue::WeakRelease => (vec![U64], Unit),
            Glue::AnyTruthy => (vec![Ptr], Bool),
            Glue::AnySame => (vec![Ptr, Ptr, U8], Bool),
            Glue::AnyNumber => (vec![Ptr], F64),
            Glue::AnyHash => (vec![Ptr], U64),
            Glue::AnyGet | Glue::AnyGetNamed => (vec![Ptr, Ptr, Ptr], U8),
            Glue::AnyIndex => (vec![Ptr, F64, Ptr], U8),
            Glue::AnyCall => (vec![Ptr, Ptr, Ptr, U64, Ptr], U8),
            Glue::AnyApply => (vec![Ptr, Ptr, U64, Ptr], U8),
            Glue::AnyApplyThis => (vec![Ptr, Ptr, Ptr, Ptr, U64, Ptr], U8),
            Glue::AnyCallHeld => (vec![Ptr, Ptr, Ptr, U64, Ptr], U8),
            Glue::AnyGetRest => (vec![Ptr, Ptr, Ptr], U8),
            Glue::AnySetRest => (vec![Ptr, Ptr, Ptr, Ptr], U8),
            Glue::AnyCallRest => (vec![Ptr, Ptr, Ptr, Ptr, U64, Ptr], U8),
            Glue::AnyDropArgs => (vec![Ptr, U64, U64], Unit),
            Glue::AnySet | Glue::AnyTrySet => (vec![Ptr, Ptr, Ptr], U8),
            Glue::AnySetIndex => (vec![Ptr, F64, Ptr], U8),
            Glue::AnyHas => (vec![Ptr, Ptr, Ptr], U8),
            Glue::AnyDelete | Glue::AnyMember | Glue::AnyKeys | Glue::AnyAwait => {
                (vec![Ptr, Ptr], U8)
            }
            Glue::AnyAccessor => (vec![Ptr, Ptr, Ty::Bool, Ptr], U8),
            Glue::AnyReflect => (vec![Ptr, U64, U64, Ptr, Ptr], U64),
            Glue::ProxyGet | Glue::ProxySet | Glue::UncaughtTypeError => {
                (vec![Ptr, Ptr, Ptr], Unit)
            }
            Glue::ProxyGetTry | Glue::ProxySetTry => (vec![Ptr, Ptr, Ptr, Ptr], Bool),
            Glue::SpreadTaken => (vec![Ptr, Ptr, Ptr], Unit),
            Glue::SpreadFields | Glue::SpreadKeep | Glue::SpreadTake => (vec![Ptr, Ptr], Unit),
            Glue::SpreadCopy => (vec![Ptr, Ptr, Ptr, Ptr, Bool], Ptr),
            Glue::AnyIface
            | Glue::AnyIfaceMember
            | Glue::AnyNumeric
            | Glue::AnyNumericFits
            | Glue::AnyNeverCall => (vec![Ptr, Ptr, Ptr], Bool),
            Glue::FnTakesValue => (vec![Ptr], Bool),
            Glue::FnLength => (vec![Ptr], F64),
            Glue::FnName => (vec![Ptr, Ptr], Unit),
            Glue::FnKind => (vec![Ptr], U8),
            Glue::ArrowDefault(_) => (vec![Ptr, Ptr], Bool),
            Glue::ArrowCode(_) => (vec![Ptr], U32),
            Glue::AnyNumericOrError | Glue::AnyNumericExact => (vec![Ptr, Ptr, Ptr], Unit),
            // The `any`'s data and descriptor, the target, and the memo's word (any_memo.velt).
            Glue::AnyUnbox | Glue::AnyUnboxKept => (vec![Ptr, Ptr, Ptr, Ptr], Unit),
            // As `AnyUnbox`, then where the message goes: `false` when the conversion failed.
            Glue::AnyUnboxTry | Glue::AnyUnboxTryKept | Glue::AnyUnboxTryWritten => {
                (vec![Ptr, Ptr, Ptr, Ptr, Ptr], Bool)
            }
            Glue::AnyItemsFit => (vec![Ptr, Ptr], Bool),
            Glue::AnyMembersFit => (vec![Ptr, U64], Bool),
            Glue::AnyElements => (vec![Ptr, U64, U64, Ptr], U8),
            Glue::AnyNumberError | Glue::Uncaught | Glue::CallPlain => (vec![Ptr], Unit),
            Glue::JsText => (vec![Ptr, Ptr, Ptr], Bool),
            Glue::ObjToString => (vec![Ptr, Ptr, Bool, Ptr], U8),
        }
    }
}

impl<'c, 'h> FnLower<'c, 'h> {
    pub(super) fn build_glue(cx: &'c mut Cx<'h>, g: Glue, ty: TyId) -> Function {
        let mut lw = FnLower::bare(cx, vec![]);
        lw.glue = true;
        let (params, ret) = g.sig();
        let args: Vec<vir::Local> = params.iter().map(|&t| lw.new_local(t, None)).collect();
        let a = |i: usize| Operand::Copy(Place::local(args[i]));
        match g {
            Glue::Drop => lw.drop_body(args[0], ty),
            Glue::Clone => lw.clone_body(args[0], args[1], ty),
            Glue::Share => lw.share_body(args[0], args[1], ty),
            Glue::SharePoll => lw.share_poll_body(args[0], args[1], ty),
            Glue::Format => lw.format_body(a(0), args[1], a(2), ty),
            Glue::Eq => lw.eq_body(args[0], args[1], ty),
            Glue::Same => lw.same_body(args[0], args[1], ty),
            Glue::SameValue => lw.same_value_body(args[0], args[1], ty),
            Glue::KeySame => lw.key_same_body(args[0], args[1], ty),
            Glue::Hash => lw.hash_body(args[0], ty),
            Glue::BitsEq => lw.bits_eq_body(args[0], args[1], ty),
            Glue::BitsHash => lw.bits_hash_body(args[0], ty),
            Glue::DataBitsEq => lw.data_bits_eq_body(args[0], args[1], ty),
            Glue::DataBitsHash => lw.data_bits_hash_body(args[0], ty),
            Glue::ObjDrop => lw.obj_drop_body(args[0], ty),
            Glue::ObjDropDisposed => lw.obj_drop_disposed_body(args[0], ty),
            Glue::CycleDispose | Glue::CycleFields | Glue::CycleFree | Glue::CycleGone => {
                lw.cycle_part_body(g, args[0], ty);
            }
            Glue::QueuedDrop => lw.queued_drop_body(args[0], ty),
            Glue::AnyArrayLoop => lw.any_array_loop_body(args[0], ty),
            Glue::ExtrasDrop => lw.extras_drop_body(args[0], ty),
            Glue::KeptCopy => lw.kept_copy_body(args[0], ty),
            Glue::SpreadTaken => lw.spread_taken_glue([args[0], args[1], args[2]], ty),
            Glue::ObjClone => lw.obj_clone_body(args[0], ty),
            Glue::ObjFormat => lw.obj_format_body(a(0), args[1], a(2), ty),
            Glue::ObjToString => lw.obj_to_string_body(a(0), args[1], (a(2), a(3)), ty),
            Glue::DynDrop => lw.dyn_drop_body(args[0], ty),
            Glue::DynClone => lw.dyn_clone_body(args[0], ty),
            Glue::DynFormat => lw.dyn_format_body(a(0), args[1], a(2), ty),
            Glue::DynShare => lw.dyn_share_body(args[0], ty),
            Glue::Transfer => lw.transfer_body(args[0], ty),
            Glue::TransferRoot => lw.transfer_root_body(args[0], ty),
            Glue::ObjTransfer => lw.obj_transfer_body(args[0], ty),
            Glue::DynTransfer => lw.dyn_transfer_body(args[0], ty),
            Glue::UntoldClone => lw.untold_body(Glue::DynClone, args[0], ty),
            Glue::UntoldTransfer => lw.untold_body(Glue::DynTransfer, args[0], ty),
            Glue::ManyCheck => lw.many_check_body(args[0], ty),
            Glue::ManyCheckStrict => {
                lw.many_strict = true;
                lw.many_check_body(args[0], ty);
            }
            Glue::ManyCheckScoped => {
                lw.many_scoped = true;
                lw.many_check_body(args[0], ty);
            }
            Glue::ManyBoxScoped => lw.many_box_scoped_body(args[0], ty),
            Glue::Trace => lw.trace_body(args[0], args[1], args[2], ty),
            Glue::TraceIn => lw.trace_in_body(args[0], args[1], args[2], ty),
            Glue::ObjTrace => lw.obj_trace_body(args[0], args[1], args[2], ty),
            Glue::WeakBoxTrace => lw.weak_box_trace_body(args[0], args[1], args[2], ty),
            Glue::WeakRetain => lw.weak_retain_body(args[0], ty),
            Glue::WeakRelease => lw.weak_release_body(args[0], ty),
            Glue::AnyTruthy => lw.any_truthy_body(args[0], ty),
            Glue::AnySame => lw.any_same_body(args[0], args[1], args[2], ty),
            Glue::AnyNumber => lw.any_number_body(args[0], ty),
            Glue::AnyHash => lw.any_hash_body(args[0], ty),
            Glue::AnyGet | Glue::AnyIndex | Glue::AnyCall | Glue::AnyApply => {
                lw.any_member_glue(g, &args, ty)
            }
            Glue::AnyGetNamed => lw.any_get_named_body(args[0], args[1], args[2], ty),
            Glue::AnyCallHeld => {
                lw.take_awaited(g, &args);
                lw.push_scope(super::ScopeKind::Block);
                lw.call_held_body(&args, ty);
                lw.scopes.pop();
            }
            Glue::AnyDropArgs => lw.drop_args_body(args[0], args[1], args[2]),
            Glue::AnyGetRest | Glue::AnySetRest | Glue::AnyCallRest => {
                lw.push_scope(super::ScopeKind::Block);
                lw.rest_body(g, &args);
                lw.scopes.pop();
            }
            Glue::AnyApplyThis => {
                lw.push_scope(super::ScopeKind::Block);
                lw.any_apply_this_body(&args, ty);
                lw.scopes.pop();
            }
            Glue::AnySet | Glue::AnySetIndex | Glue::AnyTrySet => lw.any_set_glue(g, &args, ty),
            Glue::AnyHas => lw.any_has_glue((args[0], args[1], args[2]), ty),
            Glue::AnyDelete => lw.any_delete_glue(args[0], args[1], ty),
            Glue::AnyMember => lw.any_kept_member_glue(args[0], args[1], ty),
            Glue::AnyAwait => lw.any_await_glue(args[0], args[1], ty),
            Glue::AnyKeys => lw.any_keys_glue(args[0], args[1], ty),
            Glue::AnyAccessor => lw.any_accessor_body((args[0], args[1], args[2], args[3]), ty),
            Glue::AnyReflect => lw.any_reflect_glue(&args, ty),
            Glue::ProxyGet => lw.proxy_get_glue(args[0], args[1], args[2], ty),
            Glue::ProxyGetTry => lw.proxy_get_try_glue([args[0], args[1], args[2], args[3]], ty),
            Glue::SpreadFields | Glue::SpreadTake => {
                lw.spread_fields_glue((args[0], args[1]), g == Glue::SpreadTake, ty);
            }
            Glue::SpreadKeep => lw.spread_keep_glue((args[0], args[1]), ty),
            Glue::SpreadCopy => {
                lw.spread_copy_glue([args[0], args[1], args[2], args[3], args[4]], ty)
            }
            Glue::ProxySet => lw.proxy_set_glue(args[0], args[1], args[2], ty),
            Glue::ProxySetTry => lw.proxy_set_try_glue([args[0], args[1], args[2], args[3]], ty),
            Glue::UncaughtTypeError => lw.uncaught_type_error_body([args[0], args[1], args[2]]),
            Glue::AnyIface => lw.any_iface_body(args[0], args[1], args[2], ty, false),
            Glue::AnyIfaceMember => lw.any_iface_body(args[0], args[1], args[2], ty, true),
            Glue::AnyNeverCall => lw.any_never_call_body(args[0], args[1], args[2], ty),
            Glue::FnTakesValue => lw.fn_takes_value_body(args[0], ty),
            Glue::FnLength => lw.fn_length_body(args[0]),
            Glue::FnName => lw.fn_name_body(args[0], args[1]),
            Glue::FnKind => lw.fn_kind_body(args[0]),
            Glue::ArrowDefault(i) => lw.arrow_default_body(args[0], args[1], i, ty),
            Glue::ArrowCode(i) => lw.arrow_code_body(args[0], i, ty),
            Glue::AnyNumeric => lw.any_numeric_body(args[0], args[1], args[2], ty, Numeric::Asks),
            Glue::AnyNumericFits => {
                lw.any_numeric_body(args[0], args[1], args[2], ty, Numeric::Fits)
            }
            Glue::AnyNumericOrError => {
                lw.any_numeric_body(args[0], args[1], args[2], ty, Numeric::Stops)
            }
            Glue::AnyNumericExact => {
                lw.any_numeric_body(args[0], args[1], args[2], ty, Numeric::Exact)
            }
            Glue::AnyNumberError => lw.any_type_error(a(0), ty),
            Glue::Uncaught => lw.uncaught_body(args[0], ty),
            Glue::CallPlain => lw.call_plain_body(args[0], ty),
            Glue::AnyErrorInto => lw.any_error_into_body(args[0], args[1], ty),
            Glue::AnyUnbox | Glue::AnyUnboxKept => {
                lw.keeps_members = g == Glue::AnyUnboxKept;
                lw.any_unbox_body(args[0], args[1], (args[2], args[3]), ty)
            }
            Glue::AnyUnboxTry | Glue::AnyUnboxTryKept | Glue::AnyUnboxTryWritten => {
                lw.keeps_members = g != Glue::AnyUnboxTry;
                lw.cast_fail.written = g == Glue::AnyUnboxTryWritten;
                lw.any_unbox_try_body(&args, ty)
            }
            Glue::AnyItemsFit => lw.items_fit_body(args[0], args[1], ty),
            Glue::AnyMembersFit => lw.members_fit_body(args[0], args[1], ty),
            Glue::AnyElements => lw.any_elements_body([args[0], args[1], args[2], args[3]], ty),
            Glue::AnyNumbersKept => lw.numbers_kept_body(args[0], ty),
            Glue::JsText => lw.js_text_body(args[0], (a(1), a(2)), ty),
            Glue::ViewDrop => lw.view_drop_body(args[0], ty),
            Glue::CellRelease => {
                // As drop glue: `p` is a slot holding the cell (std's deferred releases).
                let slot = lw.operand_place(a(0), Ty::Ptr);
                let cell = Operand::Copy(super::operand::proj(&slot, Proj::Deref(Ty::Ptr)));
                lw.release_cell_ptr(cell, ty);
                lw.terminate(vir::Terminator::Return(super::unit()));
            }
            Glue::WatchLocked => lw.watch_locked_body(args[0], ty),
            Glue::EnvReplaced => lw.env_replaced_body(args[0]),
            Glue::MirrorDrop => {
                lw.mirror_drop = true;
                lw.drop_body(args[0], ty);
            }
            Glue::ToAny | Glue::ToAnyParam => lw.glue_to_any_body(args[0], args[1], ty, g),
            Glue::FromAny | Glue::FromAnyView | Glue::FromAnyKept | Glue::FromAnyViewKept => {
                lw.glue_from_any_body(args[0], args[1], (ty, g))
            }
        }
        let sym = format!("_G{}_{}", g.name(), lw.cx.type_symbol(ty));
        // A tracked class's object drop that reaches its own class through its fields' types is
        // out of line too: the drop glue of the array of its children then inlines into the
        // loops that release them (bench/showcase/tsx/render.velt). One that doesn't (a `Proxy`)
        // stays inlinable, so an object that never escapes needs no allocation at all
        // (bench/proxy/proxy_forward_receiver.velt).
        let out_of_line = matches!(g, Glue::AnyArrayLoop)
            || (matches!(g, Glue::ObjDrop | Glue::ObjDropDisposed)
                && lw.cx.tracked_class(ty)
                && lw.cx.reaches_itself_typed(ty));
        let mut f = lw.finish(sym, params, ret);
        // Out of line, so the drop glue that calls it inlines as it did without it.
        if out_of_line {
            f.inline = vir::Inline::Never;
        }
        // Its failures return to the caller rather than stop: inlined, its slow path would sit
        // in the caller's hot code, as `AnyUnbox`'s doesn't (#4712).
        let tries = [
            Glue::AnyUnboxTry,
            Glue::AnyUnboxTryKept,
            Glue::AnyUnboxTryWritten,
            Glue::AnyElements,
        ];
        if tries.contains(&g) {
            f.inline = vir::Inline::Never;
        }
        // Run for a proxy alone, out of the code that spreads a plain object (#5711), for an object
        // with kept keys alone (#5360), and for a key named as an inherited member (#6516).
        // So is the report of an error nothing catches: every place one may arrive calls it.
        if matches!(
            g,
            Glue::SpreadCopy
                | Glue::SpreadTaken
                | Glue::ExtrasDrop
                | Glue::KeptCopy
                | Glue::AnyGetNamed
                | Glue::Uncaught
                | Glue::UncaughtTypeError
        ) {
            f.inline = vir::Inline::Never;
            f.rare = true;
        }
        f
    }
}
