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
        let b = self.cx.ty.bool_;
        (self.pointer_field(s))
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
    pub(super) fn unset_typeof(&mut self, s: hir::Expr, span: Span) -> hir::Expr {
        let inline = matches!(self.cx.ty.kind(s.ty), TyKind::Tuple(_))
            || (matches!(self.cx.ty.kind(s.ty), TyKind::Adt(..))
                && self.cx.class_of(s.ty).is_none());
        let unset = inline.then(|| self.left_unset_test(&s, span)).flatten();
        let Some(unset) = unset else {
            return self.typeof_of(s, span);
        };
        let str_ = self.cx.ty.str_;
        let undefined = self.str_lit("undefined", span);
        let rest = self.typeof_of(s, span);
        let kind = H::If {
            cond: Box::new(unset),
            then: Box::new(undefined),
            els: Box::new(rest),
        };
        self.mk(kind, str_, span)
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
        let s = self.type_test_operand(operand);
        let s = self.param_as_any(s);
        let Some(unset) = self.left_unset_test(&s, span) else {
            return self.typeof_test_of(s, tag, negate, span);
        };
        let b = self.cx.ty.bool_;
        let then = self.mk(
            H::Lit(hir::Lit::Bool((tag == "undefined") != negate)),
            b,
            span,
        );
        let els = self.typeof_test_of(s, tag, negate, span);
        let kind = H::If {
            cond: Box::new(unset),
            then: Box::new(then),
            els: Box::new(els),
        };
        self.mk(kind, b, span)
    }

    /// `s ?? d` on a field read `s` whose type has no `null` (never_null.rs): `d` where the field
    /// is unset, else `s`.
    pub(super) fn unset_nullish(&mut self, s: hir::Expr, d: hir::Expr, span: Span) -> hir::Expr {
        // An inner level that bound its condition (`(c() ? x.f : y) ?? x.f ?? d`): `?? d` goes
        // inside, where the bound condition is.
        let s = match self.cond_block(s) {
            Ok((stmts, v)) => {
                let e = self.unset_nullish(v, d, span);
                return self.with_temps_value(stmts, e);
            }
            Err(s) => s,
        };
        let (stmts, s) = self.bind_cond(s, span);
        // `x.f ?? (c() ? x.f : y) ?? d`: a branch of a choice by a condition that runs nothing
        // holds a `?:` with a condition of its own, which a test can't see through without
        // running it again. `?? d` goes into both branches, where only one runs, each binding its
        // own condition; `d` is copied, so only one that defines no function and assigns
        // nothing (`copyable`).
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
        let Some(unset) = self.left_unset_test(&s, span) else {
            return self.with_temps_value(stmts, s);
        };
        let ty = s.ty;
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
    /// be left unset, `fieldLeftUnset(s) ? rhs : (s ?? rhs)`, as Node gives `rhs` there, with
    /// `rhs` checked again for that branch when it defines no function (`simple_default`); else
    /// the read stops there.
    pub(super) fn unset_param_nullish(
        &mut self,
        lhs: &ast::Expr,
        s: hir::Expr,
        rhs: &ast::Expr,
        span: Span,
    ) -> hir::Expr {
        let s = match self.cond_block(s) {
            Ok((stmts, v)) => {
                let e = self.unset_param_nullish(lhs, v, rhs, span);
                return self.with_temps_value(stmts, e);
            }
            Err(s) => s,
        };
        let (stmts, s) = self.bind_cond(s, span);
        // As in `unset_nullish`: `rhs` checked again for each branch.
        if self.needs_push(&s) && simple_default(rhs) {
            let H::If { cond, then, els } = s.kind else {
                unreachable!("ICE: needs_push on a choice")
            };
            let then = self.unset_param_nullish(lhs, *then, rhs, span);
            let els = self.unset_param_nullish(lhs, *els, rhs, span);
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
        let Some(unset) = self.left_unset_test(&s, span) else {
            let e = self.param_nullish(s, rhs, span);
            return self.with_temps_value(stmts, e);
        };
        // On a path (`x.f`, `w.h.f`, a `?:` of paths), or with a default checked once only (one
        // that defines a function): the default checked once, the value's path read again for
        // the test (`unset_once_nullish`), whose value the next `??` of a chain needs no test
        // for. A `?:` with a branch that is not a path (`c ? x.f : mk()`) would run that branch
        // twice, so there the read stops where the field is unset, as lowering stops a read it
        // can't pass on (velt_vir unset_reads.rs).
        if !simple_default(rhs) || paths_only(&s) {
            if let Some(e) = self.unset_once_nullish(s.clone(), rhs, span) {
                return self.with_temps_value(stmts, e);
            }
            let name = path_text(lhs).unwrap_or_else(|| "(intermediate value)".into());
            let text = format!("TypeError: {name} is read before the constructor assigns it");
            let (str_, never) = (self.cx.ty.str_, self.cx.ty.never);
            let msg = self.mk(H::Lit(hir::Lit::Str(text)), str_, span);
            let stop = self.intrinsic(hir::Intrinsic::Panic, vec![msg], never, span);
            let rest = self.param_nullish(s, rhs, span);
            let ty = rest.ty;
            let kind = H::If {
                cond: Box::new(unset),
                then: Box::new(stop),
                els: Box::new(rest),
            };
            let e = self.mk(kind, ty, span);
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

    /// `s ?? rhs` on an object-type field that may be left unset, with `rhs` checked once: on a
    /// path (or a `?:` of paths under a test that runs nothing), `unset_path_nullish`; on the
    /// field of a value that is not one (`getH(x).f`, `xs[i].f`), that value bound once first,
    /// `match getH(x) { b => b.f ?? rhs }`, so the call runs once. `None` for a `?:` with a
    /// branch that is not a path.
    fn unset_once_nullish(
        &mut self,
        mut s: hir::Expr,
        rhs: &ast::Expr,
        span: Span,
    ) -> Option<hir::Expr> {
        if matches!(s.kind, H::If { .. }) {
            if !paths_only(&s) {
                return None;
            }
            let unset = self.left_unset_test(&s, span)?;
            return Some(self.unset_path_nullish(s, unset, rhs, span));
        }
        let Some(slot) = non_path_base(&mut s) else {
            let unset = self.left_unset_test(&s, span)?;
            return Some(self.unset_path_nullish(s, unset, rhs, span));
        };
        let (bty, at) = (slot.ty, slot.span);
        let consume = !is_place(slot);
        let (l, mode) = self.option_binding(slot, bty, "<unset-base>", consume);
        if mode == hir::UseMode::Move {
            self.force_move(slot);
        }
        let local = self.mk(H::Local(l, hir::UseMode::Borrow), bty, at);
        let base = std::mem::replace(slot, local);
        let unset = self.left_unset_test(&s, span)?;
        let body = self.unset_path_nullish(s, unset, rhs, span);
        let rty = body.ty;
        let arms = vec![hir::Arm {
            pat: self.pat(hir::PatKind::Binding(l, mode), bty, at),
            guard: None,
            body,
        }];
        let kind = H::Match {
            scrutinee: Box::new(base),
            arms,
        };
        Some(self.mk(kind, rty, span))
    }

    /// `s ?? rhs` on an object-type field read through a path (`x.f`, `w.h.f`: no call), where
    /// `rhs` defines a function and is checked once: `(fieldLeftUnset(s) || s is a nothing) ?
    /// rhs : s`, as Node gives `rhs` for both. The test reads the path again, which runs no code,
    /// and borrows the value, so nothing is counted before the field is known to be set.
    fn unset_path_nullish(
        &mut self,
        s: hir::Expr,
        unset: hir::Expr,
        rhs: &ast::Expr,
        span: Span,
    ) -> hir::Expr {
        let (ty, b) = (s.ty, self.cx.ty.bool_);
        let d = self.expr(rhs, Some(ty), Want::Move);
        let mut held = s.clone();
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

    /// Is `s` a choice by a condition that runs nothing (`pure_test`) with, in a branch, a `?:`
    /// whose own condition runs code and which may read an unset field where its value is?
    fn needs_push(&self, s: &hir::Expr) -> bool {
        let H::If { cond, then, els } = &s.kind else {
            return false;
        };
        pure_test(cond) && (self.impure_choice(then) || self.impure_choice(els))
    }

    /// Does `e` hold, where its value is, a `?:` whose condition runs code (not `pure_test`) and
    /// one of whose branches reads such a field?
    fn impure_choice(&self, e: &hir::Expr) -> bool {
        match &e.kind {
            H::If { cond, then, els } if pure_test(cond) => {
                self.impure_choice(then) || self.impure_choice(els)
            }
            H::If { then, els, .. } => self.unset_leaf(then) || self.unset_leaf(els),
            H::Block(b) if self.is_cond_block(e) => {
                b.value.as_deref().is_some_and(|v| self.unset_leaf(v))
            }
            _ => false,
        }
    }

    /// Does `e` read such a field where its value is: the field itself or a branch of a `?:`?
    fn unset_leaf(&self, e: &hir::Expr) -> bool {
        match &e.kind {
            H::If { then, els, .. } => self.unset_leaf(then) || self.unset_leaf(els),
            H::Block(b) if self.is_cond_block(e) => {
                b.value.as_deref().is_some_and(|v| self.unset_leaf(v))
            }
            _ => self.pointer_field(e),
        }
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
        let tested =
            self.left_unset_test(then, span).is_some() || self.left_unset_test(els, span).is_some();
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

/// The source text of a path (`x.f`, `this.a.b`), with a call's result as Node names it
/// (`(intermediate value).f`).
fn path_text(e: &ast::Expr) -> Option<String> {
    use ast::ExprKind as E;
    match &e.kind {
        E::Ident(i) => Some(i.name.clone()),
        E::This => Some("this".into()),
        E::Paren(x) | E::NonNull(x) => path_text(x),
        E::Member { object, prop, .. } => {
            let o = path_text(object).unwrap_or_else(|| "(intermediate value)".into());
            Some(format!("{o}.{}", prop.name))
        }
        _ => None,
    }
}

/// Is `e` a path (`is_path`), or a `?:` of paths under a condition that runs nothing
/// (`pure_test`), which a test may read again?
fn paths_only(e: &hir::Expr) -> bool {
    match &e.kind {
        H::If { cond, then, els } => pure_test(cond) && paths_only(then) && paths_only(els),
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
        } => args.iter().all(is_place),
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
