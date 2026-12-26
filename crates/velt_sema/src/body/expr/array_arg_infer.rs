//! Type arguments inferred from the functions in an array literal, as TypeScript infers them:
//! `run(() => 1, () => 2)` for `run<T>(...bs: (() => T | null)[])`, whose rest arguments are one
//! array literal, gives `T = number`. Each function offers its candidates as a function argument
//! of its own does; the literal is then checked with them known, so that each function is
//! converted to the element's type. Without them the literal is typed by the functions alone,
//! and an array is not converted to one of another element type (#5997).

use velt_syntax::ast;

use super::args::as_arrow;
use super::error_slots::union_member_only;
use crate::body::FnCx;
use crate::hir::{TyId, TyKind};

impl FnCx<'_, '_> {
    /// Candidates for `slots` from the functions in array literal `arg` where `pat` (an array of
    /// functions over the call's type parameters, or one or nothing) is expected. Returns those of
    /// a union's member that every function does without (`T` of `() => T | string` where all give
    /// a `string`): nothing says what they are, and the literal is checked with `never` for them.
    pub(super) fn infer_from_elements(
        &mut self,
        arg: &ast::Expr,
        pat: TyId,
        slots: &mut [Option<TyId>],
    ) -> Vec<usize> {
        let ast::ExprKind::Array(elems) = &super::method_value::strip_parens(arg).kind else {
            return vec![];
        };
        let core = self.cx.ty.opt_payload(pat).unwrap_or(pat);
        let TyKind::Array(elem) = *self.cx.ty.kind(core) else {
            return vec![];
        };
        let want = self.cx.ty.opt_payload(elem).unwrap_or(elem);
        let TyKind::FnPtr {
            params, ret, rest, ..
        } = self.cx.ty.kind(want).clone()
        else {
            return vec![];
        };
        // `() => T` is typed by the functions as it is: the literal says what `T` is.
        if matches!(self.cx.ty.kind(ret), TyKind::Param(_)) && params.is_empty() {
            return vec![];
        }
        let mut all = !elems.is_empty();
        let given: Vec<bool> = slots.iter().map(Option::is_some).collect();
        for e in elems {
            // `E` of `(() => Promise<T, E>)[]` is what any of the functions rejects with.
            let errors = self.open_error_slots(want, slots, &given);
            if slots.iter().all(Option::is_some) {
                return vec![];
            }
            let have = match as_arrow(e) {
                Some(arrow) => self.arrow_beside(arrow, (&params, ret, rest), slots),
                None if matches!(e.kind, ast::ExprKind::Ident(_)) => self.remembered_type(e),
                None => None,
            };
            all &= match have {
                Some(have) => self.cx.match_ty(want, have, slots),
                // `null` beside the functions, or a function that gives nothing but `null`, which
                // has no type of its own.
                None => says_nothing(e),
            };
            self.join_error_slots(errors, slots);
        }
        let absent = |cx: &mut Self, k: usize| {
            slots[k].is_none() && union_member_only(cx.cx, ret, k as u32) == Some(true)
        };
        (0..slots.len())
            .filter(|&k| all && absent(self, k))
            .collect()
    }

    /// The type arrow `e` has where a function of `params` is expected, whatever it returns, when
    /// the types of the parameters it leaves unwritten are known. Only a `ret` that is a tuple
    /// types what it returns: an array literal is one by its context (`open_tuple_in`).
    fn arrow_beside(
        &mut self,
        e: &ast::Expr,
        (params, ret, rest): (&[TyId], TyId, bool),
        slots: &[Option<TyId>],
    ) -> Option<TyId> {
        let ast::ExprKind::Arrow { params: own, .. } = &e.kind else {
            return None;
        };
        let unknown = self.cx.ty.error;
        let shape = self.cx.subst_known(ret, slots);
        let ret = match self.open_tuple_in(shape, 0) {
            true => shape,
            false => unknown,
        };
        if ret == unknown && own.iter().all(|p| p.ty.is_some()) {
            return self.remembered_type(e);
        }
        let params: Vec<TyId> = (params.iter())
            .map(|t| self.cx.subst_known(*t, slots))
            .collect();
        if params.iter().any(|t| self.cx.ty.has_error(*t)) {
            return None;
        }
        let expected = self.cx.ty.intern(TyKind::FnPtr {
            params,
            ret,
            throws: unknown,
            rest,
        });
        self.remembered_trial(e, expected, |lw| lw.closure(e, Some(expected), false).ty)
    }
}

/// Is `e` a `null` or `undefined`, or an arrow whose body is one?
fn says_nothing(e: &ast::Expr) -> bool {
    match as_arrow(e).map(|a| &a.kind) {
        Some(ast::ExprKind::Arrow {
            body: ast::ArrowBody::Expr(x),
            ..
        }) => says_nothing(x),
        _ => crate::body::narrow::nothing_word(e).is_some(),
    }
}

/// Is `e` an array literal with an arrow among its elements?
pub(super) fn lists_arrows(e: &ast::Expr) -> bool {
    match &super::method_value::strip_parens(e).kind {
        ast::ExprKind::Array(elems) => elems.iter().any(|e| as_arrow(e).is_some()),
        _ => false,
    }
}
