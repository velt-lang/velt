//! What is live that no code of the program names: the classes of the values an `any` may hold,
//! velt/math's `BigInt`, and the functions that convert an `any` to a function type.

use rustc_hash::FxHashSet;
use velt_common::std_hooks::hook_index;

use crate::ctx::Ctx;
use crate::hir::{DefId, TyId, TyKind};

use super::{
    class_methods, hook_class, live_classes, live_types, mark, note_std_uses, units_walk,
    ANY_BIGINT,
};

/// The classes of the values lowering's glue makes from an `any` or finds in one, which no code
/// in the program has to mention: the `ArrayView` an `any` converted to an array is
/// (`velt_vir` `array_view.rs`), and the `Error`s it may hold, that its text and an uncaught
/// report of it call (`any_text`, `entry.rs` `push_dynamic_thrown`), with the `TypeError` its
/// operations throw among their subclasses.
pub(super) fn dynamic_classes(cx: &mut Ctx) {
    if !std::mem::replace(&mut cx.lazy.live.dynamic_classes, true) {
        let view = hook_class(cx, hook_index::array_view);
        let error = cx.prelude_adt("Error");
        live_classes(cx, view);
        live_classes(cx, error);
    }
}

/// The roots of this file: `BigInt` and the conversion functions.
pub(super) fn roots(cx: &mut Ctx) {
    bigint_root(cx);
    fn_view_roots(cx);
}

/// The functions `(f: any) => F` made for the conversions of an `any` to a type holding a function
/// (`Program::any_fn_views`): lowering finds one by the type it gives, so no code names it. The
/// program's own are live as its definitions ([`super::roots::seed`]); one made for a cast in a
/// package it depends on is live here. By units, not those of std's unit, which holds them for
/// all of std.
fn fn_view_roots(cx: &mut Ctx) {
    if !crate::body::lazy_std::lowers(cx) {
        return;
    }
    let base = if cx.units { cx.unit_base } else { 0 };
    let made = cx.fn_views.made.values().flatten().copied();
    let mut made: Vec<DefId> = made.filter(|d| d.0 >= base).collect();
    made.sort_unstable();
    for d in made {
        mark(cx, d);
    }
}

/// velt/math's `BigInt` is live once it is loaded, which a program naming the type `bigint`
/// does (#1088): a type holding it (`type Primitive = string | bigint`) gets its drop and
/// printing glue, which call its methods, though no live code needs to have a value of it.
/// Such a program may hold one as `any`, which lowering notes itself ([`ANY_BIGINT`], no
/// `noteStdUse` in live code): std's blocks guarded with it are live too.
fn bigint_root(cx: &mut Ctx) {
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
    /// the payloads of enums, and `todo` itself.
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
                        todo.extend(a.fields.iter().map(|f| f.ty).chain(a.base));
                    }
                    adts.extend(cx.lazy.subclasses.get(&d).into_iter().flatten());
                }
            }
        }
        met
    }
}

/// The program's own code prints, throws or puts into an `any` values of the types `formats`: one
/// that mentions a type parameter may be of any live type ([`Held::generic`]).
pub(super) fn note_generic(cx: &mut Ctx, formats: &[TyId]) {
    let generic = &mut cx.lazy.live.held.generic;
    for &t in formats {
        cx.ty
            .visit(t, &mut |k| *generic |= matches!(k, TyKind::Param(_)));
    }
}

/// The members of the unions, and the payloads of the enums, in a value that is printed, thrown
/// or put into an `any`: lowering's glue for it (velt_vir `glue/format.rs`, `any_glue.rs`) writes
/// or reads whichever member it is, so `console.log` of a `{ at: Date | string }` and
/// `(Set<number> | number[])[]` held as `any` call methods of `Date` and `Set`, though no code
/// makes one. So does the text of a type argument's values where generic code writes them
/// (`xs.join()`), and the drop of any value for a member with a `[Symbol.dispose]()`. Elsewhere
/// such a type alone makes no member live (`string | RegExp`, a parameter of std's): only code
/// that has the member as such calls its methods.
pub(super) fn held_members(cx: &mut Ctx) {
    let live = &cx.lazy.live;
    let (all, texts) = (live.held.generic, live.texts_generic);
    let from = (
        live.types.len(),
        live.held.roots.len() + live.held.targs.len(),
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
    let mut members = held.held.follow(cx, roots);
    for t in held.dropped.follow(cx, types) {
        if (cx.class_of(t)).is_some_and(|(d, _)| class_methods::disposes(cx, d)) {
            members.push(t);
        }
    }
    cx.lazy.live.held = held;
    live_types(cx, members);
}
