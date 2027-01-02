//! What the lowering builds: one [`Work`] for each VIR function.

use velt_common::Span;
use velt_sema::hir::{Def, DefId, TyId, TyKind};

use super::frozen::KnownFn;
use super::{Cx, Glue, ThunkKind};
use crate::vir::{SrcLoc, Ty};

/// A function the lowering must build; each distinct `Work` becomes exactly one VIR function.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) enum Work {
    /// A user function instance (monomorphized with concrete type args).
    Fn(DefId, Vec<TyId>),
    /// One whose caller takes the tuple it returns apart (apart_returns.rs).
    Apart(DefId, Vec<TyId>),
    /// Per-type compiler-generated glue.
    Glue(Glue, TyId),
    /// Borrow-ABI adapter around a function instance (function values, virtual/dyn calls).
    Thunk(ThunkKind, DefId, Vec<TyId>),
    /// Drop / clone of a heap closure environment for closure `(def, targs)`.
    EnvDrop(DefId, Vec<TyId>),
    /// `(env: ptr)`: drop the owned captures of a frame environment (frame_envs.rs), which is
    /// not freed.
    EnvDropFrame(DefId, Vec<TyId>),
    EnvClone(DefId, Vec<TyId>),
    /// `(env, visit, ctx)`: the trace glue of closure `(def, targs)`'s heap environment, which
    /// visits the counted objects its captures own (glue/trace_env.rs).
    EnvTrace(DefId, Vec<TyId>),
    /// `(env: ptr) -> ptr`: the environment of closure `(def, targs)` made safe for another
    /// thread (glue/transfer.rs).
    EnvTransfer(DefId, Vec<TyId>),
    /// `(code, env, out: ptr)`: the function the function value `{ code, env }` leads to through
    /// wrappers, written to `out` (closure/fn_wrappers.rs).
    FnRoot,
    /// `(a: ptr, b_code, b_env) -> bool`: `===` of two function values through wrappers
    /// (closure/fn_wrappers.rs).
    FnSame,
    /// `(len: u64, index: i64|u64, at: ptr)`: index-out-of-bounds panic (true = signed index;
    /// `at` points to the ` at <location>` string suffix).
    Oob(bool),
    /// `(arr: ptr, len: u64, index: i64|u64, at: ptr)`: the out-of-bounds stop of an array that may
    /// be the `undefined` box, Node's `TypeError` of an element of it read (or written, the second
    /// flag) at `index` where it is (true = signed index; undefined_array.rs).
    UndefinedIndex(bool, bool),
    /// A caller-tracking function instance (track_caller.rs) for one call site.
    Tracked(DefId, Vec<TyId>, SrcLoc),
    /// `Work` compiled to run in std's read mode (read_mode.velt) as well (boxing/locks.rs): its counts and
    /// writes of lock-set objects ask the thread's mode (rc.rs). Every function whose address is
    /// taken, every callback and every poll is one; a plain `Work` is code only ever called
    /// directly from code outside read mode, which counts lock-set objects inline.
    Checked(Box<Work>),
    /// `Work` reached only by direct calls from a `read` callback literal: it always runs in read
    /// mode, so it counts lock-set objects by read mode's rules without asking.
    Read(Box<Work>),
    /// A `read` callback literal that code outside read mode calls: `Read`, and what it
    /// captured is that code's, never a store's object (`FnLower::own_captures`).
    ReadOwn(Box<Work>),
    /// The code of a closure a `ReadOwn` callback makes that may run after the callback
    /// returns (it is stored, closure.rs `closure_value`): its `Checked` code, whose entry asks
    /// the thread's mode at each call and, in read mode, runs the closure as `ReadOwn` at an
    /// unknown depth instead (`LkMode::Deferred` counting, its stores into the caller's containers made
    /// outside every read), which knows what it captured is the caller's (#3126).
    ByMode(Box<Work>),
    /// `Work` changing the caller's containers inside a `read` callback (`LkMode::Deferred`).
    Deferred(Box<Work>),
    /// A function instance whose params in the mask (bit `i`: `params[i]`, captures first)
    /// borrow a value other threads read at the same time (frozen.rs), caller-tracking for
    /// the call site when it is given, and given closure literals for some function params:
    /// it calls their code directly (frozen.rs `KnownFn`).
    Frozen(DefId, Vec<TyId>, u64, Option<SrcLoc>, Vec<KnownFn>),
    /// `(arr: ptr, stride: u64, align: u64)`: grow an array's buffer (amortized doubling;
    /// `velt_heap_realloc` refuses a buffer past the array length limit).
    ArrayGrow,
    /// `()`: the panic of an array that would grow past `MAX_ARRAY_LEN` (never returns, so its
    /// calls stay cold and small).
    ArrayTooLong,
    /// `()`: the panic of a `Shared<T>` reference count past `isize::MAX` (glue/rc.rs).
    RcOverflow,
    /// `(arr: ptr, v: elem)`: push `v` onto the array of type `TyId` at `arr`, the write at an
    /// array's length (`xs[xs.length] = v`, #1526). Out of line and `rare`, so a loop that
    /// stores elements keeps one compare and one call on the path that appends, not the push's
    /// capacity test, growth and stores (assign.rs `assign_at_length`).
    ArrayAppend(TyId),
    /// `(block: ptr)`: the call of the function in the first word of `block`, the owner of an
    /// array's buffer (`addressArrayOwned`, lower/array), never inlined: the array drops that
    /// call it don't call through a pointer themselves (a release build's std cache keeps such
    /// callers in the program).
    ArrayOwnerDrop,
    /// `(w: u64, i: u64) -> u64`: key order word `w` with field index `i` moved last
    /// (key_order_word.rs).
    KeyOrderMove,
    /// The exported `velt_main() -> i32` entry (entry.rs).
    Main,
    /// `(state: ptr, cx: ptr) -> u32`: the task root that runs a synchronous `main` which reaches
    /// promises or tasks; stores its result at `state` (entry.rs).
    SyncMainRoot,
    /// `(state: ptr) -> i32`: the code after the root of `main` is done, on a JS host, or from
    /// std for a root that failed during a foreign loop (entry.rs, entry_foreign.rs).
    MainFinish,
    /// `(state: ptr) -> u32`: whether the root of `main` failed, for std while the first thread
    /// is lent to a foreign loop (entry_foreign.rs).
    MainFailed,
    /// `(state: ptr, cx: ptr) -> u32` poll function of an async function instance (async_fn/).
    Poll(DefId, Vec<TyId>),
    /// `(state: ptr)` drop function of an async function instance.
    AsyncDrop(DefId, Vec<TyId>),
    /// `(state: ptr)`: the unstarted state of an async function instance goes to another task
    /// (async_fn/hand.rs).
    AsyncHand(DefId, Vec<TyId>),
    /// `(state: ptr)`: request the awaited close of an async generator instance (sets
    /// `CLOSE_BIT`; async_fn/generator.rs).
    AsyncCloseStart(DefId, Vec<TyId>),
    /// `(state: ptr, error: ptr) -> u32`: resume a generator instance with an error thrown in
    /// (`throw()`; async_fn/gen_send.rs).
    GenThrow(DefId, Vec<TyId>),
    /// `(state: ptr) -> u32`: close a generator instance for `return()` and report how
    /// (async_fn/generator.rs `build_gen_return`).
    GenReturn(DefId, Vec<TyId>),
    /// `(state: ptr, out: ptr)`: the error a generator instance threw, from its result slot, as
    /// an `any` (async_fn/gen_error.rs).
    GenError(DefId, Vec<TyId>),
    /// Poll / drop of the promise-value wrapper of a throwing async function (async_fn/value.rs).
    ValuePoll(DefId, Vec<TyId>),
    ValueDrop(DefId, Vec<TyId>),
    /// Poll / drop of the heap future around `schedAll`'s join for `Promise.all` with element `T`.
    AllPoll(TyId),
    AllDrop(TyId),
    /// Poll / drop of the wrapper that boxes a kept `Promise.race` over results of type `T`
    /// so it can be started (async_fn/kept.rs).
    RaceBoxPoll(TyId),
    RaceBoxDrop(TyId),
    /// Poll of a boxed promise made settled: its state is its result (async_fn/all.rs).
    SettledPoll,
    /// Poll / drop of the wrapper widening a `Promise<T, E1>` into a `Promise<T, E2>`
    /// (async_fn/widen.rs).
    WidenPoll(TyId, TyId),
    WidenDrop(TyId, TyId),
    /// Poll / drop of the wrapper adopting a foreign result slot of an async extern's promise of
    /// type `T` (async_fn/foreign_promise.rs).
    AdoptPoll(TyId),
    AdoptDrop(TyId),
    /// `(slot: ptr)`: disposes of the unclaimed result of a started promise of a rejecting
    /// promise type (async_fn/start.rs).
    Unclaimed(TyId),
    /// `(this: ptr)`: the field initializers `new` runs for class `T` (after its constructor),
    /// throwing `E`; built only for classes whose initializers construct each other in a
    /// cycle (ctor_init.rs).
    Init(TyId, Option<TyId>),
    /// Constructor of a generator instance returning its `Generator<T, E>` object, and the
    /// function freeing such an object (async_fn/gen_object.rs).
    GenNew(DefId, Vec<TyId>),
    GenFree(DefId, Vec<TyId>),
    /// `(state, visit, ctx)`: the trace glue of a generator instance's state, in a program with
    /// weak references (async_fn/gen_trace.rs).
    GenTrace(DefId, Vec<TyId>),
    /// `(state: ptr)`: the initializer of some of the module state's slots (module_state.rs).
    ModuleInit(super::module_state::Slots),
    /// `(state: ptr)`: the initializer of one module state slot, in a program for `velt dev`
    /// alone: `ModuleInit` calls it, and a reload that changed it runs it over the running value
    /// (module_state.rs, std's module_blocks.velt `takeOver`).
    ModuleSlot(u32),
    /// The drop of one slot of the module state, for `velt dev` alone: `ModuleDrop` calls it.
    ModuleSlotDrop(u32),
    /// `(out: ptr)`: the value of a constant evaluated at each use, in a program for `velt dev`
    /// alone (constant_fn.rs).
    Constant(DefId),
    /// `(state: ptr)`: the module state's drop at exit when a slot is a `weak` module `let`
    /// (weak_globals.rs); otherwise the state tuple's drop glue.
    ModuleDrop,
    /// `()`: releases the references the static atomics hold, at exit (static_atomic.rs).
    StaticsDrop,
    /// Never returning: the slots of this signature in the `any` table nobody built (glue/unbuilt.rs).
    UnbuiltSlot(Vec<Ty>, Ty),
    /// An access of module state (module_state.rs `Access`), through the executor in Velt's
    /// hooks or the runtime's entries: built once the rest of the program is.
    ModuleAccess(super::module_state::Access),
    /// `(dst: ptr, src: ptr, n: u64)`: the module state's copy glue for the workers' isolates
    /// (module_copy.rs `build_module_copy`, #5224).
    ModuleCopy,
    /// The C function of `Program::c_exports[i]` (`@export("c_name")`, c_export.rs): its
    /// unmangled symbol, its C signature, a call of the Velt function.
    CExport(u32),
    /// The machine-word form of a std function whose address is taken on wasm32 (`fnAddress`,
    /// address_thunk.rs): `usize`/`isize` parameters and result as 32-bit words.
    AddressThunk(DefId, Vec<TyId>),
    /// The C function of a function converted to a C function pointer of C function type `.1`
    /// (`CFunction<F>`, c_thunk.rs): `F`'s C signature, a call of the function.
    CThunk(DefId, TyId),
    /// The C function C calls for `NativeCallback`s whose closure has type `.0` and whose `F` has
    /// its `CallbackContext` at `.1` (c_callback.rs).
    CTrampoline(TyId, u32),
    /// The entry std's drain calls for such a callback's queued calls (c_callback.rs).
    CDrain(TyId, u32),
}

impl Work {
    /// Is it run in one mode alone (`Cx::in_mode`): built for one already, or of the kind that counts
    /// nothing a lock may hold?
    pub(super) fn has_one_mode(&self) -> bool {
        matches!(
            self,
            Work::Checked(_)
                | Work::Read(_)
                | Work::ReadOwn(_)
                | Work::ByMode(_)
                | Work::Deferred(_)
                | Work::Main
                | Work::ModuleInit(..)
                | Work::ModuleSlot(_)
                | Work::ModuleSlotDrop(_)
                | Work::Constant(_)
                | Work::ModuleDrop
                | Work::ModuleCopy
                | Work::StaticsDrop
                | Work::UnbuiltSlot(..)
                | Work::CExport(_)
                | Work::CThunk(..)
                | Work::CTrampoline(..)
                | Work::CDrain(..)
                | Work::AddressThunk(..)
                | Work::ArrayGrow
                | Work::ArrayTooLong
                | Work::RcOverflow
                | Work::ArrayAppend(_)
                | Work::ArrayOwnerDrop
                | Work::KeyOrderMove
                | Work::Oob(_)
                | Work::UndefinedIndex(..)
        )
    }
}

impl Cx<'_> {
    /// Where an internal error while `work` is built is: the function, or what a compiler-generated
    /// one is for. Never the spelling of a type or of the work itself: they hold the string literals
    /// of the program's types, and the note goes into reports ([`Cx::named_type`]).
    pub(super) fn place_of(&self, work: &Work) -> velt_common::ice::Place {
        const GENERATING: &str = "generating the function";
        let (doing, def) = match work {
            Work::Checked(w)
            | Work::Read(w)
            | Work::ReadOwn(w)
            | Work::ByMode(w)
            | Work::Deferred(w) => return self.place_of(w),
            Work::Fn(def, _)
            | Work::Apart(def, _)
            | Work::Tracked(def, ..)
            | Work::Frozen(def, ..)
            | Work::Poll(def, _) => ("lowering", *def),
            Work::Thunk(_, def, _)
            | Work::EnvDrop(def, _)
            | Work::EnvDropFrame(def, _)
            | Work::EnvClone(def, _)
            | Work::EnvTrace(def, _)
            | Work::EnvTransfer(def, _)
            | Work::AsyncDrop(def, _)
            | Work::AsyncHand(def, _)
            | Work::AsyncCloseStart(def, _)
            | Work::GenThrow(def, _)
            | Work::GenReturn(def, _)
            | Work::GenError(def, _)
            | Work::ValuePoll(def, _)
            | Work::ValueDrop(def, _)
            | Work::GenNew(def, _)
            | Work::GenFree(def, _)
            | Work::GenTrace(def, _)
            | Work::AddressThunk(def, _)
            | Work::CThunk(def, _) => ("generating a helper of", *def),
            Work::Glue(glue, t) => {
                return velt_common::ice::Place {
                    doing: GENERATING,
                    name: format!("{glue:?} of {}", self.named_type(*t)),
                    span: Span::DUMMY,
                }
            }
            other => {
                // The variant's name, without what it holds.
                let mut name = format!("{other:?}");
                name.truncate(name.find('(').unwrap_or(name.len()));
                return velt_common::ice::Place {
                    doing: GENERATING,
                    name,
                    span: Span::DUMMY,
                };
            }
        };
        let (name, span) = match self.hir.def(def) {
            Def::Fn(f) => (f.name.clone(), f.span),
            _ => (String::new(), Span::DUMMY),
        };
        velt_common::ice::Place { doing, name, span }
    }

    /// Type `t` as a note may name it: a declared type by its name, any other by its kind.
    fn named_type(&self, t: TyId) -> String {
        let (name, kind) = match self.raw_kind(t) {
            TyKind::Adt(d, _) | TyKind::Dyn(d, _) => match self.hir.def(*d) {
                Def::Adt(a) => (a.name.as_str(), "an object type"),
                Def::Enum(e) => (e.name.as_str(), "a union"),
                Def::Interface(i) => (i.name.as_str(), "an interface"),
                _ => ("", "a type"),
            },
            TyKind::Array(_) => ("", "an array"),
            TyKind::Tuple(_) => ("", "a tuple"),
            TyKind::Option(..) => ("", "an optional value"),
            TyKind::Promise(..) => ("", "a promise"),
            TyKind::FnPtr { .. } | TyKind::Closure(_) => ("", "a function"),
            TyKind::Literal(_) => ("", "a literal type"),
            TyKind::Str
            | TyKind::Bool
            | TyKind::Symbol
            | TyKind::Simd(_)
            | TyKind::Int(_)
            | TyKind::Float(_) => return self.type_name(t),
            _ => ("", "a type"),
        };
        match crate::mangle::is_declared_name(name) {
            true => name.to_string(),
            false => kind.to_string(),
        }
    }
}
