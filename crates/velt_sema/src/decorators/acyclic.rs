//! `@acyclic()` on a class of std (std/lang/intrinsics/decorators.velt): its objects never take
//! part in a reference cycle, though its type can hold itself (a copy-on-write tree), so the cycle
//! analysis leaves it out (velt_vir `boxing/cycles.rs`; docs/internals/design/cycles.md "Acyclic
//! classes"). Found by the role `decorator_acyclic`, not by the name a use is written with.
//!
//! Whether it holds is std's to keep, which the comment at each use explains: no program can
//! write it, so a program's own classes are always analysed.

use velt_common::{std_hook, Span};

use crate::ctx::{Ctx, Item};
use crate::hir::{AdtKind, DecoratorTarget, DefId};

/// The decorator's definition, when its module is loaded.
fn role(cx: &Ctx) -> Option<DefId> {
    match cx.std_def(std_hook!(decorator_acyclic)) {
        Some(Item::Def(d)) => Some(d),
        _ => None,
    }
}

/// A use of `@acyclic()` on type `d` is on a class declared in std.
pub(super) fn check(cx: &mut Ctx, d: DefId) {
    let Some(want) = role(cx) else { return };
    let Some(uses) = cx.decorator_uses.filling().get(&DecoratorTarget::Def(d)) else {
        return;
    };
    let Some(span): Option<Span> = uses.iter().find(|u| u.def == want).map(|u| u.span) else {
        return;
    };
    let class = cx.adt(d).is_some_and(|a| a.kind == AdtKind::Class);
    if !class || !cx.declared_in_std(d) {
        cx.err("`@acyclic` applies to a class declared in std", span);
    }
}

/// Is class `d` declared in std with `@acyclic()`? Read from its declaration, so the live walk
/// can ask before decorator uses are recorded (lazy_std `live.rs`, `Construct::Cycles`).
pub(crate) fn marked(cx: &Ctx, d: DefId) -> bool {
    let Some(a) = cx.adt(d) else {
        return false;
    };
    let Some(decl) = a.decl.get().filter(|t| !t.decorators.is_empty()) else {
        return false;
    };
    if !cx.declared_in_std(d) {
        return false;
    }
    let Some(want) = role(cx) else {
        return false;
    };
    let m = a.module;
    (decl.decorators.iter()).any(|dec| super::known::written_def(cx, m, dec) == Some(want))
}
