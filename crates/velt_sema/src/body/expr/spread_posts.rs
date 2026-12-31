//! The fields of a spread's literal set after it is built (`{ ...a, ...b }`): from their sources
//! in order, an optional source field only when it is present.

use velt_common::Span;

use super::spread::Value;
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
                cond: Box::new(cond),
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
        // The fields set after the literal follow it.
        let after = lets
            .iter()
            .rev()
            .take_while(|s| !matches!(s.kind, S::Let { .. }));
        let mut quiet = after.clone().all(quiet_stmt);
        let made = lets.iter_mut().rev().filter_map(|s| match &mut s.kind {
            S::Let { init, .. } => init.as_mut(),
            _ => None,
        });
        let literal = std::iter::once(&mut *lit)
            .chain(made)
            .find_map(|e| match &mut e.kind {
                H::AdtLit { spread, fields, .. } if e.span == span => Some((spread, fields)),
                _ => None,
            });
        let Some((spread, fields)) = literal else {
            return;
        };
        quiet &= fields.iter().all(self::quiet);
        let n = fields.len();
        let spread = spread.get_or_insert_default();
        let claimed = match spread.finished_later && !kept.is_empty() {
            true => Some(crate::key_order::claimable(&kept, n as u32)),
            false => None,
        };
        (spread.sources, spread.kept, spread.quiet) = (of_plan, hir::spread_lit::Plan(kept), quiet);
        if let (Some(claimed), H::Local(l, _)) = (claimed, &lit.kind) {
            let set = self.spread_claims(*l, lit.ty, claimed, span);
            lets.push(set);
        }
    }

    /// `SpreadClaims(l, claimed...)`, after the fields set after the spread literal in `l`.
    pub(super) fn spread_claims(
        &mut self,
        l: hir::LocalId,
        ty: TyId,
        claimed: Vec<u32>,
        span: Span,
    ) -> hir::Stmt {
        let (unit, int) = (self.cx.ty.unit, self.cx.ty.i32);
        let mut args = vec![self.mk(H::Local(l, UseMode::BorrowMut), ty, span)];
        for i in claimed {
            args.push(self.mk(
                H::Lit(hir::Lit::Int(velt_common::U128::new(i.into()))),
                int,
                span,
            ));
        }
        let set = self.intrinsic(Intrinsic::SpreadClaims, args, unit, span);
        hir::Stmt {
            kind: S::Expr(set),
            span,
        }
    }
}

/// The parts of a field's spread value, earliest first (an `Over` unfolds into what it is
/// over, then itself).
fn chain(v: Value) -> Vec<Value> {
    match v {
        Value::Over(h, src, prev) => {
            let mut out = chain(*prev);
            out.push(Value::Read(h, src));
            out
        }
        v => vec![v],
    }
}

/// Is `s`, which sets a field after a spread literal, without code of the program?
fn quiet_stmt(s: &hir::Stmt) -> bool {
    match &s.kind {
        S::Expr(e) => match &e.kind {
            H::Assign { value, .. } => quiet(value),
            _ => false,
        },
        S::If {
            cond, then, els, ..
        } => {
            let block = |b: &hir::Block| b.value.is_none() && b.stmts.iter().all(quiet_stmt);
            quiet(cond) && els.is_none() && block(then)
        }
        _ => false,
    }
}

/// Does `e` read variables, fields, elements and literals alone, so that evaluating it runs no code of the
/// program?
fn quiet(e: &hir::Expr) -> bool {
    match &e.kind {
        H::Lit(_) | H::Local(..) => true,
        H::Field { base, .. } => quiet(base),
        H::UnwrapSome(x, _) | H::WrapSome(x) | H::Upcast(x) => quiet(x),
        H::Index { base, index, .. } => quiet(base) && quiet(index),
        H::Unary { expr, .. } => quiet(expr),
        H::Binary { lhs, rhs, .. } => quiet(lhs) && quiet(rhs),
        H::Match { scrutinee, arms } => {
            quiet(scrutinee)
                && (arms.iter()).all(|a| quiet(&a.body) && a.guard.as_deref().is_none_or(quiet))
        }
        H::If { cond, then, els } => quiet(cond) && quiet(then) && quiet(els),
        H::Logical { lhs, rhs, .. } => quiet(lhs) && quiet(rhs),
        H::Call {
            callee: hir::Callee::Intrinsic(i),
            args,
        } => {
            matches!(
                i,
                Intrinsic::Share | Intrinsic::FieldAbsent | Intrinsic::FieldPresent
            ) && args.iter().all(quiet)
        }
        _ => false,
    }
}
