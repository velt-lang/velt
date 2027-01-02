//! The tests of an unset array field's `undefined` box that sema adds where the types fold a test
//! of an array value (`Intrinsic::MayBeUndefined`, body/expr/maybe_undefined.rs), taken out again
//! in a program where no array field is ever left unset (`Ctx::unset_fields`, known once
//! `ctor_reads` has run). There the box doesn't exist: `mayBeUndefined(xs) ? a : b` is `b` and
//! `mayBeUndefined(xs)` is `false`, so the ownership passes and lowering see the HIR such a
//! program had before the tests, and its code is the same.

use crate::ctx::Ctx;
use crate::hir::{Callee, Def, DefId, Expr, ExprKind as E, Intrinsic, Lit, TyKind};
use crate::visit::{self, VisitMut};

/// Takes the tests out where the program has no array or union field a constructor may leave unset.
///
/// In a build by units (`crate::units`), std's unit keeps its tests: whether a field is left
/// unset is the program's to tell, and its definitions are frozen by the program's stage. There
/// lowering folds a test to `false` where the program has no such field (`may_be_undefined_array`).
pub(crate) fn strip_unless_needed(cx: &mut Ctx) {
    if cx.makes_unit() || any_unset_tested(cx) {
        return;
    }
    for i in 0..cx.defs.len() {
        // Read first: most bodies have no test, and what was kept of a body written is read anew.
        let asked = cx.is_asked(DefId(i as u32));
        if !asked || cx.is_frozen(DefId(i as u32)) || !has_test(&cx.defs[i]) {
            continue;
        }
        match cx.defs.get_mut(i) {
            Some(Some(Def::Fn(f))) => visit::block(&mut f.body.block, &mut Strip),
            Some(Some(Def::Global(g))) => visit::expr(&mut g.init, &mut Strip),
            _ => {}
        }
    }
}

/// Does a field of array or union type appear among the fields a constructor may leave unset?
fn any_unset_tested(cx: &Ctx) -> bool {
    cx.unset_fields.iter().any(|&(d, i)| {
        let Some(a) = cx.adt(d) else {
            return false;
        };
        a.fields
            .get(i as usize)
            .is_some_and(|f| match cx.ty.kind(f.ty) {
                TyKind::Array(_) | TyKind::Param(_) => true,
                _ => cx.union_def(f.ty).is_some(),
            })
    })
}

/// Is `e` a `mayBeUndefined(xs)` test?
fn is_test(e: &Expr) -> bool {
    matches!(
        e.kind,
        E::Call {
            callee: Callee::Intrinsic(Intrinsic::MayBeUndefined),
            ..
        }
    )
}

fn has_test(d: &Option<Def>) -> bool {
    let mut found = false;
    let mut look = |e: &Expr| found |= is_test(e);
    match d {
        Some(Def::Fn(f)) => crate::visit_ref::exprs(&f.body.block, &mut look),
        Some(Def::Global(g)) => crate::visit_ref::exprs_in(&g.init, &mut look),
        _ => {}
    }
    found
}

struct Strip;

impl VisitMut for Strip {
    fn expr(&mut self, e: &mut Expr) {
        // Pre-order: the expression put in place is visited after this.
        loop {
            if is_test(e) {
                e.kind = E::Lit(Lit::Bool(false));
                return;
            }
            match &mut e.kind {
                E::If { cond, els, .. } if is_test(cond) => {
                    let kept = take(els);
                    *e = kept;
                }
                // `fieldLeftUnset(x.f) ? true : mayBeUndefined(x.f)` (`or_undefined_test`): the
                // field's own test.
                E::If { cond, then, els }
                    if is_test(els) && matches!(then.kind, E::Lit(Lit::Bool(true))) =>
                {
                    let kept = take(cond);
                    *e = kept;
                }
                _ => return,
            }
        }
    }
}

/// The expression in `b`, a `null` left in its place.
fn take(b: &mut Expr) -> Expr {
    let null = Expr {
        kind: E::Lit(Lit::Null),
        ty: b.ty,
        span: b.span,
    };
    std::mem::replace(b, null)
}
