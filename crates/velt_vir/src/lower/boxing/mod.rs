//! Counted types (docs/internals/design/semantics.md "Which types are counted"): which concrete
//! types carry a reference count because the program shares their values.
//!
//! Lowering records *facts* while it builds functions — every share of a value of type `T`
//! ([`Cx::note_share`]) and every borrow of a place reached through a value of type `C` that
//! has to stay alive while user code runs ([`Cx::note_projection`], see `stabilize.rs`).
//! [`Cx::close_boxing`] turns them into the next [`Boxing`]; `lower_program` repeats lowering
//! until the set is stable. Programs that share nothing lower once, with today's
//! representation everywhere.

mod changes;
mod cycles;
mod cycles_keys;
mod cycles_lint;
mod cycles_names;
mod cycles_parts;
mod cycles_scc;
mod cycles_sites;
mod cycles_walked;
mod dyn_to_any;
mod fields;
mod kinds;
mod locks;
mod module_reach;
mod notes;
mod reads_built;
pub(in crate::lower) mod refs;
mod replay;
mod seed;
mod set_kinds;
mod shapes;
mod told;
mod transfers;
mod tuples;
mod weak;

use crate::lower::fresh_fns::FnKey;
use crate::lower::record;
use crate::lower::record::Overview;
use crate::vir::FuncId;
use rustc_hash::{FxHashMap, FxHashSet};

use velt_sema::hir::{self, AdtKind, DefId, TyId, TyKind};

use super::ask::{Known, Set, Sorted};
use super::tell::{Note, Notes, Table};
use super::whole::Whole;
use super::Cx;

pub(super) use cycles_keys::CycleKey;
pub(super) use kinds::ShareKind;
pub(super) use seed::without_seed;
pub use seed::CountedSeed;
pub(super) use tuples::calls_back;

/// `Boxing::env_traced`: closure instances per cycle key.
type EnvTraced = FxHashMap<CycleKey, Vec<(DefId, Vec<TyId>)>>;

/// The counted types of one lowering pass.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Boxing {
    /// Class hierarchies (by root class) whose objects carry a count in front of them.
    pub(super) roots: Set<DefId>,
    /// Arrays and object types whose values are counted boxes (`Ptr` to the inline value with
    /// the count in front) instead of inline values.
    pub(super) boxes: Set<TyId>,
    /// Types of values borrowed in place inside a counted object: a pointer to one may have
    /// other owners, so params of these types are never `noalias`.
    pub(super) interior: Set<TyId>,
    /// Interface types whose values are compared by identity: an object type converted to one
    /// is counted, so the interface value points at the object itself (`make_dyn`).
    identity_dyns: Set<TyId>,
    /// The program compares `any` values that may both be objects, or keys collections by
    /// them (any_eq.rs): every dynamic type holds objects by identity (#1256).
    any_identity: Known<bool>,
    /// The program compares function values: every evaluation of a closure without captures
    /// gets an environment of its own as its identity (closure.rs).
    fn_identity: Known<bool>,
    /// The program compares function values and makes a closure wrapping another function
    /// value to fit a function type: wrappers lead to the function they wrap
    /// (closure/fn_wrappers.rs).
    pub(super) fn_wrappers: Known<bool>,
    /// The program holds functions with properties (callable objects) and function values as
    /// `any`, and makes wrappers: one of an `any` that holds such an object leads to it
    /// (closure/fn_wrappers.rs `fn_to_any`).
    pub(super) callable_anys: Known<bool>,
    /// The program makes a rest wrapper (`hir::FnWrapped::Rest`) and tests a function value for
    /// one (`Intrinsic::IsRestWrapper`): rest wrappers carry the wrapper bit and header
    /// (closure/fn_wrappers.rs) though function values are not compared.
    pub(super) rest_wrappers: Known<bool>,
    /// The program holds a generic closure as `unknown` (glue/vtable.rs `ClosureAny`): every
    /// function's `any` table has the slots that carry its table back.
    pub(super) generic_any: Known<bool>,
    /// The program writes a member through `any` (`AnySet` / `AnySetIndex`): the `any` tables
    /// have the write slots (any_set.rs).
    pub(super) any_writes: Known<bool>,
    /// A write through a record view tries its source's own write first (`AnyTrySet`,
    /// record_view.rs): the `any` tables have the try-write slot (any_set.rs).
    pub(super) any_try_writes: Known<bool>,
    /// Code built in a program sema gave no member slots (`hir::Program::dyn_members`) reads or
    /// calls a member through `any`: a std hook a generic body reaches at a dynamic type
    /// argument (`a == b` with `T = unknown`, #2578). The `any` tables have the member slots,
    /// filled with fields only (any_member.rs `any_member_entries`).
    pub(super) any_members: Known<bool>,
    /// The program writes through `any` and holds functions there: a function may have
    /// properties (any_fn_props.rs), a declared function's are module state the runtime keeps,
    /// and every `with`, `read` and `write` takes the module lock first
    /// (std/lang/hooks/sched_module.velt `withStart`), since a callback may reach them.
    pub(super) fn_props: Known<bool>,
    /// The program tests `key in x` on an `any` (`AnyHas`): the `any` tables have the `has`
    /// slot (any_has.rs).
    pub(super) any_has: Known<bool>,
    /// A function in `shared(...)` is made or called: only then do environments' transfer entries
    /// answer for a call's copy and the check's entries have a strict walk (glue/transfer_env.rs,
    /// glue/many.rs).
    pub(super) shared_fns: Known<bool>,
    /// A lock's `with` or `write`, or `shared(x)`, walks a value whose type can hold a cycle and
    /// reach a function: the check's entries have a scoped walk, which that walk falls back to
    /// past its budget (glue/many.rs, #2438).
    pub(super) cycle_walks: Known<bool>,
    /// The prelude deletes a property of an `any` that is not a proxy (`AnyDelete`): the `any`
    /// tables have the delete slot (any_delete.rs).
    pub(super) any_delete: Known<bool>,
    /// The program makes an array whose buffer has an owner (`addressArrayOwned`): an array's
    /// drop tests for one (lower/array `free_buffer`). Without, a drop frees a buffer of
    /// nonzero capacity, and nothing else (#4107).
    pub(in crate::lower) array_owners: Known<bool>,
    /// The program lists the keys of an `any` (`AnyKeys`): the `any` tables have the keys slot
    /// (any_keys.rs).
    pub(super) any_keys: Known<bool>,
    /// The program reflects on `any` values (velt/reflect): the `any` tables have the
    /// reflection slot (any_reflect.rs).
    pub(super) any_reflect: Known<bool>,
    /// A record's read through `any` may answer that the key is named as a member every object
    /// inherits (`ST_NAMED`): the place that reads asks again (any_named_get.rs).
    pub(super) any_named_reads: Known<bool>,
    /// The program converts an `any` to a number (`Intrinsic::AnyToNumber`, an operator on
    /// `any`): every `any` table has the `ToNumber` slot, not only those of primitives
    /// (any_number.rs).
    pub(super) any_number: Known<bool>,
    /// The program enters an async context (`Intrinsic::ContextEnter`, velt/async_context):
    /// every async function's state captures the current frame and polls in it
    /// (async_context.rs). The type of a frame word (`Frame | null`).
    pub(super) contexts: Known<Option<TyId>>,
    /// The program calls a value held as `any` (`SLOT_APPLY`, any_member.rs `any_slot`): only then
    /// does a function's apply slot call one that returns a promise, whose table, glue and
    /// executor a program that never calls it would carry for nothing (any_glue.rs).
    pub(super) any_applies: Known<bool>,
    /// The overload set types whose function the program holds as `any` (set_identity.rs): only
    /// values of these keep it.
    pub(super) set_fns: Sorted<TyId>,
    /// The program holds promises of two or more types as `any` (a cast's `Promise<T, unknown>`
    /// and the promise it converts, any_promise_cast.rs): only then does `===` of two `any`s of
    /// different types look for one promise seen through two of them (any_eq.rs).
    pub(super) any_promise_types: Known<bool>,
    /// The program holds a function with properties as `any` at a type whose call can't be made
    /// (any_unbox_slow/never_call.rs): only then does `===` of two `any`s of different types look
    /// for one such function seen through two of them (any_eq.rs).
    pub(super) any_never_calls: Known<bool>,
    /// The method names called through `any` with a key known at compile time (`""`: a key
    /// known only at run time, which may name any): the built-in methods the `AnyCall` slots
    /// of strings, arrays, numbers and booleans look for (any_builtin.rs).
    pub(super) any_call_keys: Sorted<String>,
    /// The keys written through `any` (`""`: one known only at run time, or an element): only an
    /// object of a type that has one must be one object where it is held as `unknown` too
    /// (`Cx::note_dyn_identity`).
    any_write_keys: Sorted<String>,
    /// Object types that contain themselves by value (`interface Node { next?: Node }`, #376):
    /// every instance is a counted box, so the field holds a pointer and the size is finite.
    recursive: Set<DefId>,
    /// Counted types a transfer to another thread can copy (transfers.rs).
    transferred: Set<TyId>,
    /// Weak-capable class hierarchies (by root class) and other counted types: their release
    /// tells a weakly held object apart (weak.rs). Empty in a program without weak references.
    weak_roots: Set<DefId>,
    /// Those of `weak_roots` that a weak map's key or value may be or lead to: the weak core
    /// follows their references (`RC_GATED`). The others are `WeakRef` and `weak` targets alone.
    weak_graph_roots: Set<DefId>,
    weak: Set<TyId>,
    /// The cycle-capable blocks (cycles.rs), from the counted types and the facts of the pass
    /// that closed, in a build that asks for them (`ClosedCycles`), so that a pass's code can
    /// depend on them (the collector's release sequence, docs/internals/design/cycles.md "The
    /// collector"); no code reads them yet (`VELT_DEBUG_COUNTED` prints the same analysis of the
    /// final pass).
    pub(super) cycles: cycles::ClosedCycles,
    /// `object` is a weak key or `WeakRef` target (issue #926): the concrete types that reach
    /// `object` (`dyn_types`) are counted and weak-capable, the `any` tables have the weak slot,
    /// and the trace glue looks into dynamic values (weak_object.rs). False in every other
    /// program, which compiles as before.
    pub(super) weak_object: Known<bool>,

    /// The program has weak maps (or a weak `object`): the weak core walks trace glue.
    pub(super) weak_graph: Known<bool>,
    pub(super) dyn_types: Set<TyId>,
    /// The class hierarchies (by root class) with an object some dynamic value holds, in a program
    /// that writes fields by names its run knows: such a write can reach no other class's
    /// (replaceable.rs `written_by_name`). Empty in every other program.
    pub(super) any_held: Set<DefId>,
    /// The function types values held as `any` have, of those a closure calling one of them looks
    /// for (any_same_fn.rs). Empty in a program where none is held.
    pub(super) direct_fns: Set<TyId>,
    /// In a program with weak references: the closures of the program by the key of the
    /// function type they were made at, whose environments the trace glue looks into
    /// (glue/trace_env.rs). Empty in every other program.
    pub(super) env_traced: Known<EnvTraced>,
    /// In a program with weak references: the classes whose tables the program builds (the
    /// objects a class value with a vtable may be), and each interface's implementation tables,
    /// `(index, concrete type)`: what the trace glue of a class or interface value dispatches on
    /// (glue/trace.rs). Both sorted; empty in every other program.
    pub(super) built_classes: Known<Vec<TyId>>,
    pub(super) iface_traced: Known<FxHashMap<DefId, Vec<(u32, TyId)>>>,
    /// In a program with weak references: for each generator class type, the types its objects'
    /// states may hold (every local of the generator functions made at it): what the trace glue
    /// of its objects visits (async_fn/gen_trace.rs). Empty in every other program.
    pub(super) gen_types: Known<FxHashMap<TyId, Vec<TyId>>>,
    /// Environments and captured variables' cells may be weakly held (some are traced): their
    /// releases take the three-way sequence (rc.rs `release_weak`).
    pub(super) weak_envs: Known<bool>,
    /// Interfaces whose values are converted to `any` / `unknown`: their tables hold the
    /// `any` table of their concrete type (`Cx::vtable`, `make_dyn`).
    pub(super) dyn_to_any: Set<DefId>,
    /// The instantiations, among the objects the program makes, of the generic classes code looks
    /// for by their tables (any_subclass.rs): a class id doesn't tell the type arguments.
    pub(super) class_instances: Sorted<TyId>,
    /// Typed proxies (#823, proxy_typed.rs): class hierarchies (by root class) and object types
    /// whose values may hold a tagged pointer to the prelude's `Proxy` object. Empty in a
    /// program that creates no proxy.
    pub(super) proxy_roots: Set<DefId>,
    pub(super) proxy_types: Set<TyId>,
    /// The program constructs a proxy or puts a nothing in a slot: any conversion of an `any` to a
    /// proxiable type may give a tagged pointer. Otherwise only those of
    /// `Program::object_views` do (any_view.rs).
    pub(super) proxies_anywhere: Known<bool>,
    /// The prelude's `Proxy` class, once the program creates a proxy.
    pub(super) proxy_class: Known<Option<DefId>>,
    /// The types a `Proxy` object's target is traced as by weak maps (glue/trace.rs): the
    /// concrete `AnyTo` targets and `Proxy` itself. Others are opaque (a leak at worst).
    pub(super) proxy_traced: Sorted<TyId>,
    /// Array views (#1485, array_view.rs): the boxed array types whose header may point at an
    /// `ArrayView`. Empty in a program that converts no `any` to an array type.
    pub(super) array_views: Set<TyId>,
    /// Record views (#379, record_view.rs): the record types whose values may be views of an
    /// object an `any` held. Empty in a program that converts no `any` to such a record type.
    pub(super) record_views: Set<TyId>,
    /// Shaped records (#379, record_shaped.rs): the record types a record literal of the
    /// program's code builds with a shape. Empty in a program without such literals.
    pub(super) record_shaped: Set<TyId>,
    /// Tuple views (#3055, tuple_view.rs): the boxed tuple types whose box may hold a
    /// `TupleView` after the elements. Empty in a program that converts no `any` (nor a
    /// tuple of other element types) to a tuple type.
    pub(super) tuple_views: Set<TyId>,
    /// Frozen arrays (#3513, frozen_mark.rs): the array types `Object.freeze` is given a value
    /// of, counted, whose count word may carry the frozen mark. Empty in a program that freezes
    /// no array.
    pub(super) frozen_arrays: Set<TyId>,
    /// The function types with a parameter at `never` that a function may be held as which takes
    /// another type there (never_seen.rs): a call through one asks the function's code.
    pub(super) never_fns: Set<TyId>,
    /// The value types of the program's `RwLock`s, the lock set they reach (class hierarchies
    /// by root, other counted types), and those whose `read` is exclusive (locks.rs).
    pub(super) lock_values: Set<TyId>,
    pub(super) lock_roots: Set<DefId>,
    pub(super) lock_boxes: Set<TyId>,
    pub(super) lock_exclusive: Set<TyId>,
    /// Those of `lock_values` whose readers build tracked objects around what the lock holds
    /// (reads_built.rs).
    pub(super) lock_builds: Set<TyId>,
    /// The generators a `read` may run (reads_built.rs `note_generator`).
    pub(super) gens_ask: Set<DefId>,
    /// Code that runs in a `read` callback calls a function value (or another function through
    /// a pointer): every type a shared read reaches is counted (locks.rs `count_reached`).
    pub(super) read_indirect: Known<bool>,
}

impl Boxing {
    /// The sets of types (not of class hierarchies) the counted types are made of (shape/).
    pub(super) fn ty_sets(&self) -> [&Set<TyId>; 16] {
        [
            &self.boxes,
            &self.interior,
            &self.identity_dyns,
            &self.transferred,
            &self.weak,
            &self.dyn_types,
            &self.proxy_types,
            &self.array_views,
            &self.record_views,
            &self.record_shaped,
            &self.tuple_views,
            &self.frozen_arrays,
            &self.lock_values,
            &self.lock_boxes,
            &self.lock_exclusive,
            &self.lock_builds,
        ]
    }

    /// The counted types before any share is observed: the recursive object types, and the
    /// object types sema relies on being counted (`hir::Program::counted_objects`).
    /// Do `self` and `next` differ at most in the names called through `any`?
    pub(in crate::lower) fn same_but_call_keys(&self, next: &Boxing) -> bool {
        let mut a = self.clone();
        a.any_call_keys.clone_from(&next.any_call_keys);
        a == *next
    }

    /// Does `next` differ in no more than the types borrowed inside a counted object?
    pub(in crate::lower) fn same_but_interior(&self, next: &Boxing) -> bool {
        let mut a = self.clone();
        a.interior.clone_from(&next.interior);
        a == *next
    }

    /// No type is known to be borrowed inside a counted object (`VELT_LOWER_LATE_INTERIOR`).
    pub(in crate::lower) fn forget_interior(&mut self) {
        self.interior = Set::default();
    }

    /// The types `next` has among those and this set lacks.
    pub(in crate::lower) fn new_interior(&self, next: &Boxing) -> Vec<TyId> {
        let new = |t: &&TyId| !self.interior.contains(*t);
        let all = next.interior.all(record::between());
        all.filter(new).copied().collect()
    }

    pub(super) fn initial(hir: Whole<'_>) -> Boxing {
        let o = record::between();
        let mut recursive = recursive_objects(hir, o);
        // A class whose dispose hook may keep `this` is counted: its drop gives the hook a
        // reference of its own (glue/dispose_keeps.rs).
        let mut roots = super::type_kinds::keeping_roots(hir, o);
        let mut boxes = FxHashSet::default();
        for &t in hir.counted_objects().all(o) {
            match hir.types().kind(t) {
                // One an assignment holds while its array moves it (sema's `replaced_holders`).
                TyKind::Adt(d, _) if matches!(hir.def(*d), hir::Def::Adt(a) if a.kind == AdtKind::Class) =>
                {
                    roots.insert(hir_class_root(hir, *d));
                    continue;
                }
                // A generic counted type (a generic interface adapter): every instance of it.
                TyKind::Adt(d, args)
                    if (args.iter()).any(|a| matches!(hir.types().kind(*a), TyKind::Param(_))) =>
                {
                    recursive.insert(*d);
                }
                _ => {}
            }
            boxes.insert(t);
        }
        Boxing {
            any_call_keys: hir.any_call_names().all(o).iter().cloned().collect(),
            recursive: recursive.into(),
            boxes: boxes.into_iter().collect(),
            roots: roots.into(),
            ..Boxing::default()
        }
    }
}

/// The root of class `d`'s hierarchy (`Cx::class_root` without a `Cx`).
pub(super) fn hir_class_root(hir: Whole<'_>, mut d: DefId) -> DefId {
    while let hir::Def::Adt(a) = hir.def(d) {
        match a.base.map(|b| hir.types().kind(b)) {
            Some(TyKind::Adt(b, _)) => d = *b,
            _ => break,
        }
    }
    d
}

/// Object types (anonymous ones, which field-only interfaces are by now) that reach themselves
/// through fields stored inline: nested object types, nullable values, tuples and union
/// payloads, not arrays, classes or other pointers.
fn recursive_objects(hir: Whole<'_>, o: Overview<'_>) -> FxHashSet<DefId> {
    let objects: Vec<DefId> = (0..hir.all_defs(o).len() as u32)
        .map(DefId)
        .filter(|d| matches!(hir.def(*d), hir::Def::Adt(a) if a.kind == AdtKind::Anon))
        .collect();
    objects
        .into_iter()
        .filter(|&d| {
            let mut seen = FxHashSet::default();
            fields_of(hir, d)
                .into_iter()
                .any(|t| reaches(hir, t, d, &mut seen))
        })
        .collect()
}

fn fields_of(hir: Whole<'_>, d: DefId) -> Vec<TyId> {
    match hir.def(d) {
        hir::Def::Adt(a) if a.kind != AdtKind::Class => a.fields.iter().map(|f| f.ty).collect(),
        hir::Def::Enum(e) => e.variants.iter().flat_map(|v| v.payload.clone()).collect(),
        _ => vec![],
    }
}

/// Does a value of type `t` hold a `target` inline?
fn reaches(hir: Whole<'_>, t: TyId, target: DefId, seen: &mut FxHashSet<TyId>) -> bool {
    if !seen.insert(t) {
        return false;
    }
    match hir.types().kind(t) {
        TyKind::Adt(d, args) => {
            // A class's type arguments are behind its pointer (`Map<string, G>`): not walked,
            // so `seen` holds only types reached inline.
            *d == target
                || matches!(hir.def(*d), hir::Def::Adt(a) if a.kind != AdtKind::Class)
                    && args.iter().any(|a| reaches(hir, *a, target, seen))
                || fields_of(hir, *d)
                    .into_iter()
                    .any(|f| reaches(hir, f, target, seen))
        }
        TyKind::Option(x, _) => reaches(hir, *x, target, seen),
        TyKind::Tuple(ts) => ts.iter().any(|x| reaches(hir, *x, target, seen)),
        TyKind::Result(a, b) => reaches(hir, *a, target, seen) || reaches(hir, *b, target, seen),
        _ => false,
    }
}

/// What a lowering pass observed (see the module docs).
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Facts {
    /// Types of shared values.
    shares: Notes<TyId>,
    /// `(container, value)`: a borrowed place of type `value` reached through a `container`.
    projections: Notes<(TyId, TyId)>,
    /// `(container, value)`: a part of type `value` moved out of a `container` that was not
    /// counted when this pass lowered the move. Out of a counted one, whose other owners still
    /// see the part, it is a share.
    parts_out: Notes<(TyId, TyId)>,
    /// Object types compared by identity (`==`, same.rs).
    identity: Notes<TyId>,
    /// `any` values compared by identity (`Boxing::any_identity`).
    pub(in crate::lower) any_identity: Note,
    /// Interface upcasts made, `(from, to)` (upcast.rs): `from` values are compared by
    /// identity when `to` values are.
    upcasts: Notes<(TyId, TyId)>,
    /// Value types a callee may change in place while it borrows them out of an array other
    /// references reach (stabilize.rs): counted, so the borrow can share the value itself.
    identity_borrows: Notes<TyId>,
    /// Tuple types written in place (`t[0] = v`; tuples.rs).
    tuple_writes: Notes<TyId>,
    /// Types of values copied out of a place that keeps its own (tuples.rs).
    tuple_copies: Notes<TyId>,
    /// Per function: the tuple types it writes in place, and the types of the `Copy`
    /// parameters it only reads (tuples.rs).
    fn_tuple_writes: Table<FuncId, Vec<TyId>>,
    fn_read_params: Table<FuncId, Vec<TyId>>,
    /// Types of values transferred to another thread as a whole (transfers.rs).
    transfers: Notes<TyId>,
    /// Function values are compared (or hashed) somewhere.
    fn_compared: Note,
    /// A function wrapper is made (`Boxing::fn_wrappers`).
    fn_wrapper: Note,
    /// A rest wrapper is made (`Boxing::rest_wrappers`).
    rest_wrapper: Note,
    /// A function value is tested for a rest wrapper (`Boxing::rest_wrappers`).
    rest_unwrap: Note,
    /// The types of the function values compared (fresh_fns.rs).
    pub(in crate::lower) fn_compared_keys: Notes<FnKey>,
    /// The types built from a placeholder that a shared body compares through glue: which
    /// function values such a type holds is known per dictionary (`Cx::replay` records their
    /// keys), so this is empty outside a shared body's own facts.
    pub(in crate::lower) glue_compared: Notes<TyId>,
    /// The generic function types whose values are held as `unknown` (fresh_fns.rs).
    pub(in crate::lower) generic_any_keys: Notes<FnKey>,
    /// The conversions of function values between function types (fresh_fns.rs).
    pub(in crate::lower) fn_edges: Notes<(FnKey, FnKey)>,
    /// The fresh closures made (fresh_fns.rs).
    pub(in crate::lower) fresh_made: Notes<(velt_sema::hir::DefId, FnKey, bool)>,
    /// A generic closure is held as `unknown` (`Boxing::generic_any`).
    pub(super) generic_any: Note,
    /// A member is written through `any`.
    any_set: Note,
    /// A record view's source is written through its try-write slot (`Boxing::any_try_writes`).
    any_try_set: Note,
    /// A member slot is called in a program without them (`Boxing::any_members`).
    any_member_call: Note,
    /// `key in x` is tested on an `any`.
    any_has: Note,
    /// A function in `shared(...)` is made or called: only then do environments' transfer entries
    /// answer for a call's copy and the check's entries have a strict walk (glue/transfer_env.rs,
    /// glue/many.rs).
    shared_fns: Note,
    /// A value that can hold a cycle and reach a function is walked (`Boxing::cycle_walks`).
    cycle_walks: Note,
    /// A property of an `any` is deleted.
    any_delete: Note,
    /// An array with an owner is made (`Boxing::array_owners`).
    array_owners: Note,
    /// `Object.keys` of an `any` is listed.
    any_keys: Note,
    /// An `any` is reflected on.
    any_reflect: Note,
    any_named_reads: Note,
    /// An `any` is converted to a number.
    any_number: Note,
    /// An async context is entered.
    contexts: Notes<TyId>,
    /// A value held as `any` is called.
    any_applies: Note,
    /// The overload set types whose function is held as `any`.
    set_fns: Notes<TyId>,
    /// Method names called through `any`.
    any_call_keys: Notes<String>,
    /// Keys written through `any` (`Boxing::any_write_keys`).
    any_write_keys: Notes<String>,
    /// Capture types of the closure environments built (transfers.rs).
    captures: Notes<TyId>,
    /// The generic classes whose instantiations are looked for (`Boxing::class_instances`).
    instances_asked: Notes<DefId>,
    /// Concrete types a vtable was built for: interface implementors and classes in a
    /// hierarchy (transfers.rs).
    vtable_types: Notes<TyId>,
    /// Types of weak keys and weak map values (weak.rs), and of a `WeakRef` target that may be
    /// a proxy.
    weak_seeds: Notes<TyId>,
    /// Types of `WeakRef` targets and of `weak` fields and variables (weak.rs).
    weak_ref_seeds: Notes<TyId>,
    /// `object` is a weak key or a `WeakRef` target.
    pub(super) weak_object: Note,
    /// Concrete types an `any` table was built for: the types dynamic values hold.
    pub(super) dyn_types: Notes<TyId>,
    /// Those of them a value is held at, not only compared with (`Cx::vtable_compared`).
    pub(super) dyn_held: Notes<TyId>,
    /// The function types looked for in values held as `any` (`Boxing::direct_fns`).
    fns_asked: Notes<TyId>,
    /// Concrete types converted to `object` straight from a typed value.
    pub(super) object_types: Notes<TyId>,
    /// An `any`, `unknown` or interface value is converted to `object`: it may hold any type
    /// dynamic values hold.
    pub(super) object_from_dyn: Note,
    /// Interfaces whose values are converted to `any` / `unknown`.
    dyn_to_any: Notes<DefId>,
    /// The program creates a `Proxy` (proxy_typed.rs).
    pub(super) proxy_new: Note,
    /// Concrete targets of `AnyTo` in the program's own code (proxy_typed.rs).
    pub(super) proxy_targets: Notes<TyId>,
    /// `(from, to)` of the `Upcast`s lowered: a proxiable `from` makes `to` proxiable.
    pub(super) proxy_casts: Notes<(TyId, TyId)>,
    /// `(base, field)` types of the field values read in a program that makes proxies: on a
    /// proxiable `base` the read converts the `get` trap's answer to `field` (proxy_typed.rs).
    pub(super) proxy_reads: Notes<(TyId, TyId)>,
    /// Array types an `any` is converted to in the program's own code (array_view.rs).
    pub(super) array_view_targets: Notes<TyId>,
    /// Array and tuple types of the items passed to `push` and the like of an array held as `any`
    /// (item_views.rs).
    pub(super) item_views: Notes<TyId>,
    /// Record types an `any` is converted to with `any` values in the program's own code
    /// (record_view.rs).
    pub(super) record_view_targets: Notes<TyId>,
    /// Record types `recordShapedPut` was lowered for (record_shaped.rs).
    pub(super) record_shaped_targets: Notes<TyId>,
    /// Tuple types an `any` is converted to in the program's own code (tuple_view.rs).
    pub(super) tuple_view_targets: Notes<TyId>,
    /// Tuple types of the values converted to `any` and then to a view type (tuple_view.rs).
    pub(super) tuple_view_sources: Notes<TyId>,
    /// A share was lowered as a placeholder because its type was not counted yet: the output
    /// of this pass must not be used.
    pub(super) unmet: Note,
    /// Value types of the `RwLock`s made or locked (locks.rs).
    pub(super) lock_values: Notes<TyId>,
    /// Code in read mode called a function through a pointer (`Boxing::read_indirect`).
    pub(super) read_indirect: Note,
    /// The classes code in read mode makes objects of, and those code that asks its mode does
    /// (reads_built.rs).
    pub(super) made_in_read: Notes<TyId>,
    pub(super) made_asked: Notes<TyId>,
    /// Code in read mode called a function that asks its mode, or one through a pointer.
    pub(super) read_asks: Note,
    /// The generators of `Boxing::gens_ask`.
    pub(super) gens_ask: Notes<DefId>,
    /// Closure environments built, `(key, closure, type arguments)`: the key is the function
    /// type the closure was made at (cycles_keys.rs; `None`: a generic closure's own type).
    pub(super) closure_envs: Notes<(Option<CycleKey>, DefId, Vec<TyId>)>,
    /// `(interface, implementation index, concrete type)` of the implementation tables built:
    /// read by the cycle analysis (cycles.rs) and, in a program with weak references, by the
    /// trace glue of interface values (glue/trace.rs).
    pub(super) iface_impls: Notes<(DefId, u32, TyId)>,
    /// Where values of each type are made (`new`, literals, closures), recorded only for
    /// `VELT_DEBUG_COUNTED` (cycles_sites.rs).
    pub(super) alloc_sites: Notes<(TyId, velt_common::Span)>,
    /// Generator objects made, `(generator class type, generator function, type arguments)`:
    /// the object holds the function's state after its fields (cycles.rs).
    pub(super) gen_frames: Notes<(TyId, DefId, Vec<TyId>)>,
    /// The array types `Intrinsic::Freeze` was given (`Boxing::frozen_arrays`).
    pub(super) frozen_arrays: Notes<TyId>,
    /// The function types of `Boxing::never_fns`.
    pub(super) never_fns: Notes<TyId>,
}

impl Cx<'_> {
    /// The counted types implied by this pass's facts (a superset of the current ones).
    pub(super) fn close_boxing(&mut self) -> Boxing {
        let mut next = self.boxing.clone();
        self.share_from.clear();
        self.shared_locks.clear();
        // A function that may get properties through `any` needs an identity to carry them
        // (any_fn_props.rs): in a program that writes through `any` and holds functions there.
        let fn_props = self.facts.any_set.get()
            && (self.facts.dyn_types.iter())
                .any(|t| matches!(self.kind(*t), TyKind::FnPtr { .. } | TyKind::Closure(_)));
        let callables = self.holds_callables();
        next.callable_anys |= callables;
        next.fn_identity |= self.facts.fn_compared.get() || fn_props;
        // Wrappers of an `any` lead back to it without an identity of every other function.
        next.fn_wrappers |= (next.fn_identity.get() || callables) && self.facts.fn_wrapper.get();
        next.rest_wrappers |= self.facts.rest_wrapper.get() && self.facts.rest_unwrap.get();
        next.fn_props |= fn_props;
        next.generic_any |= self.facts.generic_any.get();
        next.any_identity |= self.facts.any_identity.get();
        next.any_writes |= self.facts.any_set.get();
        next.any_try_writes |= self.facts.any_try_set.get();
        self.close_any_held(&mut next);
        next.any_members |= self.facts.any_member_call.get();
        next.any_has |= self.facts.any_has.get();
        next.shared_fns |= self.facts.shared_fns.get();
        next.cycle_walks |= self.facts.cycle_walks.get();
        next.any_delete |= self.facts.any_delete.get();
        next.array_owners |= self.facts.array_owners.get();
        next.any_keys |= self.facts.any_keys.get();
        next.any_reflect |= self.facts.any_reflect.get();
        next.any_named_reads |= self.facts.any_named_reads.get();
        next.any_number |= self.facts.any_number.get();
        next.contexts
            .set((next.contexts.get()).or_else(|| self.facts.contexts.iter().min().copied()));
        next.any_applies |= self.facts.any_applies.get();
        next.set_fns.extend(self.facts.set_fns.iter().copied());
        next.any_promise_types |= (self.facts.dyn_types.iter())
            .filter(|t| matches!(self.kind(**t), TyKind::Promise(..)))
            .nth(1)
            .is_some();
        let held: Vec<TyId> = self.facts.dyn_types.iter().copied().collect();
        next.any_never_calls |= held.into_iter().any(|t| self.never_call(t));
        self.note_any_bigint();
        next.any_call_keys
            .extend(self.facts.any_call_keys.iter().cloned());
        next.any_write_keys
            .extend(self.facts.any_write_keys.iter().cloned());
        next.dyn_to_any
            .extend(self.facts.dyn_to_any.iter().copied());
        self.close_dyn_to_any(&mut next);
        self.close_class_instances(&mut next);
        self.close_direct_fns(&mut next);
        let dyns = self.facts.identity.iter().copied();
        let dyns: Vec<TyId> = dyns
            .filter(|t| matches!(self.kind(*t), TyKind::Dyn(..)))
            .collect();
        next.identity_dyns.extend(dyns);
        loop {
            let more: Vec<TyId> = self
                .facts
                .upcasts
                .iter()
                .filter(|(f, t)| next.identity_dyns.contains(t) && !next.identity_dyns.contains(f))
                .map(|&(f, _)| f)
                .collect();
            if more.is_empty() {
                break;
            }
            next.identity_dyns.extend(more);
        }
        next.boxes
            .extend(self.facts.identity_borrows.iter().copied());
        self.close_tuples(&mut next);
        self.close_item_views();
        // Before the proxies: a record view's type is not proxiable (`proxiable_in`).
        self.close_record_views(&mut next);
        self.close_record_shaped(&mut next);
        self.close_proxies(&mut next);
        self.close_array_views(&mut next);
        self.close_tuple_views(&mut next);
        let mut work: Vec<TyId> = self.facts.shares.iter().copied().collect();
        // A frozen array keeps its mark in its count word (frozen_mark.rs): it is counted.
        next.frozen_arrays
            .extend(self.facts.frozen_arrays.iter().copied());
        work.extend(self.facts.frozen_arrays.iter().copied());
        next.gens_ask.extend(self.facts.gens_ask.iter().copied());
        next.never_fns.extend(self.facts.never_fns.iter().copied());
        // The array type of a field a constructor may leave unset is counted: only a boxed
        // array's slot holds the `undefined` box, which the program's tests of it find
        // (undefined_array.rs), whether or not the program shares such an array.
        work.extend(self.undefined_array_types(record::between()));
        // A weak key of type `object` (issue #926) is any dynamic value's object: each type
        // dynamic values hold is counted, so its data pointer is the object itself.
        next.weak_object |= self.facts.weak_object.get();
        if next.weak_object.get() {
            // Only the types that reach `object` pay (all a dynamic value holds when an `any`,
            // `unknown` or interface value converts to `object`).
            let reach = match self.facts.object_from_dyn.get() {
                true => &self.facts.dyn_types,
                false => &self.facts.object_types,
            };
            next.dyn_types.extend(reach.iter().copied());
            work.extend(next.dyn_types.all(record::between()).copied());
        }
        let mut seen = FxHashSet::default();
        loop {
            while let Some(t) = work.pop() {
                if seen.insert(t) {
                    self.close_share(t, &mut next, &mut work);
                }
            }
            // A borrow through a counted container keeps the borrowed value alive by sharing it.
            let projections: Vec<(TyId, TyId)> = self.facts.projections.iter().copied().collect();
            for (c, v) in projections {
                if self.counted_in(&next, c) {
                    next.interior.insert(v);
                    if !seen.contains(&v) {
                        work.push(v);
                    }
                }
            }
            // So does a part moved out of a container this pass counts: found here and not by the
            // next pass, which would find one level of a chain of kept objects at a time (#5602).
            // Only where an object type is compared: other programs need no part of theirs
            // counted for it.
            if !self.facts.identity.is_empty() {
                let parts: Vec<(TyId, TyId)> = self.facts.parts_out.iter().copied().collect();
                let out = parts
                    .into_iter()
                    .filter(|(c, _)| self.counted_in(&next, *c));
                work.extend(out.map(|(_, v)| v).filter(|v| !seen.contains(v)));
            }
            if work.is_empty() {
                self.close_transfers(&mut next);
                self.close_weak(&mut next);
                self.close_locks(&mut next);
                if self.cycle_facts {
                    // Over the counted types this pass closed, not those it started from: the
                    // cycle set of a cold build's first pass is then the program's, and the code
                    // that reads it (`Cx::tracked_class`) costs no pass of its own.
                    let started = std::mem::replace(&mut self.boxing, next);
                    let (cycles, _, disposed) = self.cycle_analysis(false);
                    let builds = self.reads_built(&cycles);
                    next = std::mem::replace(&mut self.boxing, started);
                    work.extend(disposed.into_iter().filter(|t| !seen.contains(t)));
                    if !work.is_empty() {
                        continue;
                    }
                    next.lock_builds.extend(builds);
                    next.cycles = cycles::ClosedCycles(Some(cycles));
                    return next;
                }
                return next;
            }
        }
    }

    /// What sharing a value of `t` requires of `next`.
    fn close_share(&mut self, t: TyId, next: &mut Boxing, work: &mut Vec<TyId>) {
        // An object type copied when shared would lose its identity: compared by identity, a
        // shared one is one counted object.
        if self.facts.identity.contains(&t) && self.copied_object(t) {
            next.boxes.insert(t);
            return;
        }
        match self.share_kind(t) {
            ShareKind::Object => match self.kind(t) {
                TyKind::Adt(d, _) if self.is_class(t) => {
                    next.roots.insert(self.class_root(d));
                }
                // One thread at a time has its value, and a copy would be a second lock:
                // `counted_lock_diagnostics`.
                _ if self.is_lock(t) => {
                    self.shared_locks.insert(t);
                }
                _ => {
                    next.boxes.insert(t);
                }
            },
            ShareKind::Value => {
                // Where each part's share comes from: the shared value that holds it.
                let from = self.share_from.get(&t).copied().unwrap_or(t);
                for p in self.part_types(t) {
                    self.share_from.entry(p).or_insert(from);
                    work.push(p);
                }
            }
            // Nothing in it to count, but an object type compared by identity may be inside
            // (`N | null` with `N = { n: number }`): its share is a share of that object too
            // (#5602).
            ShareKind::Plain if !self.facts.identity.is_empty() => {
                work.extend(self.part_types(t));
            }
            _ => {}
        }
    }

    /// `counted` against a candidate set.
    pub(super) fn counted_in(&self, b: &Boxing, t: TyId) -> bool {
        let t = self.ph_rep(t);
        match self.raw_kind(t) {
            TyKind::Adt(d, _) if self.is_class(t) => b.roots.contains(&self.class_root(*d)),
            TyKind::Adt(d, _) if b.recursive.contains(d) => true,
            _ => b.boxes.contains(&t),
        }
    }

    /// Is `t` an array or object type stored as a counted box (a `Ptr` to its inline value)?
    pub(super) fn boxed(&self, t: TyId) -> bool {
        let t = self.ph_rep(t);
        match self.raw_kind(t) {
            TyKind::Adt(d, _) if self.boxing.recursive.contains(d) => true,
            _ => self.boxing.boxes.contains(&t),
        }
    }

    /// The inline layout of a boxed type's value (what the box holds).
    pub(super) fn payload_ty(&mut self, t: TyId) -> crate::vir::Ty {
        match self.kind(t) {
            TyKind::Array(_) => crate::vir::Ty::Agg(self.array_agg()),
            _ => crate::vir::Ty::Agg(self.value_agg(t)),
        }
    }
}
