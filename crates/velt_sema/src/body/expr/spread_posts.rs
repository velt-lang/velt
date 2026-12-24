//! The fields of a spread's literal set after it is built (`{ ...a, ...b }`): from their sources
//! in order, an optional source field only when it is present.

use velt_common::Span;

use super::spread::{chain, Value};
use crate::body::{FnCx, LocalKind};
use crate::hir::{self, ExprKind as H, Intrinsic, StmtKind as S, TyId, TyKind, UseMode};

impl FnCx<'_, '_> {
    /// `lit`, with the fields in `posts` set afterwards from their sources in order: an explicit
    /// property or a field every source has always, an optional source field only when it is
    /// present (a presence flag, or not `null`). The literal goes to a temporary in `lets`.
    pub(super) fn apply_posts(
        &mut self,
        mut lit: hir::Expr,
        posts: Vec<(u32, Value)>,
        span: Span,
        lets: &mut Vec<hir::Stmt>,
    ) -> hir::Expr {
        if posts.is_empty() {
            return lit;
        }
        let ty = lit.ty;
        let field_tys: Vec<TyId> = match self.cx.ty.kind(ty).clone() {
            TyKind::Adt(d, args) => {
                let tys: Vec<TyId> = self
                    .cx
                    .adt(d)
                    .map(|a| a.fields.iter().map(|f| f.ty).collect())
                    .unwrap_or_default();
                tys.into_iter().map(|t| self.cx.subst(t, &args)).collect()
            }
            _ => return lit,
        };
        if let H::AdtLit { spread, .. } = &mut lit.kind {
            spread.get_or_insert_default().finished_later = true;
        }
        // Its writes keep the key order its plan gives (`key_order::SPREAD_RESULT`).
        let name = crate::key_order::SPREAD_RESULT;
        let l = self.new_local(name, ty, true, span, LocalKind::Temp);
        lets.push(hir::Stmt {
            kind: S::Let {
                local: l,
                init: Some(lit),
            },
            span,
        });
        for (i, v) in posts {
            let fty = field_tys[i as usize];
            for part in chain(v) {
                let stmt = self.post_assign(l, ty, i, fty, part, span);
                lets.push(stmt);
            }
        }
        self.mk(H::Local(l, UseMode::Move), ty, span)
    }

    /// `tmp.f = value` for one part of a field's spread chain, guarded when the part may be
    /// absent.
    fn post_assign(
        &mut self,
        l: hir::LocalId,
        ty: TyId,
        index: u32,
        fty: TyId,
        part: Value,
        span: Span,
    ) -> hir::Stmt {
        let (value, guard) = match part {
            Value::Prop(k, value) => (self.prop_value(&k, value, Some(fty), true), None),
            Value::Held(.., h) => (self.coerce(h, fty), None),
            Value::Read(h, src) | Value::Over(h, src, _) => {
                let guard = self.source_guard(&src, span);
                (self.coerce(h, fty), guard)
            }
        };
        let base = self.mk(H::Local(l, UseMode::Borrow), ty, span);
        let place = H::Field {
            base: Box::new(base),
            index,
            mode: UseMode::Borrow,
        };
        let place = self.mk(place, fty, span);
        let unit = self.cx.ty.unit;
        let assign = H::Assign {
            place: Box::new(place),
            value: Box::new(value),
        };
        let assign = self.mk(assign, unit, span);
        let Some(cond) = guard else {
            return hir::Stmt {
                kind: S::Expr(assign),
                span,
            };
        };
        let then = hir::Block {
            stmts: vec![hir::Stmt {
                kind: S::Expr(assign),
                span,
            }],
            value: None,
            span,
        };
        hir::Stmt {
            kind: S::If {
                cond,
                then,
                els: None,
            },
            span,
        }
    }

    /// Gives the spread literal `lit` (or the one in the last of `lets`, when fields are set after
    /// it) the variables its plan reads (`SpreadLit::sources`) and the parts of one whose sources
    /// keep keys (`SpreadLit::kept`). Such a key may be the value of a field, over those set after
    /// the literal: `Intrinsic::SpreadClaims` sets it after them.
    pub(super) fn set_sources(
        &mut self,
        lit: &mut hir::Expr,
        lets: &mut Vec<hir::Stmt>,
        (of_plan, kept): (Vec<hir::LocalId>, Vec<u32>),
    ) {
        if of_plan.is_empty() {
            return;
        }
        let span = lit.span;
        let made = lets.iter_mut().rev().filter_map(|s| match &mut s.kind {
            S::Let { init, .. } => init.as_mut(),
            _ => None,
        });
        let literal = std::iter::once(&mut *lit)
            .chain(made)
            .find_map(|e| match &mut e.kind {
                H::AdtLit { spread, fields, .. } if e.span == span => Some((spread, fields.len())),
                _ => None,
            });
        let Some((spread, n)) = literal else {
            return;
        };
        let spread = spread.get_or_insert_default();
        let claimed = match spread.finished_later {
            true => crate::key_order::claimable(&kept, n as u32),
            false => vec![],
        };
        (spread.sources, spread.kept) = (of_plan, kept);
        let H::Local(l, _) = lit.kind else {
            return;
        };
        if claimed.is_empty() {
            return;
        }
        let (unit, int) = (self.cx.ty.unit, self.cx.ty.i32);
        let mut args = vec![self.mk(H::Local(l, UseMode::BorrowMut), lit.ty, span)];
        for i in claimed {
            args.push(self.mk(H::Lit(hir::Lit::Int(i.into())), int, span));
        }
        let set = self.intrinsic(Intrinsic::SpreadClaims, args, unit, span);
        lets.push(hir::Stmt {
            kind: S::Expr(set),
            span,
        });
    }
}
