//! Tests that read a field a constructor may leave unset (#4298) as `undefined` where it is:
//! `typeof x.f === tag` and `x.f ?? d` on a field read whose type holds a pointer (an array, a
//! tuple, an object type, a promise, a symbol). They test `fieldLeftUnset(x.f)` first, which
//! lowering makes `false` and nothing more for a field that is always set, and read the value
//! only where it is set.

use velt_common::Span;
use velt_syntax::ast;

use crate::body::places::{is_path, is_place, set_place_mode};
use crate::body::{FnCx, LocalKind, Want};
use crate::hir::{self, ExprKind as H, TyKind};

impl FnCx<'_, '_> {
    /// `fieldLeftUnset(s)`, where `s` reads a field (a place) whose type holds a pointer that a
    /// constructor letting `this` escape may leave null.
    pub(super) fn left_unset_test(&mut self, s: &hir::Expr, span: Span) -> Option<hir::Expr> {
        // A choice by a condition that reads nothing but such tests and variables (`x.f ?? x.f`,
        // at any depth, or a bound `?:`, `bind_cond`): unset where the branch it takes is.
        if let H::If { cond, then, els } = &s.kind {
            let (t, e) = match pure_test(cond) {
                true => (
                    self.left_unset_test(then, span),
                    self.left_unset_test(els, span),
                ),
                false => (None, None),
            };
            if t.is_none() && e.is_none() {
                return None;
            }
            let b = self.cx.ty.bool_;
            let no = |cx: &mut Self| cx.mk(H::Lit(hir::Lit::Bool(false)), b, span);
            let t = t.unwrap_or_else(|| no(self));
            let e = e.unwrap_or_else(|| no(self));
            let kind = H::If {
                cond: cond.clone(),
                then: Box::new(t),
                els: Box::new(e),
            };
            return Some(self.mk(kind, b, span));
        }
        // Only a path, which the test reads again without running code; a field of another value
        // has that value bound first (`bind_base`) or stops (`guard_untestable`).
        let b = self.cx.ty.bool_;
        (self.pointer_field(s) && is_path(s))
            .then(|| self.intrinsic(hir::Intrinsic::FieldLeftUnset, vec![s.clone()], b, span))
    }

    /// Is `s` a field read (a place) whose type holds a pointer that a constructor letting `this`
    /// escape may leave null?
    fn pointer_field(&self, s: &hir::Expr) -> bool {
        if !matches!(s.kind, H::Field { .. }) || !is_place(s) {
            return false;
        }
        match self.cx.ty.kind(s.ty) {
            TyKind::Array(_) | TyKind::Tuple(_) | TyKind::Promise(..) | TyKind::Symbol => true,
            TyKind::Adt(..) => self.cx.class_of(s.ty).is_none(),
            _ => false,
        }
    }

    /// `typeof s` of the checked operand `s` (type_tests.rs `typeof_value`). A field of an inline
    /// object or tuple type (`{ a: Sq }`), which a constructor may leave unset with a null pointer
    /// in it, is `"undefined"` where it is unset (`fieldLeftUnset`), its value read only where it
    /// is set.
    pub(super) fn unset_typeof(&mut self, mut s: hir::Expr, span: Span) -> hir::Expr {
        let inline = matches!(self.cx.ty.kind(s.ty), TyKind::Tuple(_))
            || (matches!(self.cx.ty.kind(s.ty), TyKind::Adt(..))
                && self.cx.class_of(s.ty).is_none());
        if !inline {
            return self.typeof_of(s, span);
        }
        let bound = self.bind_base(&mut s);
        let Some(unset) = self.left_unset_test(&s, span) else {
            let e = self.typeof_of(s, span);
            return self.bound(bound, e);
        };
        let str_ = self.cx.ty.str_;
        let undefined = self.str_lit("undefined", span);
        let rest = self.typeof_of(s, span);
        let kind = H::If {
            cond: Box::new(unset),
            then: Box::new(undefined),
            els: Box::new(rest),
        };
        let e = self.mk(kind, str_, span);
        self.bound(bound, e)
    }

    /// `typeof e === tag` (`negate`: `!==`). On an unset field (`left_unset_test`) the answer
    /// is the one for `undefined`, and the value is not read.
    pub(crate) fn typeof_test(
        &mut self,
        operand: &ast::Expr,
        tag: &str,
        negate: bool,
        span: Span,
    ) -> hir::Expr {
        if let Some(h) = self.global_typeof_test(operand, tag, negate, span) {
            return h;
        }
        if let Some(h) = self.typeof_element(operand, tag, negate, span) {
            return h;
        }
        self.asks_for_element(operand);
        self.typeof_present(operand, tag, negate, span)
    }

    /// `typeof_test` of a value that is there.
    pub(super) fn typeof_present(
        &mut self,
        operand: &ast::Expr,
        tag: &str,
        negate: bool,
        span: Span,
    ) -> hir::Expr {
        self.note_null_kept(operand);
        let null_is = |s: &mut Self| s.bool_lit((tag == "object") != negate, span);
        let test = |s: &mut Self, e: &ast::Expr| s.typeof_test(e, tag, negate, span);
        if let Some(h) = self.or_cast_null(operand, null_is, test) {
            return h;
        }
        // The value as it is, unless its type has a `null` alone, which can't be asked for
        // `undefined` (#930).
        let as_is = tag != "undefined"
            || self.may_be_past_end(operand)
            || (self.used_as_is(operand, |s| s.peek_ty(operand)))
                .and_then(|t| self.cx.ty.nothing_of(t))
                .is_some_and(|n| n.has_undefined());
        let s = match as_is {
            true => self.used_as_is(operand, |s| s.type_test_operand(operand)),
            false => self.with_payload(operand, |s| s.type_test_operand(operand)),
        };
        let s = self.param_as_any(s);
        let mut s = self.missing_option(s);
        let bound = self.bind_base(&mut s);
        let Some(unset) = self.left_unset_test(&s, span) else {
            // An array may be the `undefined` box of an unset field (maybe_undefined.rs).
            let held = s.clone();
            let e = self.typeof_test_of(s, tag, negate, span);
            let e = self.bool_if_undefined(&held, (tag == "undefined") != negate, e);
            return self.bound(bound, e);
        };
        let b = self.cx.ty.bool_;
        let then = self.mk(
            H::Lit(hir::Lit::Bool((tag == "undefined") != negate)),
            b,
            span,
        );
        let unset = self.or_undefined_test(unset, &s);
        let els = self.typeof_test_of(s, tag, negate, span);
        let kind = H::If {
            cond: Box::new(unset),
            then: Box::new(then),
            els: Box::new(els),
        };
        let e = self.mk(kind, b, span);
        self.bound(bound, e)
    }

    /// `s ?? d` on a field read `s` whose type has no `null` (never_null.rs): `d` where the field
    /// is unset, else `s`.
    pub(super) fn unset_nullish(&mut self, s: hir::Expr, d: hir::Expr, span: Span) -> hir::Expr {
        // An inner level that bound its condition (`(c() ? x.f : y) ?? x.f ?? d`) or a value
        // (`getH(x).f ?? y ?? d`): `?? d` goes inside, where the bound condition or value is.
        let s = match self.cond_block(s) {
            Ok((stmts, v)) => {
                let e = self.unset_nullish(v, d, span);
                return self.with_temps_value(stmts, e);
            }
            Err(s) => s,
        };
        let mut s = match self.base_match(s) {
            Ok((base, arm)) => {
                let body = self.unset_nullish(arm.body, d, span);
                return self.rebind(base, arm.pat, body, span);
            }
            Err(s) => s,
        };
        if let Some(b) = self.bind_base(&mut s) {
            let e = self.unset_nullish(s, d, span);
            return self.bound(Some(b), e);
        }
        let (stmts, s) = self.bind_cond(s, span);
        // `x.f ?? (c() ? x.f : y) ?? d`: a branch of a choice by a condition that runs nothing
        // holds a `?:` with a condition of its own, which a test can't see through without
        // running it again (or a field of a value that is not a path, `k ? getH(x).f : y`).
        // `?? d` goes into both branches, where only one runs, each binding its own condition or
        // value; `d` is copied, so only one that defines no function and assigns nothing
        // (`copyable`). Else such a field stops where it is unset (`guard_untestable`).
        if self.needs_push(&s) && copyable(&d) {
            let ty = s.ty;
            let H::If { cond, then, els } = s.kind else {
                unreachable!("ICE: needs_push on a choice")
            };
            let then = Box::new(self.unset_nullish(*then, d.clone(), span));
            let els = Box::new(self.unset_nullish(*els, d, span));
            let e = self.mk(H::If { cond, then, els }, ty, span);
            return self.with_temps_value(stmts, e);
        }
        let s = self.guard_untestable(s, false, span);
        let Some(unset) = self.left_unset_test(&s, span) else {
            // A copy of such an array field may be its `undefined` box (maybe_undefined.rs).
            let held = s.clone();
            let e = self.or_if_undefined(&held, |_| d, s);
            return self.with_temps_value(stmts, e);
        };
        let ty = s.ty;
        let unset = self.or_undefined_test(unset, &s);
        let kind = H::If {
            cond: Box::new(unset),
            then: Box::new(d),
            els: Box::new(s),
        };
        let e = self.mk(kind, ty, span);
        self.with_temps_value(stmts, e)
    }

    /// `s ?? rhs` on an object-type field, which may hold a nothing (never_null.rs
    /// `param_nullish`) and whose binding counts its parts before the test: where the field may
    /// be left unset, `rhs`, as Node gives. One that defines no function (`simple_default`) is
    /// checked again for that branch, `fieldLeftUnset(s) ? rhs : (s ?? rhs)`; else it is checked
    /// once (`unset_once_nullish`), or the field stops where it is unset.
    pub(super) fn unset_param_nullish(
        &mut self,
        s: hir::Expr,
        rhs: &ast::Expr,
        span: Span,
    ) -> hir::Expr {
        let s = match self.cond_block(s) {
            Ok((stmts, v)) => {
                let e = self.unset_param_nullish(v, rhs, span);
                return self.with_temps_value(stmts, e);
            }
            Err(s) => s,
        };
        let mut s = match self.base_match(s) {
            Ok((base, arm)) => {
                let body = self.unset_param_nullish(arm.body, rhs, span);
                return self.rebind(base, arm.pat, body, span);
            }
            Err(s) => s,
        };
        if let Some(b) = self.bind_base(&mut s) {
            let e = self.unset_param_nullish(s, rhs, span);
            return self.bound(Some(b), e);
        }
        let (stmts, s) = self.bind_cond(s, span);
        // As in `unset_nullish`: `rhs` checked again for each branch.
        if self.needs_push(&s) && simple_default(rhs) {
            let H::If { cond, then, els } = s.kind else {
                unreachable!("ICE: needs_push on a choice")
            };
            let then = self.unset_param_nullish(*then, rhs, span);
            let els = self.unset_param_nullish(*els, rhs, span);
            let ty = then.ty;
            let els = self.coerce(els, ty);
            let kind = H::If {
                cond,
                then: Box::new(then),
                els: Box::new(els),
            };
            let e = self.mk(kind, ty, span);
            return self.with_temps_value(stmts, e);
        }
        let s = self.guard_untestable(s, false, span);
        let Some(unset) = self.left_unset_test(&s, span) else {
            let e = self.param_nullish(s, rhs, span);
            return self.with_temps_value(stmts, e);
        };
        // On a path (`x.f`, `w.h.f`, a `?:` of paths), or with a default checked once only (one
        // that defines a function): the default checked once, the value read again for the test
        // (`unset_once_nullish`), whose value the next `??` of a chain needs no test for.
        if !simple_default(rhs) || rereadable(&s) {
            if let Some(e) = self.unset_once_nullish(s.clone(), rhs, span) {
                return self.with_temps_value(stmts, e);
            }
            // A branch the test can't read again (`c ? getH(x).f : x.f`, `c ? x.f : mk()`): each
            // field that may be unset stops there, by its name.
            let s = self.guard_untestable(s, true, span);
            let e = self.param_nullish(s, rhs, span);
            return self.with_temps_value(stmts, e);
        }
        let reported = self.cx.diags.len();
        let rest = self.param_nullish(s, rhs, span);
        if self.cx.diags.len() != reported {
            return self.with_temps_value(stmts, rest);
        }
        let ty = rest.ty;
        let d = self.expr(rhs, Some(ty), Want::Move);
        let d = self.coerce(d, ty);
        let kind = H::If {
            cond: Box::new(unset),
            then: Box::new(d),
            els: Box::new(rest),
        };
        let e = self.mk(kind, ty, span);
        self.with_temps_value(stmts, e)
    }

    /// `s ?? rhs` on an object-type field that may be left unset, with `rhs` checked once, on a
    /// path or a `?:` of paths under a test that runs nothing (a field of another value has that
    /// value bound first, `bind_base`): `unset_path_nullish`. `None` for a `?:` with a branch
    /// that is not a path.
    fn unset_once_nullish(
        &mut self,
        s: hir::Expr,
        rhs: &ast::Expr,
        span: Span,
    ) -> Option<hir::Expr> {
        if !rereadable(&s) {
            return None;
        }
        let unset = self.left_unset_test(&s, span)?;
        let mut stmts = vec![];
        let (first, again) = self.record_conds(s, &mut stmts, span);
        let e = self.unset_path_nullish(again, first, unset, rhs, span);
        Some(self.with_temps_value(stmts, e))
    }

    /// `e` twice, for a test that reads it (`first`) and then for its value (`again`): a
    /// condition that runs code (`c() ? x.f : y`) is recorded by the first, `(k = c(), k)`, into a
    /// variable that the second reads, so it runs once and both take the same branches.
    fn record_conds(
        &mut self,
        e: hir::Expr,
        stmts: &mut Vec<hir::Stmt>,
        span: Span,
    ) -> (hir::Expr, hir::Expr) {
        let ty = e.ty;
        let H::If { cond, then, els } = e.kind else {
            return (e.clone(), e);
        };
        let (t1, t2) = self.record_conds(*then, stmts, span);
        let (e1, e2) = self.record_conds(*els, stmts, span);
        let (c1, c2) = match pure_test(&cond) {
            true => (*cond.clone(), *cond),
            false => {
                let (b, unit) = (self.cx.ty.bool_, self.cx.ty.unit);
                let k = self.new_local("<cond>", b, true, span, LocalKind::Temp);
                let no = self.mk(H::Lit(hir::Lit::Bool(false)), b, span);
                stmts.push(hir::Stmt {
                    kind: hir::StmtKind::Let {
                        local: k,
                        init: Some(no),
                    },
                    span,
                });
                let place = self.mk(H::Local(k, hir::UseMode::BorrowMut), b, span);
                let kind = H::Assign {
                    place: Box::new(place),
                    value: cond,
                };
                let assign = self.mk(kind, unit, span);
                let read = self.mk(H::Local(k, hir::UseMode::Copy), b, span);
                let block = hir::Block {
                    stmts: vec![hir::Stmt {
                        kind: hir::StmtKind::Expr(assign),
                        span,
                    }],
                    value: Some(Box::new(read.clone())),
                    span,
                };
                (self.mk(H::Block(block), b, span), read)
            }
        };
        let first = H::If {
            cond: Box::new(c1),
            then: Box::new(t1),
            els: Box::new(e1),
        };
        let again = H::If {
            cond: Box::new(c2),
            then: Box::new(t2),
            els: Box::new(e2),
        };
        (self.mk(first, ty, span), self.mk(again, ty, span))
    }

    /// `s ?? rhs` on an object-type field read through a path (`x.f`, `w.h.f`: no call), where
    /// `rhs` defines a function and is checked once: `(fieldLeftUnset(s) || s is a nothing) ?
    /// rhs : s`, as Node gives `rhs` for both. The test reads the path again, which runs no code,
    /// and borrows the value, so nothing is counted before the field is known to be set.
    fn unset_path_nullish(
        &mut self,
        s: hir::Expr,
        mut held: hir::Expr,
        unset: hir::Expr,
        rhs: &ast::Expr,
        span: Span,
    ) -> hir::Expr {
        let (ty, b) = (s.ty, self.cx.ty.bool_);
        let d = self.expr(rhs, Some(ty), Want::Move);
        set_leaf_mode(&mut held, hir::UseMode::Borrow);
        let nothing = self.intrinsic(hir::Intrinsic::IsNullish, vec![held], b, span);
        let yes = self.mk(H::Lit(hir::Lit::Bool(true)), b, span);
        let kind = H::If {
            cond: Box::new(unset),
            then: Box::new(yes),
            els: Box::new(nothing),
        };
        let cond = self.mk(kind, b, span);
        let mut v = s;
        let mode = self.use_mode(ty, Want::Move);
        set_leaf_mode(&mut v, mode);
        let (v, d, rty) = self.nullish_join(v, d, ty, None);
        if rty == self.cx.ty.error {
            return self.error_expr(span);
        }
        let kind = H::If {
            cond: Box::new(cond),
            then: Box::new(d),
            els: Box::new(v),
        };
        self.mk(kind, rty, span)
    }

    /// Is `s` a choice by a condition that runs nothing (`pure_test`) with, in a branch, a field
    /// the test can't reach without running code again (`untestable`)?
    fn needs_push(&self, s: &hir::Expr) -> bool {
        let H::If { cond, then, els } = &s.kind else {
            return false;
        };
        pure_test(cond) && (self.untestable(then, false) || self.untestable(els, false))
    }

    /// Does `e` read, where its value is, such a field that a test can't reach without running
    /// code again: one under a condition that runs code (`under`), one of a value that is not a
    /// path (`getH(x).f`), or one inside a bound condition or value?
    fn untestable(&self, e: &hir::Expr, under: bool) -> bool {
        match &e.kind {
            H::If { cond, then, els } => {
                let under = under || !pure_test(cond);
                self.untestable(then, under) || self.untestable(els, under)
            }
            H::Block(_) | H::Match { .. } => self.unset_leaf(e),
            _ => self.pointer_field(e) && (under || !is_path(e)),
        }
    }

    /// Does `e` read such a field where its value is: the field itself, a branch of a `?:`, or the
    /// value of a bound condition or value?
    fn unset_leaf(&self, e: &hir::Expr) -> bool {
        match &e.kind {
            H::If { then, els, .. } => self.unset_leaf(then) || self.unset_leaf(els),
            H::Block(b) if self.is_cond_block(e) => {
                b.value.as_deref().is_some_and(|v| self.unset_leaf(v))
            }
            H::Match { arms, .. } if self.is_base_match(e) => self.unset_leaf(&arms[0].body),
            _ => self.pointer_field(e),
        }
    }

    /// `e` with each field a test can't reach (`untestable`) made to stop where it is unset
    /// (`stop_if_unset`), so that its value is never an unset field.
    fn guard_untestable(&mut self, e: hir::Expr, under: bool, span: Span) -> hir::Expr {
        let ty = e.ty;
        match e.kind {
            H::If { cond, then, els } => {
                let inner = under || !pure_test(&cond);
                let then = Box::new(self.guard_untestable(*then, inner, span));
                let els = Box::new(self.guard_untestable(*els, inner, span));
                self.mk(H::If { cond, then, els }, ty, span)
            }
            H::Block(mut b) if b.value.is_some() => {
                let v = b.value.take().expect("ICE: a block's value");
                b.value = Some(Box::new(self.guard_untestable(*v, true, span)));
                self.mk(H::Block(b), ty, span)
            }
            H::Match {
                scrutinee,
                mut arms,
            } if arms.len() == 1 => {
                let arm = arms.pop().expect("ICE: one arm");
                let body = self.guard_untestable(arm.body, true, span);
                let arms = vec![hir::Arm { body, ..arm }];
                let rty = arms[0].body.ty;
                self.mk(H::Match { scrutinee, arms }, rty, span)
            }
            kind => {
                let e = hir::Expr { kind, ..e };
                match self.pointer_field(&e) && (under || !is_path(&e)) {
                    true => self.stop_if_unset(e, span),
                    false => e,
                }
            }
        }
    }

    /// `e`, a field read, stopping with a `TypeError` where the field is unset, as lowering stops
    /// a read it can't pass on (velt_vir unset_reads.rs); a value that is not a path is bound once
    /// first (`bind_base`).
    fn stop_if_unset(&mut self, mut e: hir::Expr, span: Span) -> hir::Expr {
        let bound = self.bind_base(&mut e);
        let name = self.unset_place_text(&e);
        let text = format!("TypeError: {name} is read before the constructor assigns it");
        let (str_, never, b) = (self.cx.ty.str_, self.cx.ty.never, self.cx.ty.bool_);
        let msg = self.mk(H::Lit(hir::Lit::Str(text)), str_, span);
        let stop = self.intrinsic(hir::Intrinsic::Panic, vec![msg], never, span);
        let test = self.intrinsic(hir::Intrinsic::FieldLeftUnset, vec![e.clone()], b, span);
        let ty = e.ty;
        let kind = H::If {
            cond: Box::new(test),
            then: Box::new(stop),
            els: Box::new(e),
        };
        let g = self.mk(kind, ty, span);
        self.bound(bound, g)
    }

    /// A path as written (`x.f`, `this.a.b`), a value bound once named as Node names a call's
    /// result (`(intermediate value).f`).
    fn unset_place_text(&self, e: &hir::Expr) -> String {
        match &e.kind {
            H::Local(l, _) => {
                let name = &self.f.locals[l.0 as usize].name;
                match name.starts_with('<') {
                    true => "(intermediate value)".into(),
                    false => name.clone(),
                }
            }
            H::Field { base, index, .. } => {
                let field = (self.adt_of(base.ty))
                    .and_then(|(d, _)| self.cx.adt(d))
                    .and_then(|a| a.fields.get(*index as usize).map(|f| f.name.clone()))
                    .unwrap_or_default();
                format!("{}.{field}", self.unset_place_text(base))
            }
            _ => "(intermediate value)".into(),
        }
    }

    /// For a field read `s` that may be left unset, of a value that is not a path (`getH(x).f`,
    /// `gw.h.f` through a getter, `xs[0].f`): that value bound to a variable, which `s` then reads,
    /// so that a test and the value read it without running it twice. `bound` makes the `match`.
    fn bind_base(&mut self, s: &mut hir::Expr) -> Option<(hir::LocalId, hir::UseMode, hir::Expr)> {
        if !self.pointer_field(s) {
            return None;
        }
        let slot = non_path_base(s)?;
        let (bty, at) = (slot.ty, slot.span);
        let consume = !is_place(slot);
        let (l, mode) = self.option_binding(slot, bty, "<unset-base>", consume);
        if mode == hir::UseMode::Move {
            self.force_move(slot);
        }
        let local = self.mk(H::Local(l, hir::UseMode::Borrow), bty, at);
        let base = std::mem::replace(slot, local);
        Some((l, mode, base))
    }

    /// `match base { l => body }` for a value `bind_base` bound, else `body`.
    fn bound(
        &mut self,
        b: Option<(hir::LocalId, hir::UseMode, hir::Expr)>,
        body: hir::Expr,
    ) -> hir::Expr {
        let Some((l, mode, base)) = b else {
            return body;
        };
        let (bty, at) = (base.ty, base.span);
        let pat = self.pat(hir::PatKind::Binding(l, mode), bty, at);
        let span = body.span;
        self.rebind(base, pat, body, span)
    }

    /// `match base { pat => body }`.
    fn rebind(&mut self, base: hir::Expr, pat: hir::Pat, body: hir::Expr, span: Span) -> hir::Expr {
        let rty = body.ty;
        let arms = vec![hir::Arm {
            pat,
            guard: None,
            body,
        }];
        let kind = H::Match {
            scrutinee: Box::new(base),
            arms,
        };
        self.mk(kind, rty, span)
    }

    /// Is `e` the `match` `bind_base` made: one unguarded arm binding `<unset-base>`?
    fn is_base_match(&self, e: &hir::Expr) -> bool {
        let H::Match { arms, .. } = &e.kind else {
            return false;
        };
        match arms.as_slice() {
            [a] => {
                a.guard.is_none()
                    && matches!(a.pat.kind, hir::PatKind::Binding(l, _)
                        if self.f.locals[l.0 as usize].name == "<unset-base>")
            }
            _ => false,
        }
    }

    /// The bound value and the arm of the `match` `bind_base` made (`is_base_match`), else `e`.
    fn base_match(&self, e: hir::Expr) -> Result<(hir::Expr, hir::Arm), hir::Expr> {
        if !self.is_base_match(&e) {
            return Err(e);
        }
        let H::Match {
            scrutinee,
            mut arms,
        } = e.kind
        else {
            unreachable!("ICE: a bound value's match")
        };
        Ok((*scrutinee, arms.pop().expect("ICE: one arm")))
    }

    /// Is `e` the block `bind_cond` made: conditions bound to `<cond>` variables, then a value?
    fn is_cond_block(&self, e: &hir::Expr) -> bool {
        let H::Block(b) = &e.kind else {
            return false;
        };
        b.value.is_some()
            && !b.stmts.is_empty()
            && b.stmts.iter().all(|st| match &st.kind {
                hir::StmtKind::Let { local, .. } => {
                    self.f.locals[local.0 as usize].name == "<cond>"
                }
                _ => false,
            })
    }

    /// The statements and value of the block `bind_cond` made (`is_cond_block`), else `e` back.
    fn cond_block(&self, e: hir::Expr) -> Result<(Vec<hir::Stmt>, hir::Expr), hir::Expr> {
        if !self.is_cond_block(&e) {
            return Err(e);
        }
        let H::Block(b) = e.kind else {
            unreachable!("ICE: a bound condition's block")
        };
        let value = b.value.expect("ICE: a bound condition's block has a value");
        Ok((b.stmts, *value))
    }

    /// `s` with a condition of its own (`c() ? x.f : v`) bound to a variable first, where a
    /// branch may read an unset field: the test (`left_unset_test`) and the value then both pick
    /// their branch by it, and the condition runs once.
    fn bind_cond(&mut self, s: hir::Expr, span: Span) -> (Vec<hir::Stmt>, hir::Expr) {
        let H::If { cond, then, els } = &s.kind else {
            return (vec![], s);
        };
        let tested = self.unset_leaf(then) || self.unset_leaf(els);
        if pure_test(cond) || !tested {
            return (vec![], s);
        }
        let b = self.cx.ty.bool_;
        let k = self.new_local("<cond>", b, false, span, LocalKind::Temp);
        let let_k = hir::Stmt {
            kind: hir::StmtKind::Let {
                local: k,
                init: Some((**cond).clone()),
            },
            span,
        };
        let read = self.mk(H::Local(k, hir::UseMode::Copy), b, span);
        let kind = H::If {
            cond: Box::new(read),
            then: then.clone(),
            els: els.clone(),
        };
        let ty = s.ty;
        (vec![let_k], self.mk(kind, ty, span))
    }
}

/// Is `e` a path (`is_path`), or a `?:` of paths (a field that stops where it is unset among
/// them, `stop_if_unset`), which a test may read again once its conditions are recorded
/// (`record_conds`)?
fn rereadable(e: &hir::Expr) -> bool {
    match &e.kind {
        H::If { then, els, .. } => rereadable(then) && rereadable(els),
        H::Call {
            callee: hir::Callee::Intrinsic(hir::Intrinsic::Panic),
            ..
        } => true,
        _ => is_path(e),
    }
}

/// `set_place_mode` on `e`, or on each branch of a `?:` of places.
fn set_leaf_mode(e: &mut hir::Expr, m: hir::UseMode) {
    match &mut e.kind {
        H::If { then, els, .. } => {
            set_leaf_mode(then, m);
            set_leaf_mode(els, m);
        }
        _ => set_place_mode(e, m),
    }
}

/// The base of the field read `e` (`f(x)` of `f(x).g.f`) that is not a path, if any.
fn non_path_base(e: &mut hir::Expr) -> Option<&mut hir::Expr> {
    let H::Field { base, .. } = &mut e.kind else {
        return None;
    };
    if is_path(base) {
        return None;
    }
    if matches!(base.kind, H::Field { .. }) {
        return non_path_base(base);
    }
    Some(base)
}

/// May the checked `e` be copied into another branch: does it define no function, assign
/// nothing, and hold no block, `match`, `await` or `throw`?
fn copyable(e: &hir::Expr) -> bool {
    let leaf = !matches!(
        e.kind,
        H::Closure(_)
            | H::Block(_)
            | H::Match { .. }
            | H::Assign { .. }
            | H::CompoundAssign { .. }
            | H::Await(_)
            | H::Throw(_)
    );
    leaf && crate::ctor_reads::children(e).into_iter().all(copyable)
}

/// Whether the condition `c` reads nothing but variables, literals and `fieldLeftUnset` tests, so
/// that a test may evaluate it again.
fn pure_test(c: &hir::Expr) -> bool {
    match &c.kind {
        H::Lit(_) | H::Local(..) => true,
        H::Call {
            callee: hir::Callee::Intrinsic(hir::Intrinsic::FieldLeftUnset),
            args,
        } => args.iter().all(is_path),
        H::If { cond, then, els } => pure_test(cond) && pure_test(then) && pure_test(els),
        _ => false,
    }
}

/// Whether `e` can be checked a second time, for another branch: an expression that defines
/// no function (an arrow, a function expression, an object literal's method) and assigns
/// nothing, made of the kinds below, checked once without a diagnostic.
fn simple_default(e: &ast::Expr) -> bool {
    use ast::ExprKind as E;
    let all = |xs: &[ast::Expr]| xs.iter().all(simple_default);
    match &e.kind {
        E::Lit(_) | E::Ident(_) | E::This | E::NumArray(_) => true,
        E::Paren(x) | E::Unary { expr: x, .. } | E::Cast { expr: x, .. } => simple_default(x),
        E::NonNull(x) | E::Await(x) | E::Spread(x) => simple_default(x),
        E::Member { object, .. } => simple_default(object),
        E::Index {
            object,
            index,
            more,
            ..
        } => simple_default(object) && simple_default(index) && all(more),
        E::Binary { lhs, rhs, .. } => simple_default(lhs) && simple_default(rhs),
        E::Cond { cond, then, els } => {
            simple_default(cond) && simple_default(then) && simple_default(els)
        }
        E::Call { callee, args, .. } => simple_default(callee) && all(args),
        E::Template { exprs: xs, .. } | E::Array(xs) | E::New { args: xs, .. } => all(xs),
        E::Object(ps) => ps.iter().all(|p| match p {
            ast::ObjectProp::KeyValue(_, v) | ast::ObjectProp::Spread(v) => simple_default(v),
            ast::ObjectProp::Shorthand(_) => true,
            ast::ObjectProp::Method(_) => false,
        }),
        _ => false,
    }
}
