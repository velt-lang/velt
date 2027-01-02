//! An array pattern taking apart a conditional whose branches are array literals (`const [lo, hi]
//! = a < b ? [a, b] : [b, a]`, #5569): nothing else sees the array, so the checked literals become
//! tuples, whose elements are taken apart without a block to allocate and free. Each element
//! keeps the array's element type, so the program is checked as if this were not here.
//! So does one literal of literals of one type (`let [x, y] = [0, 0]`), which has their type already;
//! `literal_patterns` takes any other apart before it is checked.
//!
//! Only literals of one length, at least as long as the pattern, and a pattern without a rest.

use velt_syntax::ast::{Pattern, PatternKind as P};

use super::FnCx;
use crate::hir::{Expr, ExprKind as H, TyId, TyKind};

/// The length of the array literals the branches of `h` are, when they have one.
fn literals_len(h: &Expr) -> Option<usize> {
    match &h.kind {
        H::If { then, els, .. } => {
            let n = literals_len(then)?;
            (literals_len(els)? == n).then_some(n)
        }
        H::Block(b) => literals_len(b.value.as_deref()?),
        H::ArrayLit(elems) => Some(elems.len()),
        _ => None,
    }
}

/// `h` with the literals its branches are as tuples of type `ty`.
fn as_tuples(h: Expr, ty: TyId) -> Expr {
    let kind = match h.kind {
        H::If { cond, then, els } => H::If {
            cond,
            then: Box::new(as_tuples(*then, ty)),
            els: Box::new(as_tuples(*els, ty)),
        },
        H::Block(mut b) => {
            b.value = b.value.map(|v| Box::new(as_tuples(*v, ty)));
            H::Block(b)
        }
        H::ArrayLit(elems) => H::Tuple(elems),
        kind => kind,
    };
    Expr { kind, ty, ..h }
}

impl FnCx<'_, '_> {
    /// `init`, taken apart by `pattern`, as a tuple where it is an array literal or a conditional of some
    /// (module docs); any other as it is.
    pub(in crate::body) fn branches_as_tuple(&mut self, init: Expr, pattern: &Pattern) -> Expr {
        let P::Array { elems, rest: None } = &pattern.kind else {
            return init;
        };
        let (H::If { .. } | H::ArrayLit(_), Some(elem)) =
            (&init.kind, self.cx.ty.array_elem(init.ty))
        else {
            return init;
        };
        match literals_len(&init) {
            Some(n) if n > 0 && n >= elems.len() => {
                let ty = self.cx.ty.intern(TyKind::Tuple(vec![elem; n]));
                as_tuples(init, ty)
            }
            _ => init,
        }
    }
}
