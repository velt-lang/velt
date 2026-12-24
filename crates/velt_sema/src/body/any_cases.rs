//! The two cases of an `x || a` (`x: T`, `a: any`; any_branches.rs) told apart: a test that an
//! `any` holds a `T`, and a `const` held as both, a `T | null` and the other value, so that its
//! uses, in a loop say, test what was decided once.

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::Span;

use super::any_branches::branches;
use super::expr::TAG_NUMBER;
use super::{FnCx, LocalKind};

use crate::hir::{
    self, AdtKind, Def, ExprKind as H, LocalId, StmtKind as S, TyId, TyKind, UseMode,
};

impl FnCx<'_, '_> {
    /// The test that the `any` in `l` holds a `t`, and it as a `t` (`l` is moved). `None`: there
    /// is no such test, or (a narrow number) the `t` may be another value than the `any`.
    fn typed_case(&mut self, l: LocalId, any: TyId, t: TyId) -> Option<(hir::Expr, hir::Expr)> {
        let span = self.f.locals[l.0 as usize].span;
        let tag = match self.cx.ty.kind(t) {
            TyKind::Bool => TAG_NUMBER - 1,
            TyKind::Float(_) if t == self.cx.ty.f64 => TAG_NUMBER,
            TyKind::Str => TAG_NUMBER + 1,
            TyKind::Int(_) | TyKind::Float(_) | TyKind::Array(_) => return None,
            TyKind::Adt(d, _) if self.cx.adt(*d).is_none_or(|a| a.kind != AdtKind::Class) => {
                return None
            }
            // `instanceof` says nothing of its type arguments: a `Box<any>` is no `Box<string>`.
            TyKind::Adt(d, args)
                if !args.is_empty()
                    && (self.cx.adt(*d)).is_some_and(|a| !self.cx.scopes[a.module].is_std) =>
            {
                return None
            }
            _ if self.cx.has_type_params(t) || self.cx.ty.array_elem(t).is_some() => return None,
            _ => {
                let x = self.mk(H::Local(l, UseMode::Borrow), any, span);
                let owned = self.mk(H::Local(l, UseMode::Move), any, span);
                return self.member_test_on(x, owned, t, span);
            }
        };
        let test = self.tag_test(l, any, hir::BinOp::Eq, tag, span);
        let owned = self.mk(H::Local(l, UseMode::Move), any, span);
        let held = self.intrinsic(hir::Intrinsic::AnyTo, vec![owned], t, span);
        Some((test, held))
    }

    /// The `any` place `v` in a new local.
    fn any_local(&mut self, v: hir::Expr) -> (LocalId, hir::Stmt) {
        let span = v.span;
        let mut init = self.share_if_place(v);
        init.ty = self.cx.ty.without_fallbacks(init.ty, false);
        let l = self.new_local("<any>", init.ty, false, span, LocalKind::Temp);
        let init = Some(init);
        let kind = hir::StmtKind::Let { local: l, init };
        (l, hir::Stmt { kind, span })
    }

    /// The value `h` of the variable `local` that is never assigned again (`let_of_any`): of an `x || a` it is first held as its cases, in
    /// `out`, and put together of them.
    pub(super) fn held_in_cases(
        &mut self,
        local: LocalId,
        h: hir::Expr,
        out: &mut Vec<hir::Stmt>,
    ) -> hir::Expr {
        let remembered = self.cx.ty.any_fallbacks.get(&h.ty).copied();
        let Some((any, t)) = remembered.filter(|_| !self.any_uses.off) else {
            return h;
        };
        let l = local.0 as usize;
        let own = self.f.locals[l].ty == h.ty
            && matches!(self.f.kinds[l], LocalKind::Const | LocalKind::Let);
        if !own || self.cx.ty.opt_payload(t).is_some() {
            return h;
        }
        let (ty, span) = (h.ty, h.span);
        let mut split = self.split_any(h.clone(), t, true);
        let mut values = vec![];
        branches(&mut split, &mut values);
        let typed = |v: &hir::Expr| matches!(&v.kind, H::ToDyn { expr, .. } if expr.ty == t);
        if !values.iter().any(|v| typed(v)) {
            return h;
        }
        let opt = self.cx.ty.option(t);
        let any_opt = self.cx.ty.option(any);
        let other = self.new_local("<other>", any_opt, true, span, LocalKind::Temp);
        for v in values {
            if typed(v) {
                let kind = std::mem::replace(&mut v.kind, H::Lit(hir::Lit::Null));
                if let H::ToDyn { expr, .. } = kind {
                    *v = self.present_value(*expr, opt, span);
                }
                continue;
            }
            let none = self.mk(H::Lit(hir::Lit::Null), opt, span);
            let mut value = std::mem::replace(v, none);
            value.ty = any;
            let value = self.share_if_place(value);
            let value = self.present_value(value, any_opt, span);
            let kind = H::Assign {
                place: Box::new(self.mk(H::Local(other, UseMode::Borrow), any_opt, span)),
                value: Box::new(value),
            };
            let kind = S::Expr(self.mk(kind, self.cx.ty.unit, span));
            let none = self.mk(H::Lit(hir::Lit::Null), opt, span);
            let block = hir::Block {
                stmts: vec![hir::Stmt { kind, span }],
                value: Some(Box::new(none)),
                span,
            };
            *v = self.mk(H::Block(block), opt, span);
        }
        self.retype(&mut split, opt);
        let unset = self.mk(H::Lit(hir::Lit::Null), any_opt, span);
        let case = self.new_local("<typed>", opt, false, span, LocalKind::Temp);
        for (local, init) in [(other, unset), (case, split)] {
            let init = Some(init);
            let kind = S::Let { local, init };
            out.push(hir::Stmt { kind, span });
        }
        self.f.typed_cases.insert(local, (case, other));
        self.whole(case, other, ty, span)
    }

    /// `case != null ? case : other`, as the `any` it is.
    fn whole(&mut self, case: LocalId, other: LocalId, ty: TyId, span: Span) -> hir::Expr {
        let opt = self.f.locals[case.0 as usize].ty;
        let any = self.cx.ty.without_fallbacks(ty, false);
        let any_opt = self.f.locals[other.0 as usize].ty;
        let other = self.mk(H::Local(other, UseMode::Borrow), any_opt, span);
        let other = self.unwrap_present(other, UseMode::Borrow, span);
        let other = self.share_if_place(other);
        let read = self.mk(H::Local(case, UseMode::Borrow), opt, span);
        let held = |cx: &mut Self, held: hir::Expr| {
            let held = match cx.cx.is_copy(held.ty) {
                true => held,
                false => cx.share_if_place(held),
            };
            cx.coerce(held, any)
        };
        let mut whole = self.present_match(read, held, other, span);
        whole.ty = ty;
        whole
    }

    /// `{ stmt; test ? then : els }`.
    fn block_of(
        &mut self,
        stmt: hir::Stmt,
        test: hir::Expr,
        then: hir::Expr,
        els: hir::Expr,
    ) -> hir::Expr {
        let (ty, span) = (els.ty, stmt.span);
        let kind = H::If {
            cond: Box::new(test),
            then: Box::new(then),
            els: Box::new(els),
        };
        let block = hir::Block {
            stmts: vec![stmt],
            value: Some(Box::new(self.mk(kind, ty, span))),
            span,
        };
        self.mk(H::Block(block), ty, span)
    }

    /// The `const` in `v`, put together of its cases.
    pub(super) fn split_const(&mut self, v: &hir::Expr) -> Option<hir::Expr> {
        let (case, other) = *self.f.typed_cases.get(&shared_local(v)?)?;
        Some(self.whole(case, other, v.ty, v.span))
    }

    /// `h` with each `any` its branches give in two: when it holds a `t`, that boxed, else itself.
    pub(super) fn split_any(&mut self, mut h: hir::Expr, t: TyId, calls: bool) -> hir::Expr {
        let mut values = vec![];
        branches(&mut h, &mut values);
        for v in values {
            if matches!(v.kind, H::ToDyn { .. }) || !self.is_any(v.ty) {
                continue;
            }
            if let Some(split) = self.split_const(v) {
                *v = split;
                continue;
            }
            let rare = |l: LocalId| self.any_uses.rare_results.contains(&l);
            if !calls && shared_local(v).is_some_and(rare) {
                continue;
            }
            let ty = v.ty;
            let (l, stmt) = self.any_local(v.clone());
            let any = self.f.locals[l.0 as usize].ty;
            let Some((test, held)) = self.typed_case(l, any, t) else {
                continue;
            };
            let held = self.coerce(held, any);
            let other = self.mk(H::Local(l, UseMode::Move), any, v.span);
            let mut split = self.block_of(stmt, test, held, other);
            split.ty = ty;
            *v = split;
        }
        h
    }

    /// Leaves out the `const`s of `body` every use of which reads its cases.
    pub(super) fn drop_unread_wholes(
        &self,
        cases: &FxHashMap<LocalId, (LocalId, LocalId)>,
        body: &mut hir::Block,
    ) {
        if cases.is_empty() {
            return;
        }
        let mut read = FxHashSet::default();
        crate::visit::exprs_mut(body, &mut |e| match e.kind {
            H::Local(l, _) => {
                read.insert(l);
            }
            H::Closure(d) => {
                if let Some(Def::Fn(f)) = &self.cx.defs[d.0 as usize] {
                    read.extend(f.captures.iter().map(|c| c.outer));
                }
            }
            _ => {}
        });
        crate::visit::block(body, &mut Unread { cases, read });
    }
}

/// The variable that `v` reads, or takes a share of.
pub(super) fn shared_local(v: &hir::Expr) -> Option<LocalId> {
    match &v.kind {
        H::Call {
            callee: hir::Callee::Intrinsic(hir::Intrinsic::Share),
            args,
            ..
        } => args.first().and_then(shared_local),
        H::Local(l, _) => Some(*l),
        _ => None,
    }
}

struct Unread<'a> {
    cases: &'a FxHashMap<LocalId, (LocalId, LocalId)>,
    read: FxHashSet<LocalId>,
}

impl crate::visit::VisitMut for Unread<'_> {
    fn stmt(&mut self, s: &mut hir::Stmt) {
        if let S::Let { local, init } = &mut s.kind {
            if self.cases.contains_key(local) && !self.read.contains(local) {
                *init = None;
            }
        }
    }
}
