//! Sorting arrays of `any` values by a comparator that returns a dynamic value
//! ([`FnCx::dynamic_sort_name`]), and the receiver of a member access that is a call handing
//! back its receiver: `xs.sort().join(",")`, `s.add(1).add(2)` ([`FnCx::in_place_receiver`]).
//! `sort`, `reverse`, `fill` and `copyWithin` return the array as in JavaScript (#3760): they
//! return `this`, so a call hands back its receiver (`crate::hand_back`) and a chain borrows it
//! again.

use velt_syntax::ast;

use crate::body::FnCx;
use crate::hir::{self, ExprKind as H, TyKind};

/// The receiver of a member access, with the statements that must run before it.
pub(super) struct Receiver {
    pub before: Vec<hir::Stmt>,
    pub recv: hir::Expr,
}

impl FnCx<'_, '_> {
    /// The method `sort(cmp)` or `toSorted(cmp)` of an array of `any` values of type `recv` calls when
    /// the comparator returns a dynamic value, which Node converts to a number (`true` is 1, `"-1"`
    /// is -1, `NaN` is 0; #2577; std/prelude/sort.velt). Every other one calls the sort it names: the
    /// array is as it was when a comparator throws (std/lang/sort/stable.velt).
    pub(super) fn dynamic_sort_name(
        &mut self,
        recv: hir::TyId,
        prop: &ast::Ident,
        args: &[ast::Expr],
    ) -> Option<ast::Ident> {
        let ([cmp], "sort" | "toSorted") = (args, prop.name.as_str()) else {
            return None;
        };
        let elem = self.cx.ty.array_elem(recv)?;
        let any = self.cx.dynamic(elem) == Some(crate::any::Dynamic::Any);
        (any && self.returns_dynamic(cmp)).then(|| ast::Ident {
            name: format!("{}AnyResult", prop.name),
            span: prop.span,
        })
    }

    /// Does comparator `cmp` return an `any` or `unknown`: an arrow or a function declared so, or a
    /// variable holding a function that does, or an `any` itself (called through `any`)? An arrow
    /// whose result is an `any` without saying so, or a member (`o.cmp`), is not seen yet: it
    /// sorts as before, and a result that is not a number stops it.
    fn returns_dynamic(&mut self, cmp: &ast::Expr) -> bool {
        let dynamic = |t: &ast::TypeExpr| match &t.kind {
            ast::TypeExprKind::Named { path, args } => {
                args.is_empty()
                    && matches!(path.as_slice(), [p] if p.name == "any" || p.name == "unknown")
            }
            _ => false,
        };
        match &super::method_value::strip_parens(cmp).kind {
            ast::ExprKind::Arrow { ret: Some(r), .. } => dynamic(r),
            ast::ExprKind::Ident(id) => {
                let Some(l) = self.lookup_local(&id.name, id.span) else {
                    // A function declared to return one (`function cmp(a: any, b: any): any`).
                    return match self.lookup_item(&id.name, id.span) {
                        Some(crate::ctx::Item::Def(d))
                            if matches!(
                                self.cx.info[d.0 as usize],
                                crate::defs::DefInfo::Fn(_)
                            ) =>
                        {
                            let ret = self.cx.fn_info(d).ret;
                            self.cx.dynamic(ret).is_some()
                        }
                        _ => false,
                    };
                };
                let t = self.local_ty(l);
                match self.cx.ty.kind(t).clone() {
                    TyKind::FnPtr { ret, .. } => self.cx.dynamic(ret).is_some(),
                    _ => self.cx.dynamic(t).is_some(),
                }
            }
            _ => false,
        }
    }

    /// `recv`, checked from `object`, as the receiver of a member access: a call that hands back
    /// its receiver (`s.add(1).add(2)`, `xs.sort().join()`, `hand_back`) runs first and the
    /// receiver it hands back is borrowed.
    pub(super) fn in_place_receiver(&mut self, _object: &ast::Expr, recv: hir::Expr) -> Receiver {
        match self.split_hand_back(recv) {
            Ok((before, recv)) => Receiver { before, recv },
            Err(recv) => Receiver {
                before: vec![],
                recv,
            },
        }
    }

    /// `access`, run after `before` (a block expression when there are statements).
    pub(super) fn after_receiver(
        &mut self,
        before: Vec<hir::Stmt>,
        access: hir::Expr,
    ) -> hir::Expr {
        if before.is_empty() {
            return access;
        }
        let (ty, span) = (access.ty, access.span);
        let block = hir::Block {
            stmts: before,
            value: Some(Box::new(access)),
            span,
        };
        self.mk(H::Block(block), ty, span)
    }
}
