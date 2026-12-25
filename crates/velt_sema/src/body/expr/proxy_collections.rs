//! A method or `size` of a value typed `Map` or `Set` that may be a typed proxy (#6898): a `const p:
//! Map<string, number> = new Proxy(m, { get(t, k) { … } })`, or such a value passed to a function that
//! takes a `Map`. Its methods are std's own code, which reads the collection's private fields: on a
//! proxy those would go to the trap. JavaScript asks the trap for the method and calls what it gives,
//! as a call of an `any` does here, so in a program that makes proxies `p.get(k)` is
//!
//! ```text
//! IsTypedProxy(p) ? (p as any).get(k) as V | undefined : p.get(k)
//! ```
//!
//! with the arguments as the method's signature has them. Lowering has a constant for the test, and so
//! one branch, where no proxy can have the type.

use velt_common::Span;
use velt_syntax::ast;

use crate::body::places::is_place;
use crate::body::{FnCx, LocalKind};
use crate::hir::{self, ExprKind as H, Intrinsic, UseMode};

impl FnCx<'_, '_> {
    /// `recv.name(args)`, or with `getter` the read `recv.name`, of a `Map` or a `Set` that may be a
    /// proxy (module docs); `Err(recv)` for any other receiver.
    pub(super) fn proxied_collection_call(
        &mut self,
        recv: hir::Expr,
        prop: &ast::Ident,
        call: &dyn Fn(&mut Self, hir::Expr) -> hir::Expr,
        (args, getter): (&[ast::Expr], bool),
        span: Span,
    ) -> Result<hir::Expr, hir::Expr> {
        // (A method only std can name is a loop's own walk.)
        if std::mem::take(&mut self.plain_collection_call)
            || prop.name.starts_with('\u{FFFF}')
            || self.cx.scopes[self.module].is_std
            || !self.is_collection(recv.ty)
            || !self.may_be_typed_proxy(recv.ty)
        {
            return Err(recv);
        }
        if self.any_ty().is_none() {
            return Err(recv);
        }
        let mut stmts = vec![];
        let recv = match is_place(&recv) {
            true => recv,
            false => self.receiver_temp(recv, &mut stmts),
        };
        self.plain_collection_call = true;
        let plain = call(self, recv.clone());
        // Not a plain call of the method (an error, a form of its own): as it is.
        let Some(given) = given_args(&plain, args.len()) else {
            return Ok(self.with_temps_value(stmts, plain));
        };
        let b = self.cx.ty.bool_;
        let test = self.intrinsic(Intrinsic::IsTypedProxy, vec![recv.clone()], b, span);
        let through = self.collection_through_any(recv, (prop, getter), given, plain.ty, span);
        let ty = plain.ty;
        let kind = H::If {
            cond: Box::new(test),
            then: Box::new(through),
            els: Box::new(plain),
        };
        let pick = self.mk(kind, ty, span);
        Ok(self.with_temps_value(stmts, pick))
    }

    /// Is `t` std's `Map` or `Set`, or a class that extends one?
    fn is_collection(&mut self, t: hir::TyId) -> bool {
        self.is_prelude_map(t) || self.is_std_set(t)
    }

    /// `recv` in a variable of its own, read by borrow.
    fn receiver_temp(&mut self, recv: hir::Expr, stmts: &mut Vec<hir::Stmt>) -> hir::Expr {
        let (ty, span) = (recv.ty, recv.span);
        let local = self.new_local("<receiver>", ty, false, span, LocalKind::Temp);
        let kind = hir::StmtKind::Let {
            local,
            init: Some(recv),
        };
        stmts.push(hir::Stmt { kind, span });
        self.mk(H::Local(local, UseMode::Borrow), ty, span)
    }

    /// `(recv as any).name(given) as ty`, or the read of the getter `name`.
    fn collection_through_any(
        &mut self,
        recv: hir::Expr,
        (prop, getter): (&ast::Ident, bool),
        given: Vec<hir::Expr>,
        ty: hir::TyId,
        span: Span,
    ) -> hir::Expr {
        let any = self.any_ty().expect("ICE: a proxy without `any`");
        let text = format!("{}.{}", self.callee_text(&recv), prop.name);
        let mut all = vec![
            self.boxed_any(recv, any),
            self.key_lit(&prop.name, prop.span),
        ];
        self.note_dyn_members();
        let read = if getter {
            self.any_op(Intrinsic::AnyGet, all, any, span)
        } else {
            all.push(self.key_lit(&text, span));
            for a in given {
                all.push(self.boxed_any(a, any));
            }
            self.note_any_call();
            self.any_call_op(Intrinsic::AnyCall, all, any, span)
        };
        if ty == self.cx.ty.unit {
            let kind = hir::StmtKind::Expr(read);
            let block = hir::Block {
                stmts: vec![hir::Stmt { kind, span }],
                value: None,
                span,
            };
            return self.mk(H::Block(block), ty, span);
        }
        self.coerce(read, ty)
    }

    fn boxed_any(&mut self, h: hir::Expr, any: hir::TyId) -> hir::Expr {
        let h = self.share_if_place(h);
        // Only a proxy is converted, so also where the type holds a lock (`FnCx::typed_proxy_branch`).
        let outer = std::mem::replace(&mut self.typed_proxy_branch, true);
        let boxed = self.box_dynamic(h, any);
        self.typed_proxy_branch = outer;
        match boxed {
            Ok(h) | Err(h) => h,
        }
    }
}

/// The `n` arguments after the receiver in the method call `h`, whose result may be written as the
/// receiver's (`set`, `add`).
fn given_args(h: &hir::Expr, n: usize) -> Option<Vec<hir::Expr>> {
    match &h.kind {
        H::Call { args, .. } => (args.len() == n + 1).then(|| args[1..].to_vec()),
        H::Downcast(x) => given_args(x, n),
        H::Block(b) => match (&b.stmts[..], &b.value) {
            ([s], _) => match &s.kind {
                hir::StmtKind::Expr(x) => given_args(x, n),
                _ => None,
            },
            ([], Some(v)) => given_args(v, n),
            _ => None,
        },
        _ => None,
    }
}
