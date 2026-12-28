//! Which classes' objects the program keeps, as far as its checked code tells: an object that is only
//! compared (`v.constructor === Shape`) is gone after it, so nothing asks it for a static member.

use rustc_hash::{FxHashMap, FxHashSet};

use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::{Callee, DefId, Expr, ExprKind as E, Intrinsic};

/// The objects of classes that are more than compared.
#[derive(Default)]
pub(super) struct Kept {
    /// Those of the classes named where a dynamic value is expected.
    pub(super) named: FxHashSet<DefId>,
    /// Those `x.constructor` gives.
    pub(super) read: bool,
}

/// What the code made so far keeps of the objects of `classes`.
pub(super) fn find(cx: &Ctx, classes: &[DefId]) -> Kept {
    let objects: FxHashMap<DefId, DefId> = (cx.objects.class_values.iter())
        .filter(|((class, _), _)| classes.contains(class))
        .map(|((class, _), global)| (*global, *class))
        .collect();
    let mut kept = Kept::default();
    let mut reads = false;
    for i in crate::body::lazy_std::walked(cx, cx.defs.len()) {
        let d = DefId(i as u32);
        // Its body gives the objects: what `x.constructor` is asked for is the call's to say.
        if reads_constructor(cx, d) {
            continue;
        }
        // By address: a comparison is visited before its operands.
        let mut compared: FxHashSet<*const Expr> = FxHashSet::default();
        code_of(cx, d, &mut |e| match &e.kind {
            E::Call {
                callee: Callee::Intrinsic(Intrinsic::AnyStrictEq),
                args,
            } => args.iter().for_each(|a| operands(a, &mut compared)),
            E::Global(g) => {
                if let Some(class) = objects.get(g).filter(|_| !compared.contains(&(e as _))) {
                    kept.named.insert(*class);
                }
            }
            E::Call {
                callee: Callee::Def(f, _),
                ..
            } if reads_constructor(cx, *f) => {
                reads = true;
                kept.read |= !compared.contains(&(e as _));
            }
            _ => {}
        });
    }
    // Made, though no read of one was seen: not for this to say what becomes of them.
    kept.read |= !reads;
    kept
}

/// Calls `f` on every expression of `d`'s code: also of what a function's parameters are without an
/// argument, and of the initializers a class gives fields it inherits.
fn code_of(cx: &Ctx, d: DefId, f: &mut dyn FnMut(&Expr)) {
    match cx.info.get(d.0 as usize) {
        Some(DefInfo::Fn(info)) => {
            let defaults = info.params.iter().filter_map(|p| p.default.as_ref());
            defaults.for_each(|e| crate::visit_ref::exprs_in(e, f));
        }
        Some(DefInfo::Adt(info)) => {
            let again = info.redefined.iter().filter_map(|r| r.init.as_ref());
            again.for_each(|e| crate::visit_ref::exprs_in(e, f));
        }
        _ => {}
    }
    crate::visit_ref::def_exprs(cx, d, f);
}

/// Notes `e`, an operand of a comparison, and what gives its value as it is.
pub(super) fn operands(e: &Expr, compared: &mut FxHashSet<*const Expr>) {
    compared.insert(e);
    match &e.kind {
        E::ToDyn { expr, .. } => operands(expr, compared),
        E::Call {
            callee: Callee::Intrinsic(Intrinsic::Share),
            args,
        } => args.iter().for_each(|a| operands(a, compared)),
        E::Block(b) => b.value.iter().for_each(|v| operands(v, compared)),
        E::If { then, els, .. } => {
            operands(then, compared);
            operands(els, compared);
        }
        _ => {}
    }
}

/// Is `d` the hook that gives an `any`'s `constructor`?
fn reads_constructor(cx: &Ctx, d: DefId) -> bool {
    (cx.try_fn(d)).is_some_and(|f| f.name == velt_common::std_hook!(any_constructor))
}
