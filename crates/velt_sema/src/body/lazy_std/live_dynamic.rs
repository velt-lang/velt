//! What is live that no code of the program names: the classes of the values an `any` may hold,
//! and velt/math's `BigInt`.

use velt_common::std_hooks::hook_index;

use crate::ctx::Ctx;

use super::{hook_class, live_classes, live_types, note_std_uses, units_walk, ANY_BIGINT};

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
