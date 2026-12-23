//! What is live that no code of the program names: the classes of the values an `any` may hold,
//! and velt/math's `BigInt`.

use rustc_hash::FxHashSet;
use velt_common::std_hooks::hook_index;

use crate::ctx::Ctx;
use crate::hir::{DefId, TyId, TyKind};

use super::{
    class_methods, hook_class, live_classes, live_types, note_std_uses, units_walk, ANY_BIGINT,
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

/// How far [`held_members`] followed the types of the values an `any` may hold.
#[derive(Clone, Default)]
pub(super) struct Held {
    pub(super) types: FxHashSet<TyId>,
    pub(super) adts: FxHashSet<DefId>,
    /// The number of types it started from, and whether those were all the live ones.
    pub(super) from: (usize, bool),
}

/// The members of the unions, and the payloads of the enums, that a value put into an `any` has
/// in it: `(Set<number> | number[])[]` holds a `Set` to the glue that reads its elements as
/// `any` (velt_vir `any_glue.rs`), which has a table for each member, though no code makes one.
/// Elsewhere such a type alone makes no member live: only code that has the member as such calls
/// its methods.
pub(super) fn held_members(cx: &mut Ctx) {
    // Generic code that puts a value of a type parameter into an `any` may put any there.
    let all = cx.lazy.dyn_generic;
    let roots = match all {
        true => &cx.lazy.live.types,
        false => &cx.lazy.dyn_held,
    };
    if cx.lazy.live.held.from == (roots.len(), all) {
        return;
    }
    let mut todo: Vec<TyId> = roots.iter().copied().collect();
    let mut held = std::mem::take(&mut cx.lazy.live.held);
    held.from = (todo.len(), all);
    let mut members = vec![];
    while let Some(t) = todo.pop() {
        if !held.types.insert(t) {
            continue;
        }
        let kind = cx.ty.kind(t).clone();
        todo.extend(crate::types::contents(&kind));
        let TyKind::Adt(d, args) = kind else { continue };
        let payloads = class_methods::variant_payloads(cx, d, &args);
        members.extend(&payloads);
        todo.extend(payloads);
        // A class's fields and its subclasses', as `live_types_of` follows them.
        let mut adts = vec![d];
        while let Some(d) = adts.pop() {
            if held.adts.insert(d) {
                if let Some(a) = cx.adt(d) {
                    todo.extend(a.fields.iter().map(|f| f.ty).chain(a.base));
                }
                adts.extend(cx.lazy.subclasses.get(&d).into_iter().flatten());
            }
        }
    }
    cx.lazy.live.held = held;
    live_types(cx, members);
}
