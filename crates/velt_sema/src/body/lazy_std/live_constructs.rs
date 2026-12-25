//! The constructs of `hook_demand::Construct` in what walking live code found ([`super`]).

use velt_common::std_hooks::{Construct, ConstructSet};

use super::Walk;
use crate::body::lazy_std::number_text::may_print_int;
use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::{self, DefId, TyId, TyKind};

#[path = "live_demanded.rs"]
mod demanded;
pub(super) use demanded::demanded_for;
#[path = "live_expr_bits.rs"]
mod expr_bits;
pub(super) use expr_bits::{eq_bit, order_bit, pow_bit};

/// The constructs of `w`'s conversions and formatted values.
pub(super) fn evaluate(cx: &mut Ctx, w: &Walk) {
    let mut present = 0;
    for &t in &w.texts {
        present |= match cx.ty.kind(t) {
            TyKind::Int(it) if it.is_signed() => Construct::TextInt.bit(),
            TyKind::Int(_) => Construct::TextUint.bit(),
            TyKind::Float(_) => Construct::TextFloat.bit(),
            TyKind::Bool | TyKind::Str => 0,
            // An instance may be an integer of either sign, or a float.
            TyKind::Param(_) | TyKind::Op(..) => {
                Construct::TextInt.bit()
                    | Construct::TextUint.bit()
                    | Construct::Format.bit()
                    | Construct::TextFloat.bit()
            }
            _ => format_bit(cx, t) | float_bit(cx, t, present),
        };
    }
    for &t in &w.formats {
        present |= format_bit(cx, t) | float_bit(cx, t, present);
    }
    if w.prints_float {
        present |= Construct::WriteFloat.bit();
    }
    cx.lazy.live.present |= present;
    cx.lazy.live.prints_float |= w.prints_float;
    note_prints(cx, w.prints.iter().copied());
}

/// Live code prints values of these types at the top level, each as text (`String(x)`, a
/// template's part) or inspected: the line breaking is needed once one may hold containers.
pub(super) fn note_prints(cx: &mut Ctx, prints: impl Iterator<Item = (TyId, bool)>) {
    for (t, text) in prints {
        if cx.lazy.live.prints_containers {
            return;
        }
        cx.lazy.live.prints_containers = may_hold_containers(cx, t, text, 0);
    }
}

/// May what is printed for a value of type `t` hold a container, so that its line breaking runs
/// (velt_vir `glue/format.rs` `format_top_inspect`)? As lowering writes it: no for what prints as
/// one scalar (numbers, booleans, strings, symbols, literals, pointers, an enum without
/// payloads, an error-set variable), for an option or a union of such (`"AM" | "PM"`,
/// `string | null`), and for the
/// `text` of a dynamic value or a promise, which is JavaScript's `ToString` (std's `anyText`:
/// an array joined, `[object Object]`), never the inspected form. Anything else may.
pub(super) fn may_hold_containers(cx: &mut Ctx, t: TyId, text: bool, depth: u32) -> bool {
    if depth > 8 {
        return true;
    }
    let parts: Vec<TyId> = match cx.ty.kind(t) {
        TyKind::Int(_)
        | TyKind::Float(_)
        | TyKind::Bool
        | TyKind::Str
        | TyKind::Unit
        | TyKind::Never
        | TyKind::Error
        | TyKind::Symbol
        | TyKind::Ptr(_)
        | TyKind::Literal(_) => return false,
        TyKind::Promise(..) => return !text,
        // An error-set variable (`throws` of a function whose set is still being found) holds
        // no type of its own: its members are what the throw sites throw, which live code
        // records itself, so it counts as the `never` it is checked as without variables.
        TyKind::Op(crate::hir::TyOp::ErrSite(_), _) => return false,
        TyKind::Option(e, _) | TyKind::Shared(e) => vec![*e],
        TyKind::Adt(d, _) => {
            let d = *d;
            match cx.union_members(t) {
                Some(members) => members,
                None => match cx.enum_info(d) {
                    Some(e) if e.variants.iter().all(|v| v.payload.is_empty()) => return false,
                    _ => return true,
                },
            }
        }
        _ => return !(text && cx.dynamic(t).is_some()),
    };
    parts
        .into_iter()
        .any(|p| may_hold_containers(cx, p, text, depth + 1))
}

/// `TextFloat` where text or glue for a value of type `t` may print a float (none needed when
/// `present` has it already).
fn float_bit(cx: &mut Ctx, t: TyId, present: ConstructSet) -> ConstructSet {
    let bit = Construct::TextFloat.bit();
    let seen = &mut rustc_hash::FxHashSet::default();
    match present & bit == 0 && super::super::number_text::may_hold_float(cx, t, seen, 0) {
        true => bit,
        false => 0,
    }
}

/// What a round starts with, for what the round before learned too late to act on: what only
/// the passes after the bodies' check tell ([`too_late`], [`super::finish`]).
#[derive(Clone, Default)]
pub(crate) struct Assumed {
    /// The keys of the freezable types the rounds before found (`crate::freezable`).
    pub(crate) frozen: Vec<String>,
    /// The record conversions found to be views (`object_copies::record_views`).
    pub(crate) record_views: Vec<velt_common::Span>,
    /// The literals with a spread that have a type of their own (`object_copies::left_out`).
    pub(crate) left_out: crate::object_copies::left_out::Apart,
    /// The keys of the interfaces the rounds before found made, the rounds that marked them, and
    /// whether those gave up (`crate::never_made`).
    pub(crate) made_ifaces: Vec<String>,
    pub(crate) made_rounds: usize,
    pub(crate) made_off: bool,
    /// The literal types arrays keep (`body::kept_literals`), and the types of untyped fields.
    pub(crate) kept_literals: crate::body::kept_literals::Kept,
    pub(crate) field_types: crate::field_inference::Found,
    /// The unions of returned object literals known from the start (`crate::body::literal_unions`).
    pub(crate) literal_unions: Vec<String>,
    /// No `catch` is read as written (`crate::body::expr::catch_as_written`).
    pub(crate) strict_catches: bool,
    /// No constant is kept for a function that is a part of it (`crate::kept_consts`).
    pub(crate) no_fn_keeps: bool,
    pub(in super::super) constructs: ConstructSet,
    /// Live from the start: classes of values reported when thrown and not caught, and bodies
    /// that the code those passes make reaches, by `DefId` and name. Each is a collected
    /// definition, but in a module added during the check it may have another `DefId` next
    /// round: closures of bodies checked before the module was added take numbers too.
    pub(in super::super) defs: Vec<(DefId, String)>,
    /// A conversion to a record that those passes made ([`super::super::RECORD_HOOKS`]).
    pub(in super::super) record_conversion: bool,
    /// Code running on the executor, and module state, that those passes reached.
    pub(in super::super) tasks: bool,
    pub(in super::super) module_state: bool,
    /// A promise type that those passes reached ([`super::live::Live::has_promises`]).
    pub(in super::super) promises: bool,
    /// A host function that a string or a `u8[]` crosses, reached by those passes: the module of
    /// the glue's conversions (std/host/rt.velt) is loaded from the start.
    pub(in super::super) host_text: bool,
    /// Hooks (`HOOKS` indexes) that a `hookCall` reached by those passes calls: their modules are
    /// demanded when the call is checked ([`super::hook_stubs`]).
    pub(in super::super) hooks: Vec<usize>,
    /// Prebuilt objects whose private modules the program loads itself, found after it had
    /// declared their hooks ([`super::hook_stubs`] `late_conflicts`): it calls none of theirs.
    pub(in super::super) own: Vec<String>,
    /// The program reads objects through views, found only once the bodies were checked
    /// (`Ctx::views_too_late`): `Proxy` is loaded before them, as in a program that makes proxies.
    pub(crate) views: bool,
    /// One of them adds a field to its object (`Views::extended`).
    pub(crate) view_extends: bool,
    /// An operation a view can't do was found (`Ctx::views_refused`): no conversion makes one.
    pub(crate) no_views: bool,
    /// An object literal with getters or setters stands where data is expected
    /// (`Views::literals`): it is a view of its own object, as in a program that makes proxies.
    pub(crate) literal_views: bool,
    /// Conversions of objects with more fields that would lose a write (`Ctx::fills_stopped`).
    pub(crate) no_fills: bool,
    /// The names of the properties that may be deleted (`crate::deleted_props`), sorted.
    pub(crate) deleted: Vec<String>,
    /// A record may be a view of an object, found only once the bodies were checked
    /// (`Ctx::record_views_late`): the writes such a view refuses count from the start.
    pub(crate) record_refusals: bool,
}

impl Assumed {
    /// Those facts of the kinds `wants` names.
    pub(crate) fn only(self, wants: &dyn Fn(&str) -> bool) -> Self {
        let mut a = Assumed::default();
        if wants("views") {
            (a.views, a.view_extends, a.no_views) = (self.views, self.view_extends, self.no_views);
            (a.literal_views, a.record_refusals) = (self.literal_views, self.record_refusals);
        }
        if wants("frozen") {
            a.frozen = self.frozen;
        }
        if wants("fills") {
            a.no_fills = self.no_fills;
        }
        if wants("deleted") {
            a.deleted = self.deleted;
        }
        if wants("spans") {
            (a.record_views, a.left_out) = (self.record_views, self.left_out);
        }
        if wants("made") {
            (a.made_ifaces, a.made_rounds, a.made_off) =
                (self.made_ifaces, self.made_rounds, self.made_off);
        }
        if wants("literals") {
            (a.kept_literals, a.literal_unions) = (self.kept_literals, self.literal_unions);
            a.field_types = self.field_types;
        }
        if wants("off") {
            (a.strict_catches, a.no_fn_keeps) = (self.strict_catches, self.no_fn_keeps);
        }
        if wants("std") {
            (a.constructs, a.defs, a.hooks, a.own) =
                (self.constructs, self.defs, self.hooks, self.own);
            (a.record_conversion, a.tasks, a.module_state) =
                (self.record_conversion, self.tasks, self.module_state);
            (a.promises, a.host_text) = (self.promises, self.host_text);
        }
        a
    }

    /// Do these facts stand where the program says all it said and more (`crate::start_facts`)?
    /// `None`: not for sure. `false`: where nothing new writes to objects or compares them, as a view
    /// is made only where nobody does. Every field is named, so that a new one is thought of here.
    pub(crate) fn stands_besides(&self) -> Option<bool> {
        let Assumed {
            // Given up for an error, which might not come first any more.
            strict_catches,
            no_fn_keeps,
            made_off,
            no_views,
            // By the first use, or by all uses.
            field_types,
            kept_literals,
            literal_unions,
            // Refused by a write or a comparison anywhere.
            frozen,
            record_views,
            views,
            view_extends,
            literal_views,
            // They only grow with what the program says, or stay where the place stays.
            left_out: _,
            made_ifaces: _,
            made_rounds: _,
            constructs: _,
            defs: _,
            record_conversion: _,
            tasks: _,
            module_state: _,
            promises: _,
            host_text: _,
            hooks: _,
            own: _,
            no_fills: _,
            deleted: _,
            record_refusals: _,
        } = self;
        let given_up = *strict_catches || *no_fn_keeps || *made_off || *no_views;
        let by_use = !field_types.is_empty() || !kept_literals.is_empty();
        if given_up || by_use || !literal_unions.is_empty() {
            return None;
        }
        let refusable = *views || *view_extends || *literal_views;
        Some(!refusable && frozen.is_empty() && record_views.is_empty())
    }

    /// What a check that starts over with no views of objects starts with.
    pub(crate) fn without_views() -> Self {
        Assumed {
            no_views: true,
            ..Assumed::default()
        }
    }
}

/// What lowering reports with the inferred `throws` of a live function, when thrown and not caught
/// and not yet accounted for, added to `assumed`: `Construct::Format`, and the classes of those
/// values, with whatever takes one (`uncaughtHeader`). [`super::live`] sees what code throws, but
/// inference also gives a function what a call of a function value throws, and what the interface
/// or the base class it implements declares (`throws::infer`, the method groups), whatever its
/// body does. That is known only after the passes, too late to load a hook or to check a body, so
/// the check runs again with it assumed (`check_program`), and with what [`super::finish`] found.
/// A type parameter stands for what its callers' `throws` show. A module constant's initializer
/// has no caller, and reports what it runs: any type argument in it may be what a generic `throws`
/// stands for, by whatever expression the instance is reached. Whether anything was added.
pub(crate) fn too_late(cx: &mut Ctx, assumed: &mut Assumed) -> bool {
    if cx.lazy.modules.is_empty() {
        return false;
    }
    let late = std::mem::take(&mut cx.lazy.live.late);
    let new_defs: Vec<_> = (late.defs.into_iter())
        .filter(|(_, name)| !assumed.defs.iter().any(|(_, n)| n == name))
        .collect();
    // One assumed already and late again stays a stub, which lowering refuses: no further round.
    let mut added = !new_defs.is_empty()
        || assumed.constructs | late.constructs != assumed.constructs
        || late.record_conversion && !assumed.record_conversion
        || late.tasks && !assumed.tasks
        || late.module_state && !assumed.module_state
        || late.promises && !assumed.promises
        || late.host_text && !assumed.host_text;
    assumed.constructs |= late.constructs;
    assumed.host_text |= late.host_text;
    assumed.record_conversion |= late.record_conversion;
    assumed.tasks |= late.tasks;
    assumed.module_state |= late.module_state;
    assumed.promises |= late.promises;
    assumed.defs.extend(new_defs);
    for h in late.hooks {
        if !assumed.hooks.contains(&h) {
            assumed.hooks.push(h);
            added = true;
        }
    }
    // A private module of an object whose hooks were declared, loaded after them: the object's
    // state would be in two copies, so the next round declares none of that object's.
    for object in super::super::hook_stubs::late_conflicts(cx) {
        assert!(
            !assumed.own.iter().any(|o| o == object),
            "ICE: a private module of the prebuilt object `{object}` loaded after its hooks"
        );
        assumed.own.push(object.to_string());
        added = true;
    }
    let live: Vec<_> = cx.lazy.live.live.iter().copied().collect();
    let mut thrown: Vec<TyId> = (live.iter())
        // A finished unit's as the app's passes raised them (`units::raised`).
        .filter_map(|d| match &cx.info[d.0 as usize] {
            DefInfo::Fn(_) => cx.fn_throws(*d),
            _ => None,
        })
        .collect();
    if thrown.iter().any(|&t| is_param(cx, t)) {
        for d in live {
            let ty = &cx.ty;
            if let DefInfo::Global(g) = &mut cx.info[d.0 as usize] {
                if let Some(e) = &mut g.init {
                    crate::visit::exprs_in(e, &mut |e| type_args_in(ty, e, &mut thrown));
                }
            }
        }
    }
    let thrown: Vec<TyId> = thrown.into_iter().filter(|&t| !is_param(cx, t)).collect();
    let bit = Construct::Format.bit();
    let format = !demanded_for(cx.lazy.live.present) & bit != 0
        && thrown.iter().any(|&t| format_bit(cx, t) != 0);
    if format {
        assumed.constructs |= bit;
    }
    let (mut classes, mut seen) = (vec![], rustc_hash::FxHashSet::default());
    let mut todo = thrown;
    while let Some(t) = todo.pop() {
        if seen.insert(t) {
            let kind = cx.ty.kind(t).clone();
            match &kind {
                // Not an object type's or a body's: those have no stable `DefId`, and no
                // deferred methods.
                TyKind::Adt(d, _)
                    if !cx.lazy.live.adts.contains(d)
                        && !assumed.defs.iter().any(|(a, _)| a == d)
                        && cx.collected(*d) =>
                {
                    classes.push(*d)
                }
                _ => {}
            }
            todo.extend(crate::types::contents(&kind));
            // A union's value is one of its members: what is thrown is theirs.
            todo.extend(cx.union_members(t).into_iter().flatten());
        }
    }
    classes.sort();
    classes.dedup();
    // Only what is recorded counts as added: the next round finds a definition again by its
    // name, and a union's enum (`throws RangeError | TypeError`) or a declared one has none here
    // and no deferred methods. Counted, it would be late again in every round, for ever (#3807).
    let named: Vec<_> = (classes.into_iter())
        .filter_map(|d| Some((d, def_name(cx, d)?)))
        .collect();
    added |= format || !named.is_empty();
    assumed.defs.extend(named);
    added
}

/// The hooks that print objects which hold themselves (std/lang/hooks/inspect_cycles.velt),
/// demanded with the other shapes but checked only once a live type can hold itself
/// ([`may_cycle`]). Lowering tracks no cycle where they are unchecked (they have a fallback).
const CYCLE_HOOKS: [usize; 8] = {
    use velt_common::std_hooks::hook_index as h;
    [
        h::open_object,
        h::inspect_enter,
        h::inspect_leave,
        h::inspect_circular,
        h::inspect_save,
        h::inspect_restore,
        h::inspect_begin,
        h::inspect_end,
    ]
};

/// Is the hook named `name` one that [`demand_gated`] marks, not the constructs alone? Besides
/// [`CYCLE_HOOKS`], the hook that prints an array (std/lang/hooks/inspect.velt `inspectArray`),
/// checked only once an array type is live: its `E[]` parameter makes the `Array` class live,
/// which a program without arrays doesn't check. Lowering writes an array with its own glue
/// where it is unchecked.
pub(super) fn gated(name: &str) -> bool {
    use velt_common::std_hooks::{hook_index, HOOKS};
    name == HOOKS[hook_index::inspect_array].name
        || CYCLE_HOOKS.iter().any(|&i| HOOKS[i].name == name)
        || LAYOUT_HOOKS.iter().any(|&i| HOOKS[i].name == name)
}

/// The hooks of `console.log`'s line breaking (std/lang/hooks/inspect_layout.velt and the custom
/// inspect pieces of inspect_layout_text.velt), checked only once live code prints a value that
/// may hold containers at the top level ([`demand_gated`]): lowering calls them around each such
/// value (velt_vir `glue/format.rs` `format_top_inspect`), and leaves it on one line where they
/// are unchecked. `Format` alone is present for any class or array in live code, printed or not.
const LAYOUT_HOOKS: [usize; 4] = {
    use velt_common::std_hooks::hook_index as h;
    [
        h::inspect_layout,
        h::inspect_atom,
        h::inspect_atoms_save,
        h::inspect_atoms_restore,
    ]
};

/// Marks the [`gated`] hooks once their constructs are present and what they print is live: an
/// array type for the array's, a type that can hold itself for the cycle hooks. Whether any was
/// newly marked. A type that can hold itself found only after the passes is left to the next
/// round (`Assumed::hooks`).
pub(super) fn demand_gated(cx: &mut Ctx) -> bool {
    use velt_common::std_hooks::{hook_index, HookSet};
    let demanded = HookSet::demanded_by(demanded_for(cx.lazy.live.present));
    let mut marked = false;
    let arrays = cx.lazy.live.kinds & super::kind_bit(&TyKind::Array(TyId(0))) != 0;
    if arrays && demanded.contains(hook_index::inspect_array) && !cx.lazy.live.finishing {
        marked |= mark_hook(cx, hook_index::inspect_array);
    }
    let prints = cx.lazy.live.prints_containers;
    if prints && demanded.contains(hook_index::inspect_layout) && !cx.lazy.live.finishing {
        for i in LAYOUT_HOOKS {
            // The pieces' hooks are prebuilt: declared where the build links their object, whose
            // module is then not loaded (`hook_stubs::declared_lowered`).
            let h = &velt_common::std_hooks::HOOKS[i];
            if !super::super::hook_stubs::declared_lowered(cx, h) {
                marked |= mark_hook(cx, i);
            }
        }
    }
    if cx.lazy.cycles || !demanded.contains(hook_index::inspect_enter) {
        return marked;
    }
    let assumed = cx.lazy.stubs.assumed(hook_index::inspect_enter);
    if !assumed && !may_cycle(cx) {
        return marked;
    }
    cx.lazy.cycles = true;
    if cx.lazy.live.finishing {
        cx.lazy.live.late.hooks.extend(CYCLE_HOOKS);
        return marked;
    }
    for i in CYCLE_HOOKS {
        marked |= mark_hook(cx, i);
    }
    marked
}

/// Notes what the program's own code puts into an `any` (`into_any`, `(value, any)` types): a
/// value of a type parameter makes an `any` able to hold anything, an array one that may hold
/// itself ([`may_cycle`]).
pub(super) fn note_program_dyn(cx: &mut Ctx, into_any: &[(TyId, TyId)]) {
    for &(t, _) in into_any {
        cx.lazy.dyn_generic |= cx.ty.mentions_param(t);
        if !cx.lazy.dyn_array {
            let mut array = false;
            cx.ty
                .visit(t, &mut |k| array |= matches!(k, TyKind::Array(_)));
            cx.lazy.dyn_array = array;
        }
    }
}

/// The class of hook `index` of the table, when the program has it.
pub(super) fn hook_class(cx: &Ctx, index: usize) -> Option<DefId> {
    match cx.std_def(&velt_common::std_hooks::HOOKS[index].qualified()) {
        Some(crate::ctx::Item::Def(d)) => Some(d),
        _ => None,
    }
}

/// The body being checked needs hook `index`, which no call in it names (a call lowering makes a
/// variant of, `range_faults`): marked live ([`mark_hook`]), and kept for the walk of a check by
/// units, which starts without what was marked before it (`live_units`, #7093).
pub(crate) fn ask_hook(cx: &mut Ctx, index: usize) {
    if !cx.lazy.asked_hooks.contains(&index) {
        cx.lazy.asked_hooks.push(index);
    }
    mark_hook(cx, index);
}

/// Demands hook `index`'s module and marks the hook live: whether it wasn't.
pub(crate) fn mark_hook(cx: &mut Ctx, index: usize) -> bool {
    // A check nothing lowers demands no hook (`crate::body::lazy_std::lowers`).
    if !crate::body::lazy_std::lowers(cx) {
        return false;
    }
    let h = &velt_common::std_hooks::HOOKS[index];
    cx.demand_std(&h.module());
    match cx.std_def(&h.qualified()) {
        Some(crate::ctx::Item::Def(d)) => super::mark(cx, d),
        _ => false,
    }
}

/// How deep [`reaches_back`] looks before it answers yes (a generic type can expand to a new
/// type at every level).
const CYCLE_DEPTH: u32 = 32;

/// Can a value of a live type hold itself, so that printing it must track cycles (`<ref *1>`,
/// `[Circular *1]`)? Yes when a live type reaches itself through what it holds (fields, elements,
/// entries, union members, for a class each live subclass, and for an `any` or an interface value
/// what live code puts into one). A type parameter holds what its instances hold, and those are
/// live types of their own; a generic subclass met through its base is each of its live
/// instantiations, or anything where generic code has one with its own parameters (lowering makes
/// it per instance, which sema doesn't see). The types found closed are remembered while the live
/// classes, what goes into an `any`, the live instantiations of generic subclasses and the
/// implementations of interfaces don't change.
fn may_cycle(cx: &mut Ctx) -> bool {
    let mut types: Vec<TyId> = cx.lazy.live.types.iter().copied().collect();
    let mut insts = Insts::default();
    for &t in &types {
        if let TyKind::Adt(d, args) = cx.ty.kind(t) {
            if !args.is_empty() && cx.adt(*d).is_some_and(|a| a.base.is_some()) {
                let mut open = false;
                cx.ty.visit(t, &mut |k| {
                    open |= matches!(k, TyKind::Param(_) | TyKind::Op(..))
                });
                let e = insts.entry(*d).or_default();
                e.0.push(t);
                e.1 |= open;
            }
        }
    }
    let seen = (
        (cx.lazy.live.adts.len(), cx.lazy.dyn_held.len()),
        (cx.lazy.dyn_generic, cx.lazy.dyn_array),
        (insts.values().map(|e| e.0.len()).sum(), cx.impls.len()),
    );
    if cx.lazy.cycle_seen != seen {
        cx.lazy.cycle_closed.clear();
        cx.lazy.cycle_seen = seen;
    }
    types.retain(|&t| {
        !cx.lazy.cycle_closed.contains(&t) && !matches!(cx.ty.kind(t), TyKind::Dyn(..))
    });
    // A walk starts only where a value can be printed: a type `console.log` refuses (one holding
    // a shared value, a function or an interface value) is printed only as a part of one it takes,
    // or from an `any` it was put into (`dyn_held`), and the walk from there reaches it. Generic
    // code that puts its type parameters' values into an `any` may put anything there.
    if !cx.lazy.dyn_generic {
        types.retain(|&t| cx.lazy.dyn_held.contains(&t) || printable(cx, t));
    }
    types.sort_unstable_by_key(|t| t.0);
    for v in insts.values_mut() {
        v.0.sort_unstable_by_key(|t| t.0);
    }
    let mut walk = CycleWalk {
        closed: std::mem::take(&mut cx.lazy.cycle_closed),
        ..CycleWalk::default()
    };
    // An `any` or interface value at the top holds a value of some live type, checked as such.
    let found =
        (types.into_iter()).any(|t| reaches_back(cx, t, (&mut walk, &insts), (0, 0)).is_none());
    cx.lazy.cycle_closed = walk.closed;
    found
}

/// Does `console.log` take a value of type `t` (`body::printable`)? Remembered for the check.
fn printable(cx: &mut Ctx, t: TyId) -> bool {
    if let Some(&p) = cx.lazy.printable.get(&t) {
        return p;
    }
    let mut known = std::mem::take(&mut cx.lazy.printable);
    crate::body::expr::note_printable(cx, t, &mut known);
    let p = known[&t];
    cx.lazy.printable = known;
    p
}

/// The live instantiations of each generic subclass (a class with a base and type parameters), and
/// whether one has a type parameter in it.
type Insts = rustc_hash::FxHashMap<DefId, (Vec<TyId>, bool)>;

/// The walk of [`may_cycle`], which visits each type once: what a type holds is a graph, and a
/// type reaches itself when it shares a strongly connected component with another, or holds
/// itself (Tarjan's algorithm). Interface values hold one another, so that walking every way
/// through them would take time exponential in their number.
#[derive(Default)]
struct CycleWalk {
    /// The types on the way from a live type, each with how many objects lowering tracks (class
    /// and struct instances, `Map`s, `Set`s and arrays) come before it.
    path: rustc_hash::FxHashMap<TyId, u32>,
    /// The types visited whose component isn't complete, with their positions in `stack`.
    at: rustc_hash::FxHashMap<TyId, usize>,
    stack: Vec<TyId>,
    /// The types that reach no cycle with a tracked object.
    closed: rustc_hash::FxHashSet<TyId>,
}

/// Does `t` (after `tracked` tracked objects on the way) reach a cycle with a tracked object on
/// it? `None` if so. Otherwise the lowest position in `CycleWalk::stack` the walk from `t` met.
fn reaches_back(
    cx: &mut Ctx,
    t: TyId,
    (walk, insts): (&mut CycleWalk, &Insts),
    (depth, tracked): (u32, u32),
) -> Option<usize> {
    if walk.closed.contains(&t) {
        return Some(usize::MAX);
    }
    if walk.path.get(&t).is_some_and(|&before| tracked > before) {
        return None;
    }
    if let Some(&at) = walk.at.get(&t) {
        return Some(at);
    }
    if depth > CYCLE_DEPTH {
        return None;
    }
    let at = walk.stack.len();
    walk.stack.push(t);
    walk.at.insert(t, at);
    walk.path.insert(t, tracked);
    let inner = tracked + is_tracked(cx, t) as u32;
    let mut low = at;
    for p in held(cx, t, insts)? {
        low = low.min(reaches_back(cx, p, (walk, insts), (depth + 1, inner))?);
    }
    walk.path.remove(&t);
    if low == at {
        // The component of `t` is complete.
        let component = walk.stack.split_off(at);
        if component.len() > 1 && component.iter().any(|&c| is_tracked(cx, c)) {
            return None;
        }
        for c in component {
            walk.at.remove(&c);
            walk.closed.insert(c);
        }
    }
    Some(low)
}

/// Are `a` (an implementation's type, generic) and `b` (a live type) the same kind of type: the
/// same class or struct, or both arrays, maps, tuples, strings and so on?
fn same_head(cx: &Ctx, a: TyId, b: TyId) -> bool {
    match (cx.ty.kind(a), cx.ty.kind(b)) {
        (TyKind::Adt(x, _), TyKind::Adt(y, _)) => x == y,
        (TyKind::Param(_), _) => true,
        (x, y) => std::mem::discriminant(x) == std::mem::discriminant(y),
    }
}

/// Does lowering track a value of type `t` for cycles (`format_once`): a class or struct
/// instance, a `Map`, a `Set` or an array? An array of `any`s only where the program puts one
/// into an `any`: std's own code for `any` has some, which hold no cycle.
fn is_tracked(cx: &Ctx, t: TyId) -> bool {
    match cx.ty.kind(t) {
        TyKind::Map(..) => true,
        TyKind::Array(e) => cx.lazy.dyn_array || !matches!(cx.ty.kind(*e), TyKind::Dyn(..)),
        TyKind::Adt(d, _) => cx.adt(*d).is_some(),
        _ => false,
    }
}

/// The types a value of type `t` holds and printing shows; `None` when it can hold anything.
/// `insts`: the live instantiations of the generic subclasses.
fn held(cx: &mut Ctx, t: TyId, insts: &Insts) -> Option<Vec<TyId>> {
    let kind = cx.ty.kind(t).clone();
    Some(match kind {
        // What live code puts into one; anything when the program's generic code puts a type
        // parameter's value into one (its instances are not followed there). std's generic code
        // keeps the `any`s it makes to itself.
        TyKind::Dyn(..) if cx.lazy.dyn_generic => return None,
        // An interface value holds what live code converts to one, of a type implementing it
        // (another interface value may be any of those).
        TyKind::Dyn(i, _) if cx.dynamic(t).is_none() => {
            let held: Vec<TyId> = cx.lazy.dyn_held.iter().copied().collect();
            (held.into_iter())
                .filter(|&h| {
                    matches!(cx.ty.kind(h), TyKind::Dyn(..))
                        || (cx.impls.iter()).any(|x| x.iface == i && same_head(cx, x.ty, h))
                })
                .collect()
        }
        TyKind::Dyn(..) => cx.lazy.dyn_held.iter().copied().collect(),
        TyKind::Array(e) | TyKind::Option(e, _) | TyKind::Shared(e) => vec![e],
        TyKind::Tuple(es) => es,
        TyKind::Map(a, b) | TyKind::Result(a, b) | TyKind::Promise(a, b) => vec![a, b],
        TyKind::Adt(d, args) => {
            if let Some(members) = cx.union_members(t) {
                return Some(members);
            }
            if let Some(e) = cx.enum_info(d) {
                let payloads: Vec<TyId> = (e.variants.iter())
                    .flat_map(|v| v.payload.iter().copied())
                    .collect();
                return Some(payloads.into_iter().map(|p| cx.subst(p, &args)).collect());
            }
            let Some(a) = cx.adt(d) else {
                return Some(vec![]);
            };
            let fields: Vec<TyId> = a.fields.iter().map(|f| f.ty).collect();
            let mut parts: Vec<TyId> = fields.into_iter().map(|f| cx.subst(f, &args)).collect();
            let subclasses = cx.lazy.subclasses.get(&d).cloned().unwrap_or_default();
            for s in subclasses
                .into_iter()
                .filter(|s| cx.lazy.live.adts.contains(s))
            {
                // A generic subclass as each of its live instantiations: its type arguments may
                // be how a value reaches itself. Anything when generic code makes one.
                match (cx.adt(s), insts.get(&s)) {
                    (Some(sa), _) if sa.generics.names.is_empty() => {
                        parts.push(cx.ty.intern(TyKind::Adt(s, vec![])))
                    }
                    (Some(_), Some((_, true))) => return None,
                    (Some(_), Some((ts, false))) => parts.extend(ts),
                    _ => {}
                }
            }
            parts
        }
        // Scalars, functions (printed by name) and type parameters (their instances are live
        // types of their own).
        _ => vec![],
    })
}

/// The prelude's `Proxy` class, by its qualified name ([`def_name`]): a program that has it may
/// make typed proxies' views ([`Construct::View`]).
pub(super) const PROXY_CLASS: &str = velt_common::std_item!(lang_proxy, "Proxy");

/// The name that finds function, class or constant `d` again next round.
pub(in super::super) fn def_name(cx: &Ctx, d: DefId) -> Option<String> {
    match &cx.info[d.0 as usize] {
        DefInfo::Fn(f) => Some(f.name.clone()),
        DefInfo::Adt(a) => Some(a.qual_name.clone()),
        DefInfo::Global(g) => Some(g.name.clone()),
        _ => None,
    }
}

/// The type arguments `e` names or has in its type.
fn type_args_in(ty: &crate::types::Types, e: &hir::Expr, out: &mut Vec<TyId>) {
    if let TyKind::Adt(_, args) = ty.kind(e.ty) {
        out.extend(args);
    }
    match &e.kind {
        hir::ExprKind::Call {
            callee: hir::Callee::Def(_, targs),
            ..
        } => out.extend(targs),
        hir::ExprKind::New { type_args, .. } => out.extend(type_args),
        _ => {}
    }
}

fn is_param(cx: &Ctx, t: TyId) -> bool {
    matches!(cx.ty.kind(t), TyKind::Param(_) | TyKind::Op(..))
}

pub(super) fn format_bit(cx: &mut Ctx, t: TyId) -> ConstructSet {
    match may_print_int(cx, t) {
        true => Construct::Format.bit(),
        false => 0,
    }
}

/// What one definition of a non-std module, walked into `w` from `start` on, tells the hooks that
/// wait for what the program does. std's own code doesn't count here: it puts its records into
/// `any` values in most programs, and where lowering builds its text conversions and a float hook
/// stayed unchecked, it calls the runtime. The integer hooks, which have no such fallback, count
/// the constructs of live code, std's included.
pub(super) fn note_program_code(
    cx: &mut Ctx,
    w: &mut super::Walk,
    (types, conversions, into_any, first_text): (usize, usize, usize, usize),
    targs: usize,
) {
    cx.lazy.live.texts.extend(&w.texts[first_text..]);
    note_program_dyn(cx, &w.into_any[into_any..]);
    super::super::literal_method::note_boxed(cx, &w.into_any[into_any..]);
    if may_view(cx, &w.conversions[conversions..], &w.into_any[into_any..]) {
        cx.lazy.live.present |= Construct::View.bit();
    }
    super::extra_keys::note_targets(cx, &w.conversions[conversions..]);
    super::super::tuple_conversions::note_tuple_conversions(
        cx,
        &w.conversions[conversions..],
        &w.into_any[into_any..],
    );
    let given = std::mem::take(&mut w.given);
    let types_here = &w.types[types..];
    super::super::record_conversions::note_given(cx, types_here, &given, &mut w.asked_records);
    if !cx.lazy.record_hooks {
        super::super::record_conversions::note_user_conversions(
            cx,
            &w.types[types..],
            (&w.targs[targs..], &mut w.asked_records),
            &w.conversions[conversions..],
            &w.into_any[into_any..],
        );
    }
}

/// May the program's own code with these conversions of an `any` and these `(value, dynamic)`
/// types put into one make a view ([`Construct::View`])? Lowering makes an array or record view
/// only where the program's own code converts an `any` (velt_vir `array_view.rs`
/// `note_array_view`, `record_view.rs` `note_record_view`): explicitly (`AnyTo`), or in the glue
/// of what it puts into one, a member written or a method called through the `any` converting its
/// value or arguments. A conversion to a scalar (`a as number`) makes none, and a scalar put
/// into an `any` has no such glue.
fn may_view(cx: &Ctx, conversions: &[TyId], into_any: &[(TyId, TyId)]) -> bool {
    let scalar = |t: TyId| {
        matches!(
            cx.ty.kind(t),
            TyKind::Int(_)
                | TyKind::Float(_)
                | TyKind::Bool
                | TyKind::Str
                | TyKind::Unit
                | TyKind::Never
                | TyKind::Symbol
                | TyKind::Literal(_)
        )
    };
    conversions.iter().any(|&t| !scalar(t))
        || (into_any.iter()).any(|&(v, d)| cx.dynamic(d).is_some() && !scalar(v))
}

// The encoding of a finished unit (`units::codec`): every field, so a new one fails to build.
crate::units::codec::structs! {
    Assumed {
        frozen, record_views, left_out, made_ifaces, made_rounds, made_off, kept_literals, literal_unions, field_types,
        strict_catches, no_fn_keeps,
        constructs, defs, record_conversion, tasks, hooks, own, module_state, promises, host_text, views, view_extends, no_views,
        no_fills, literal_views, deleted, record_refusals,
    }
}
