//! The parameters of implementing and overriding methods that take more than the interface's or
//! base class's methods do (#5885), as TypeScript allows: `m(x: number | string)` for
//! `m(x: number)`, `m(x: Animal)` for `m(x: Dog)`, `m(x: unknown)` for anything. Collection makes
//! the entry (`collect::short_overrides`), a method with the interface's parameters that calls the
//! implementing one; the arguments convert here, once bodies are checked, as a call's do.

use super::converted_results::in_entry;
use crate::body::FnCx;
use crate::ctx::Ctx;
use crate::hir::{self, Callee, ExprKind as H, StmtKind as S, TyId};

/// An entry whose arguments convert to the parameters `to` of the method it calls, and the error
/// if they don't.
#[derive(Clone)]
pub(crate) struct WiderParams {
    pub entry: hir::DefId,
    pub to: Vec<TyId>,
    pub unless: velt_common::Diagnostic,
}

/// Converts the arguments of the entries that wait for it (`Ctx::converted_params`), or reports
/// the signature that doesn't fit.
pub(crate) fn build(cx: &mut Ctx) {
    for w in std::mem::take(&mut cx.converted_params) {
        let before = cx.diags.len();
        let converts = in_entry(cx, w.entry, |g, stmts| convert(g, stmts, &w.to));
        if !converts || cx.diags[before..].iter().any(|d| d.is_error()) {
            cx.diags.truncate(before);
            // Both the parameters and the result may be waiting: one error.
            let at = |d: &velt_common::Diagnostic| d.labels.first().map(|l| l.span);
            cx.converted_results
                .retain(|r| at(&r.unless) != at(&w.unless));
            cx.error(w.unless);
        }
    }
}

/// Converts the arguments of the call that `stmts` ends in; false when one doesn't convert.
fn convert(g: &mut FnCx, stmts: &mut [hir::Stmt], to: &[TyId]) -> bool {
    let Some(S::Return(Some(call)) | S::Expr(call)) = stmts.last_mut().map(|s| &mut s.kind) else {
        panic!("ICE: a synthesized method ends in its call");
    };
    let H::Call {
        callee: Callee::Def(..) | Callee::Virtual { .. },
        args,
    } = &mut call.kind
    else {
        panic!("ICE: a synthesized method calls a method");
    };
    // The receiver goes first.
    args[1..].iter_mut().zip(to).all(|(arg, &to)| {
        if g.cx.same_ty(arg.ty, to) {
            return true;
        }
        let from = g.error_expr(arg.span);
        let from = std::mem::replace(arg, from);
        let iterated = g.cx.iterable_elem(to).is_some();
        if iterated && g.readonly_copy_elem(&from, to).is_some() {
            *arg = g.readonly_array_arg(from, to);
            return true;
        }
        // As an argument for an `object` parameter (`FnCx::object_arg_coerce`).
        let object = g.cx.dynamic(to) == Some(crate::any::Dynamic::Object);
        let from = match object && g.cx.dynamic(from.ty).is_none() {
            true => g.share_place(from),
            false => from,
        };
        match g.try_coerce(from, to) {
            Ok(v) => {
                *arg = v;
                true
            }
            Err(_) => false,
        }
    })
}
