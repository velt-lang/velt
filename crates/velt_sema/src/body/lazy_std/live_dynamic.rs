//! What is live that no code of the program names: the classes of the values an `any` may hold,
//! and velt/math's `BigInt`.

use rustc_hash::FxHashSet;
use velt_common::std_hooks::hook_index;

use crate::ctx::Ctx;
use crate::hir::{DefId, TyId, TyKind};
use crate::names_cause;

use super::{
    class_methods, hook_class, live_classes, live_types, note_std_uses, units_walk, ANY_BIGINT,
};

/// Lowering can call these hooks by name once it has an `any`. A program with none doesn't
/// need their modules. A build by units seeds the same hooks, which wait for their live types.
pub(super) const DYNAMIC_MODULES: &[&str] = &[
    velt_common::std_module!(lang_hooks_any_array_methods),
    velt_common::std_module!(lang_hooks_any_methods),
    velt_common::std_module!(lang_hooks_any_string_patterns),
    velt_common::std_module!(lang_hooks_array_view),
    velt_common::std_module!(lang_hooks_array_view_bytes),
    velt_common::std_module!(lang_hooks_array_view_sort),
];

/// The classes of the values lowering's glue makes from an `any` or finds in one, which no code
/// in the program has to mention: the `ArrayView` an `any` converted to an array is
/// (`velt_vir` `array_view.rs`), and the `Error`s it may hold, that its text and an uncaught
/// report of it call (`any_text`, `entry.rs` `push_dynamic_thrown`), with the `TypeError` its
/// operations throw among their subclasses.
pub(super) fn dynamic_classes(cx: &mut Ctx) {
    if !std::mem::replace(&mut cx.lazy.live.dynamic_classes, true) {
        if super::super::lowers(cx) && !cx.lazy.live.units {
            if cx.lazy.live.finishing {
                // A definition made after the passes first needed an `any`.
                cx.lazy.live.late.constructs |= super::Construct::Dynamic.bit();
                return;
            }
            for path in DYNAMIC_MODULES {
                cx.demand_std(path);
            }
        }
        let view = hook_class(cx, hook_index::array_view);
        let error = cx.prelude_adt("Error");
        live_classes(cx, view);
        live_classes(cx, error);
    }
}

/// velt/math's `BigInt` is live once it is loaded, which a program naming the type `bigint`
/// does (#1088): a type holding it (`type Primitive = string | bigint`) gets its drop and
/// printing glue, which call its methods, though no live code needs to have a value of it.
/// Such a program may hold one as `any`, which lowering notes itself ([`ANY_BIGINT`], no
/// `noteStdUse` in live code): std's blocks guarded with it are live too.
pub(super) fn bigint_root(cx: &mut Ctx) {
    let t = cx.bigint_type();
    if !cx.is_bigint_ty(t) {
        return;
    }
    if units_walk::unloaded_type(cx, t) {
        return;
    }
    if !cx.lazy.live.types.contains(&t) {
        live_types(cx, vec![t]);
    }
    if !cx.lazy.live.std_noted.contains(ANY_BIGINT) {
        note_std_uses(cx, vec![ANY_BIGINT.to_string()], vec![]);
    }
}

/// How far [`held_members`] followed the types of the values lowering's glue writes, reads or
/// drops.
#[derive(Clone, Default)]
pub(super) struct Held {
    /// What live code prints, throws or puts into an `any` (`Walk::formats`).
    pub(super) roots: FxHashSet<TyId>,
    /// The type arguments in live code.
    pub(super) targs: FxHashSet<TyId>,
    /// The program's own generic code prints a value of a type parameter's type, or puts it into
    /// an `any`.
    pub(super) generic: bool,
    /// What was followed from those, and from every live type for what a drop runs.
    pub(super) held: Followed,
    pub(super) dropped: Followed,
    /// Descriptor comparisons need the byte methods but don't make a type printable.
    pub(super) compared: Followed,
    /// Only the program supplies types for its own generic conversions. In particular
    /// std's internal use of byte buffers says nothing about an array viewed by the user.
    pub(super) given: FxHashSet<TyId>,
    /// How many types it started from, and what else says from which.
    pub(super) from: (usize, usize, bool, bool),
}

/// The types and classes a walk met.
#[derive(Clone, Default)]
pub(super) struct Followed {
    pub(super) types: FxHashSet<TyId>,
    pub(super) adts: FxHashSet<DefId>,
}

impl Followed {
    /// The types of the values that values of the types `todo` may have in them and that this
    /// walk had not met: elements, fields (a class's subclasses' too), the members of unions and
    /// the payloads of enums, and `todo` itself. Not an error's `cause`, which nothing prints.
    fn follow(&mut self, cx: &mut Ctx, mut todo: Vec<TyId>) -> Vec<TyId> {
        let mut met = vec![];
        while let Some(t) = todo.pop() {
            if !self.types.insert(t) {
                continue;
            }
            met.push(t);
            let kind = cx.ty.kind(t).clone();
            todo.extend(crate::types::contents(&kind));
            let TyKind::Adt(d, args) = kind else { continue };
            todo.extend(class_methods::variant_payloads(cx, d, &args));
            let mut adts = vec![d];
            while let Some(d) = adts.pop() {
                if self.adts.insert(d) {
                    if let Some(a) = cx.adt(d) {
                        todo.extend(names_cause::field_types(cx, d).into_iter().chain(a.base));
                    }
                    adts.extend(cx.lazy.subclasses.get(&d).into_iter().flatten());
                }
            }
        }
        met
    }
}

/// The types of the parameters and results of the members that code calls, reads or writes through
/// an `any`, of the program's classes among `adts`: glue converts an argument from an `any`, and a
/// result to one, whichever member of a union it is. `met`: the classes asked for before.
fn member_types(cx: &Ctx, adts: &FxHashSet<DefId>, met: &mut FxHashSet<DefId>) -> Vec<TyId> {
    let mut out = vec![];
    if !class_methods::every_method(cx) {
        return out;
    }
    let mut todo: Vec<DefId> = adts.iter().copied().collect();
    while let Some(d) = todo.pop() {
        if !met.insert(d) || crate::any_iface_sites::std_def(cx, d) {
            continue;
        }
        let Some(a) = cx.adt(d) else { continue };
        todo.extend(a.base.and_then(|b| cx.class_of(b)).map(|b| b.0));
        let facts = &cx.method_facts;
        for (key, m) in a.methods.iter().filter(|(_, m)| !m.is_static) {
            let f = cx.fn_info(m.def);
            // An accessor's glue is in the table of every class (`any::dyn_members`).
            let accessor = f.is_getter || crate::defs::is_setter_key(key);
            if accessor || facts.computed_glue || facts.glue_keys.contains(key) {
                out.extend(f.params.iter().map(|p| p.ty).chain([f.ret]));
            }
        }
    }
    out
}

/// The program's own code prints, throws or puts into an `any` values of the types `formats`: one
/// that mentions a type parameter may be of any live type ([`Held::generic`]).
pub(super) fn note_generic(cx: &mut Ctx, formats: &[TyId]) {
    cx.lazy.live.held.generic |= formats.iter().any(|&t| cx.ty.mentions_param(t));
}

/// An `AnyTo` also asks for the target's descriptor (`any_holds_own` in velt_vir).
/// Its table may have all the target's methods even if only the original is boxed
/// (e.g. in velt dev). Follow nested types without treating a cast as a print or a box.
pub(super) fn descriptors(cx: &mut Ctx, targets: &[TyId], args: &[TyId]) {
    cx.lazy.live.held.given.extend(args);
    compared_bytes(cx, targets);
}

fn compared_bytes(cx: &mut Ctx, targets: &[TyId]) {
    if targets.is_empty() || cx.lazy.live.kinds & super::roots::HELD_BYTES != 0 {
        return;
    }
    let mut compared = std::mem::take(&mut cx.lazy.live.held.compared);
    let new = compared.follow(cx, targets.to_vec());
    cx.lazy.live.held.compared = compared;
    note_bytes(cx, &new);
}

fn note_bytes(cx: &mut Ctx, types: &[TyId]) {
    if cx.lazy.live.kinds & super::roots::HELD_BYTES != 0 {
        return;
    }
    for &t in types {
        if cx.ty.table.is_byte_array(t) {
            cx.lazy.live.kinds |= super::roots::HELD_BYTES;
            return;
        }
        // The walk sees T or T[] before substitution. The call giving T its type
        // can be walked before or after this definition.
        match cx.ty.kind(t) {
            TyKind::Param(_) | TyKind::Op(..) => cx.lazy.live.kinds |= PARAM,
            TyKind::Array(e) if matches!(cx.ty.kind(*e), TyKind::Param(_) | TyKind::Op(..)) => {
                cx.lazy.live.kinds |= PARAM_ARRAY;
            }
            _ => {}
        }
    }
}

// Beside HELD_BYTES in Live::kinds. A T[] made in lowering need not occur as
// a concrete type in the program, even when a call supplies u8 for T.
const PARAM: u32 = 1 << 29;
const PARAM_ARRAY: u32 = 1 << 30;

pub(super) fn generic_bytes(cx: &mut Ctx) {
    let live = &cx.lazy.live;
    if live.kinds & super::roots::HELD_BYTES != 0 || live.kinds & PARAM == 0 {
        return;
    }
    // A type argument can itself hold bytes (T = u8[][]) or introduce the array
    // (T = U[] in a caller which another call gives U = u8).
    let args: Vec<_> = live
        .held
        .given
        .difference(&live.held.compared.types)
        .copied()
        .collect();
    compared_bytes(cx, &args);
    let live = &mut cx.lazy.live;
    if live.kinds & PARAM_ARRAY != 0
        && live
            .held
            .given
            .iter()
            .any(|&t| matches!(cx.ty.kind(t), TyKind::Int(crate::hir::IntTy::U8)))
    {
        live.kinds |= super::roots::HELD_BYTES;
    }
}

/// The members of the unions, and the payloads of the enums, in a value that is printed, thrown
/// or put into an `any`: lowering's glue for it (velt_vir `glue/format.rs`, `any_glue.rs`) writes
/// or reads whichever member it is, so `console.log` of a `{ at: Date | string }` and
/// `(Set<number> | number[])[]` held as `any` call methods of `Date` and `Set`, though no code
/// makes one. So does the text of a type argument's values where generic code writes them
/// (`xs.join()`), and the drop of any value for a member with a `[Symbol.dispose]()`. Elsewhere
/// such a type alone makes no member live (`string | RegExp`, a parameter of std's): only code
/// that has the member as such calls its methods. The values such a value's members take and give
/// through an `any` count as it does ([`member_types`]).
pub(super) fn held_members(cx: &mut Ctx) {
    let live = &cx.lazy.live;
    let (all, texts) = (live.held.generic, live.texts_generic);
    let from = (
        live.types.len(),
        live.held.roots.len()
            + live.held.targs.len()
            + cx.method_facts.glue_keys.len()
            + usize::from(cx.method_facts.computed_glue)
            + usize::from(class_methods::every_method(cx)),
        all,
        texts,
    );
    if live.held.from == from {
        return;
    }
    let mut roots: Vec<TyId> = live.held.roots.iter().copied().collect();
    if texts {
        roots.extend(&live.held.targs);
    }
    let types: Vec<TyId> = live.types.iter().copied().collect();
    if all {
        roots.extend(&types);
    }
    let mut held = std::mem::take(&mut cx.lazy.live.held);
    held.from = from;
    let (mut members, mut met) = (vec![], FxHashSet::default());
    while !roots.is_empty() {
        members.extend(held.held.follow(cx, roots));
        roots = member_types(cx, &held.held.adts, &mut met);
    }
    note_bytes(cx, &members);
    for t in held.dropped.follow(cx, types) {
        if (cx.class_of(t)).is_some_and(|(d, _)| class_methods::disposes(cx, d)) {
            members.push(t);
        }
    }
    cx.lazy.live.held = held;
    live_types(cx, members);
}
