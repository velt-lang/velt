//! `throw e` of a `catch` variable whose type holds a `TypeError` for the errors of Velt's own
//! checks alone (`FnFrame::fault_catch`; catch_any.rs):
//!
//! ```ts
//! try { return z.q; } catch (e) { log(e); throw e; }   // `z` is an `any`, and `null`
//! ```
//!
//! Such an error is in no function's error type where the check raises it, and so it is where it
//! is thrown again: the `throw` adds the variable's other errors to what the function throws, and
//! lowering hands the `TypeError` on as the check does, to an enclosing `catch` that takes it, or
//! else to Node's `Uncaught TypeError: …` report (velt_vir `throw_fault`).

use velt_common::Span;
use velt_syntax::ast;

use crate::body::FnCx;
use crate::hir::{self, ExprKind as H, TyId, TyKind};

/// Is there a `throw` in `blk`, in a function in it too?
pub(super) fn throws(blk: &ast::Block) -> bool {
    struct Throws(bool);
    impl<'a> velt_syntax::visit::Visit<'a> for Throws {
        fn stmt(&mut self, s: &'a ast::Stmt) {
            self.0 |= matches!(s.kind, ast::StmtKind::Throw(_));
        }
    }
    let mut t = Throws(false);
    velt_syntax::visit::walk_block(blk, &mut t);
    t.0
}

impl FnCx<'_, '_> {
    fn type_error_ty(&mut self) -> Option<TyId> {
        let d = self.cx.prelude_adt("TypeError")?;
        Some(self.cx.ty.intern(TyKind::Adt(d, vec![])))
    }

    /// What `throw e` at `at` of an `e` of type `t` adds to what the function throws (module docs).
    pub(super) fn beyond_faults(&mut self, e: &ast::Expr, t: TyId, at: Span) -> Option<TyId> {
        let ast::ExprKind::Ident(n) = &super::assign_paths::strip_parens(e).kind else {
            return Some(t);
        };
        if self.f.fault_catch.is_empty() || matches!(self.cx.ty.kind(t), TyKind::Option(..)) {
            return Some(t);
        }
        let l = self.lookup_local(&n.name, n.span);
        if !l.is_some_and(|l| self.f.fault_catch.contains(&l)) {
            return Some(t);
        }
        // A `try` around it, in the `catch` too, has a check that failed.
        self.note_cast_fault();
        self.rethrow_spans.insert(at);
        if let Some(&t) = self.rethrow_types.get(&at) {
            return Some(t).filter(|t| *t != self.cx.ty.never);
        }
        let te = self.type_error_ty();
        let mut errors = self.cx.error_members(t);
        errors.retain(|m| Some(*m) != te);
        self.cx.error_union(&errors)
    }

    /// Is `h`, the operand of a `throw`, nothing but the `TypeError` of a check?
    pub(super) fn rethrows_fault(&self, h: &hir::Expr) -> bool {
        if self.f.fault_throws.contains(&h.span) {
            return true;
        }
        let value = match &h.kind {
            H::Call {
                callee: hir::Callee::Intrinsic(hir::Intrinsic::Share),
                args,
            } if args.len() == 1 => &args[0],
            _ => h,
        };
        let te = self.cx.prelude_adt("TypeError");
        matches!(value.kind, H::Local(l, _) if self.f.fault_catch.contains(&l))
            && matches!(self.cx.ty.kind(h.ty), TyKind::Adt(d, _) if Some(*d) == te)
    }
}
