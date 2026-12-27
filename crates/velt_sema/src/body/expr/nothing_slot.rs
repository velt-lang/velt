//! A literal `null` or `undefined` written into a type that may not hold it: `null!` and
//! `null as any` (hir_encodings.md "A nothing in a slot"). TypeScript trusts both and JavaScript
//! keeps the value, so a `Foo` slot may hold `null` until something reads a member of it.
//! `null!` has no run-time effect here either: it is the `AnyTo` of the dynamic nothing, whose
//! lowering makes a view of the nothing on a type that can hold one and stops with a `TypeError`
//! on one that can't (a `string`, a number, a `struct`).

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use super::matching::nothing_lit;
use crate::body::{FnCx, Want};
use crate::hir::{self, AdtKind, DefId, Nothing, TyId, TyKind};

/// Is `e` a literal nothing asserted non-null (`null!`, in parentheses or not)?
pub(super) fn is_asserted_nothing(e: &ast::Expr) -> bool {
    match &e.kind {
        ast::ExprKind::Paren(inner) => is_asserted_nothing(inner),
        ast::ExprKind::NonNull(inner) => nothing_lit(inner).is_some(),
        _ => false,
    }
}

impl FnCx<'_, '_> {
    /// Record that the program's own code puts a nothing where the type may not hold one.
    /// Its views are `Proxy` objects, whose traps lowering reaches through their `any` table's
    /// members, as for a `new Proxy` (`proxy_new`).
    pub(super) fn note_nothing_slot(&mut self) {
        if self.cx.scopes[self.module].is_std || !self.uses_proxy() {
            return;
        }
        self.cx.nothing_slots = true;
        self.cx.any_impl();
        self.cx.note_dyn_members(self.body_def);
        self.cx.object_copies.proxies = true;
    }

    /// May a value of type `t` be a view of a nothing: a class instance, an object type (also an
    /// interface of fields alone, or an alias that names itself, `collect::field_only`), or an
    /// interface value, which holds the object of a class that implements it? A test of one is
    /// decided in lowering, where such a value exists only in a program with
    /// `Program::nothing_slots` or `new Proxy`.
    pub(super) fn may_hold_nothing(&self, t: TyId) -> bool {
        match self.cx.ty.kind(t) {
            TyKind::Adt(d, _) => {
                self.cx
                    .adt(*d)
                    .is_some_and(|a| matches!(a.kind, AdtKind::Class | AdtKind::Anon))
                    || self.cx.field_only_of.contains_key(d)
            }
            TyKind::Dyn(..) => self.cx.dynamic(t).is_none(),
            _ => false,
        }
    }

    /// [`Self::may_hold_nothing`], or a union with a member that may, in a program that may have such
    /// values.
    pub(super) fn parts_may_hold_nothing(&mut self, t: TyId) -> bool {
        self.may_hold_nothing(t)
            || self.uses_proxy()
                && (self.cx.union_members(t))
                    .is_some_and(|ms| ms.into_iter().any(|m| self.may_hold_nothing(m)))
    }

    /// `null as T`, `undefined as T`: a `T` that may not hold the nothing is `null!` at `T`.
    /// `null as any` stays the plain cast, and what converts it later may put it in a slot.
    pub(super) fn nothing_cast(
        &mut self,
        e: &ast::Expr,
        target: TyId,
        span: Span,
    ) -> Option<hir::Expr> {
        let n = nothing_lit(e)?;
        if self.cx.dynamic(target).is_some() {
            self.note_nothing_slot();
            return None;
        }
        let holds = self.cx.ty.nothing_of(target).is_some_and(|m| n.within(m));
        if holds || self.cx.ty.has_error(target) {
            return None;
        }
        Some(self.asserted_nothing(e, Some(target), span))
    }

    /// The type to check `e` at in `e as target`: with the nothings that are arms of `e`
    /// (`(c ? x : undefined) as T`), which the cast then rules out as it does for a variable of
    /// type `T | undefined`.
    pub(super) fn with_arm_nothings(&mut self, e: &ast::Expr, target: TyId) -> TyId {
        let target = self.arms_base_class(e, target).unwrap_or(target);
        let written = target;
        let target = self.with_falsy_operands(e, target);
        let lit = arm_nothings(e);
        if lit.is_none() && target == written {
            return target;
        }
        // An arm whose own type has a nothing (`(c && m.get(k)) as T`) keeps it too.
        let own = self.nothings_of_arms(e, e);
        let Some(n) = lit.map_or(own, |n| Some(own.map_or(n, |o| n.join(o)))) else {
            return target;
        };
        // `(c ? undefined : undefined) as void`: a `void` is an `undefined`, nothing to rule out
        // (`FnCx::assert_value`).
        if target == self.cx.ty.unit && n == Nothing::Undefined {
            return self.cx.ty.undefined();
        }
        if self.cx.dynamic(target).is_some() || self.cx.ty.has_error(target) {
            return target;
        }
        match (
            self.cx.ty.nothing_of(target),
            self.cx.ty.opt_payload(target),
        ) {
            (Some(m), _) if n.within(m) => target,
            (Some(m), Some(p)) => self.cx.ty.option_of(p, m.join(n)),
            _ => self.cx.ty.option_of(target, n),
        }
    }

    /// The type of `part`, an operand or arm of `e` (a ternary, `??`, `||` or `&&`, nested or
    /// not), with what holds where it is evaluated: `n.v` of `n && n.v` (#6054).
    pub(super) fn type_within(&mut self, e: &ast::Expr, part: &ast::Expr) -> Option<TyId> {
        self.operand_type(e, part, false)
    }

    /// [`Self::type_within`] of `e`, which is itself an operand that is `tested` or not: one that
    /// is reads as it is declared (`FnCx::test_operand`).
    fn operand_type(&mut self, e: &ast::Expr, part: &ast::Expr, tested: bool) -> Option<TyId> {
        use ast::{BinaryOp as B, ExprKind as E};
        let holds = |x: &ast::Expr| {
            x.span.file == part.span.file && x.span.lo <= part.span.lo && part.span.hi <= x.span.hi
        };
        match &e.kind {
            _ if e.span == part.span => self.leaf_type(part, tested),
            E::Paren(x) => self.operand_type(x, part, tested),
            E::Binary {
                op: op @ (B::And | B::Or | B::Nullish),
                lhs,
                rhs,
            } => {
                if holds(lhs) {
                    return self.operand_type(lhs, part, true);
                }
                let (when_true, when_false) = self.narrowing(lhs);
                let facts = match op {
                    B::And => when_true,
                    B::Or => when_false,
                    _ => vec![],
                };
                self.scoped(&facts, |s| s.operand_type(rhs, part, tested))
            }
            E::Cond { cond, then, els } => {
                let (when_true, when_false) = self.narrowing(cond);
                match holds(then) {
                    true => self.scoped(&when_true, |s| s.operand_type(then, part, tested)),
                    false => self.scoped(&when_false, |s| s.operand_type(els, part, tested)),
                }
            }
            _ => self.leaf_type(part, tested),
        }
    }

    fn leaf_type(&mut self, part: &ast::Expr, tested: bool) -> Option<TyId> {
        if !tested {
            return self.remembered_type(part);
        }
        // Remembered apart from a read of the same place that is not tested.
        let never = self.cx.ty.never;
        self.remembered_trial(part, never, |s| s.test_operand(part, None, Want::Borrow).ty)
    }

    /// The nothings the types of `e`'s arms have, for a ternary, `??`, `||` or `&&` (whose left
    /// side is its value only when falsy).
    fn nothings_of_arms(&mut self, whole: &ast::Expr, e: &ast::Expr) -> Option<Nothing> {
        let (a, b) = match &e.kind {
            ast::ExprKind::Paren(x) => return self.nothings_of_arms(whole, x),
            ast::ExprKind::Binary {
                op: ast::BinaryOp::Nullish | ast::BinaryOp::Or,
                rhs,
                ..
            } => return self.nothings_of_arm(whole, rhs),
            ast::ExprKind::Binary {
                op: ast::BinaryOp::And,
                lhs,
                rhs,
            } => (lhs, rhs),
            ast::ExprKind::Cond { then, els, .. } => (then, els),
            _ => return None,
        };
        match (
            self.nothings_of_arm(whole, a),
            self.nothings_of_arm(whole, b),
        ) {
            (Some(a), Some(b)) => Some(a.join(b)),
            (a, b) => a.or(b),
        }
    }

    fn nothings_of_arm(&mut self, whole: &ast::Expr, e: &ast::Expr) -> Option<Nothing> {
        use ast::{BinaryOp as B, ExprKind as E};
        match &super::object_builtins::strip_parens(e).kind {
            E::Cond { .. }
            | E::Binary {
                op: B::Nullish | B::Or | B::And,
                ..
            } => self.nothings_of_arms(whole, e),
            _ => {
                let t = self.type_within(whole, e)?;
                self.cx.ty.nothing_of(t)
            }
        }
    }

    /// The type to check `e` at in `e as target`: with the type of each left side of an `&&` that
    /// `e` may give when it is falsy (the `false` of `(c && x) as T`), which the cast then rules
    /// out (#6016).
    fn with_falsy_operands(&mut self, e: &ast::Expr, target: TyId) -> TyId {
        let mut operands = vec![];
        falsy_operands(e, &mut operands);
        let mut hint = target;
        for x in operands {
            if self.cx.dynamic(hint).is_some() || self.cx.ty.has_error(hint) {
                return target;
            }
            let Some(t) = self.type_within(e, x) else {
                continue;
            };
            // `"a" | ""` as the `string` it is.
            let t = match self.string_literals(t) {
                Some(_) => self.cx.ty.str_,
                None => t,
            };
            if t == self.cx.ty.bool_ || t == self.cx.ty.str_ || self.cx.ty.is_numeric(t) {
                hint = self.cx.union_of(&[hint, t], false, e.span);
            }
        }
        hint
    }

    /// The base class an arm of `e` has in `e as Sub` (`(c ? base : undefined) as Sub`), which
    /// the arms are checked at: the cast then tests the class of the value (#6001).
    fn arms_base_class(&mut self, e: &ast::Expr, target: TyId) -> Option<TyId> {
        let core = self.cx.ty.core(target).unwrap_or(target);
        let mut classes = vec![];
        for m in (self.cx.union_members(core)).unwrap_or_else(|| vec![core]) {
            let (class, _) = self.cx.class_of(m)?;
            self.cx.adt(class)?.base?;
            classes.push(class);
        }
        let mut arms = vec![];
        value_arms(e, &mut arms);
        let mut found: Option<(DefId, TyId)> = None;
        for arm in arms {
            let Some(t) = self.type_within(e, arm) else {
                continue;
            };
            let t = self.cx.ty.core(t).unwrap_or(t);
            let Some((d, _)) = self.cx.class_of(t) else {
                continue;
            };
            // The one all the others extend.
            if (classes.iter()).all(|&c| c != d && self.cx.class_extends(c, d))
                && found.is_none_or(|(b, _)| self.cx.class_extends(b, d))
            {
                found = Some((d, t));
            }
        }
        let (_, base) = found?;
        Some(match self.cx.ty.nothing_of(target) {
            Some(n) => self.cx.ty.option_of(base, n),
            None => base,
        })
    }

    /// `object?.rest` (`f` makes `rest`) where `exp` is expected: when `exp` takes `undefined`, a
    /// view of a nothing in `object` gives `undefined`, as `null` does in JavaScript.
    pub(super) fn chain_with(
        &mut self,
        exp: Option<TyId>,
        object: &ast::Expr,
        span: Span,
        f: impl FnOnce(&mut Self, hir::Expr) -> hir::Expr,
    ) -> hir::Expr {
        self.chain_nothing = self.undefined_fits(exp, span);
        self.index_reads.chain = self.takes_undefined(exp, span);
        self.index_reads.chain_past_end = self.takes_past_end(exp, span);
        self.optional_chain(object, span, f)
    }

    /// `object` (a link's object, or a printed value) checked by `check`, which reads it as it
    /// is: when the reader takes `undefined` (`nothing`), an optional chain that `object` is
    /// takes it too, so `f?.inner?.v` short-circuits as a whole, as in JavaScript.
    pub(crate) fn chain_object<R>(
        &mut self,
        object: &ast::Expr,
        nothing: bool,
        check: impl FnOnce(&mut Self) -> R,
    ) -> R {
        let mut inner = object;
        while let ast::ExprKind::Paren(x) = &inner.kind {
            inner = x;
        }
        let span = nothing.then_some(inner.span);
        let outer = std::mem::replace(&mut self.chain_span, span);
        let outer_link = self.link_span.take();
        let r = check(self);
        self.chain_span = outer;
        self.link_span = outer_link;
        r
    }

    /// `e`, an operand that tests its value for a nothing or reads it as it is (`e ?? d`,
    /// `e || d`, `e == null`, `typeof e`, `e === 1`), checked by `check`: in a program that can
    /// hold a view of a nothing, an optional chain there takes `undefined`, so `a?.v ?? 7` on a
    /// slot holding `null!` takes the default, as in JavaScript. Any other program keeps its code.
    pub(crate) fn chain_operand<R>(
        &mut self,
        e: &ast::Expr,
        check: impl FnOnce(&mut Self) -> R,
    ) -> R {
        // The chains the value may come from (`x ?? a?.v`, `c ? a?.v : 1`) take it too.
        let mark = self.flow_spans.len();
        flow_leaves(e, &mut self.flow_spans);
        let r = self.chain_object(e, true, check);
        self.flow_spans.truncate(mark);
        r
    }

    /// `chain_object` for the object of an outer link (`f?.inner` in `f?.inner?.v`), which the
    /// link only tests for a nothing: a view chain there keeps the option it has
    /// (`nothing_chain_match`). A printed value is not one: it prints its own nothing's word.
    pub(super) fn link_object<R>(
        &mut self,
        object: &ast::Expr,
        nothing: bool,
        check: impl FnOnce(&mut Self) -> R,
    ) -> R {
        let mut inner = object;
        while let ast::ExprKind::Paren(x) = &inner.kind {
            inner = x;
        }
        let span = inner.span;
        self.chain_object(object, nothing, |s| {
            s.link_span = nothing.then_some(span);
            check(s)
        })
    }

    /// Does the chain at `span`, expected as `exp`, take `undefined`: an `exp` that is dynamic or
    /// has `undefined`, a condition's test (`test_span`), or a link's object or printed value that takes it (`chain_span`). With nothing expected it keeps its
    /// payload's type, as TypeScript types `f?.v` of a `Foo` `f` (`number`).
    /// Only a program that has loaded `Proxy` can hold a view; any other keeps the chain's own
    /// type, and its code, everywhere.
    pub(super) fn undefined_fits(&self, exp: Option<TyId>, span: Span) -> bool {
        self.uses_proxy() && self.takes_undefined(exp, span)
    }

    /// [`undefined_fits`](Self::undefined_fits) in any program.
    pub(super) fn takes_undefined(&self, exp: Option<TyId>, span: Span) -> bool {
        self.test_span == Some(span)
            || self.chain_span == Some(span)
            || self.flow_spans.contains(&span)
            || exp.is_some_and(|t| self.takes_nothing(t))
    }

    /// `s?.rest` (`f` makes `rest`) of an `s` whose type has no nothing but may hold a view of
    /// one (`null!`): `undefined` for the view, as JavaScript gives for `null`, else `rest`.
    pub(super) fn nothing_chain(
        &mut self,
        mut s: hir::Expr,
        span: Span,
        f: impl FnOnce(&mut Self, hir::Expr) -> hir::Expr,
    ) -> hir::Expr {
        let ty = s.ty;
        let (l, mode) = self.option_binding(&s, ty, "<chain>", false);
        if mode == hir::UseMode::Move {
            self.force_move(&mut s);
        }
        let read = match mode {
            hir::UseMode::Move => hir::UseMode::Borrow,
            m => m,
        };
        let v = self.mk(hir::ExprKind::Local(l, read), ty, span);
        let r = f(self, v);
        self.nothing_chain_match(s, (l, mode), r, span)
    }

    /// The chain `s?.rest` of `nothing_chain` once `rest` (`r`) is checked on `s` bound to `l`
    /// (also for a chain continued past its link, chain.rs `short_circuit`).
    pub(super) fn nothing_chain_match(
        &mut self,
        s: hir::Expr,
        (l, mode): (hir::LocalId, hir::UseMode),
        r: hir::Expr,
        span: Span,
    ) -> hir::Expr {
        let (ty, b) = (s.ty, self.cx.ty.bool_);
        if self.cx.ty.is_bottom(r.ty) {
            return r;
        }
        // The object of an outer link (`f?.inner` in `f?.inner?.v`) is only tested for a
        // nothing, so a rest that has one already (`Foo | null`) keeps its own option: its
        // nothing stands for the short-circuit too, and the outer link tests it once.
        let link = self.link_span == Some(span);
        let keeps = r.ty == self.cx.ty.unit
            || self
                .cx
                .ty
                .nothing_of(r.ty)
                .is_some_and(|n| n.has_undefined() || link);
        let (rty, body) = match keeps {
            true => (r.ty, r),
            false => {
                let t = self.cx.ty.option_of(r.ty, Nothing::Undefined);
                (t, self.mk(hir::ExprKind::WrapSome(Box::new(r)), t, span))
            }
        };
        let none = match rty == self.cx.ty.unit {
            true => self.unit_expr(span),
            false => self.mk(hir::ExprKind::Lit(hir::Lit::Null), rty, span),
        };
        let bound = self.mk(hir::ExprKind::Local(l, hir::UseMode::Borrow), ty, span);
        let test = self.intrinsic(hir::Intrinsic::IsNullish, vec![bound], b, span);
        let kind = hir::ExprKind::If {
            cond: Box::new(test),
            then: Box::new(none),
            els: Box::new(body),
        };
        let test = self.mk(kind, rty, span);
        // A variable needs no binding of its own: the test and the rest read it (`l` is it).
        if matches!(s.kind, hir::ExprKind::Local(x, _) if x == l) {
            return test;
        }
        let arms = vec![hir::Arm {
            pat: self.pat(hir::PatKind::Binding(l, mode), ty, span),
            guard: None,
            body: test,
        }];
        let kind = hir::ExprKind::Match {
            scrutinee: Box::new(s),
            arms,
        };
        self.mk(kind, rty, span)
    }

    /// `typeof s` of a value that may be a view of a nothing: `"undefined"` for one of
    /// `undefined`, else `"object"`.
    pub(super) fn nothing_typeof(&mut self, s: hir::Expr, span: Span) -> hir::Expr {
        let str_ = self.cx.ty.str_;
        let test = self.undefined_test(s, span);
        let undef = self.str_lit("undefined", span);
        let object = self.str_lit("object", span);
        let kind = hir::ExprKind::If {
            cond: Box::new(test),
            then: Box::new(undef),
            els: Box::new(object),
        };
        self.mk(kind, str_, span)
    }

    /// `null!` / `undefined!` where a `exp` is expected (`inner` is the literal). With nothing
    /// expected it is an `any` holding the nothing, as `never` has no value here.
    pub(super) fn asserted_nothing(
        &mut self,
        inner: &ast::Expr,
        exp: Option<TyId>,
        span: Span,
    ) -> hir::Expr {
        let n = nothing_lit(inner).unwrap_or(Nothing::Null);
        let hole = exp.is_some_and(|t| self.cx.ty.has_error(t));
        // A type argument still to infer, or a slot that holds this nothing: the literal.
        let holds = exp
            .and_then(|t| self.cx.ty.nothing_of(t))
            .is_some_and(|m| n.within(m));
        if hole || holds || exp.is_some_and(|t| self.cx.dynamic(t).is_some()) {
            return self.expr(inner, exp, Want::Move);
        }
        let Some(any) = self.any_ty() else {
            return self.expr(inner, exp, Want::Move);
        };
        let value = self.dynamic_nothing(n, any, span);
        match exp {
            Some(t) => {
                if self.no_nothing_slot(t) {
                    self.warn_no_nothing_slot(t, n, span);
                }
                // `undefined as Asked<T>` of a `T extends string ? null : undefined` gives no view.
                if !self.cx.only_nothings(t) {
                    self.note_nothing_slot();
                }
                self.intrinsic(hir::Intrinsic::AnyTo, vec![value], t, span)
            }
            None => value,
        }
    }

    /// The warning at a nothing converted to a type of `no_nothing_slot`: the conversion stops
    /// with a `TypeError` if it runs. A warning, not an error, as a program may never run it (an
    /// untaken branch, a default parameter always passed, a function never called).
    fn warn_no_nothing_slot(&mut self, t: TyId, n: Nothing, span: Span) {
        let (shown, word) = (self.cx.display(t), n.word());
        let slot = match self.cx.ty.kind(t) {
            TyKind::FnPtr { .. } => format!("({shown}) | {word}"),
            _ => format!("{shown} | {word}"),
        };
        let msg = format!("`{word}` where a `{shown}` is expected: a `{shown}` can't hold `{word}`, so the program stops here with a `TypeError` if this runs");
        let seen = (self.cx.all_diags())
            .any(|d| d.message == msg && d.labels.first().map(|l| l.span) == Some(span));
        if !seen {
            self.cx.error(
                Diagnostic::warning(msg, span)
                    .with_note(format!("declare it as `{slot}` and test it before use")),
            );
        }
    }

    /// Is `t` a function or array type, which has no view of a nothing (velt_vir any_view.rs)?
    /// Converting `null!` to one stops with a `TypeError` where it is evaluated, so the
    /// program's own code gets a warning there. A type parameter's instance (seen only once
    /// instantiated) and std's code get none.
    fn no_nothing_slot(&self, t: TyId) -> bool {
        if self.cx.scopes[self.module].is_std || self.cx.has_type_params(t) {
            return false;
        }
        matches!(self.cx.ty.kind(t), TyKind::FnPtr { .. } | TyKind::Array(_))
    }
}

/// The operands of `e` whose types its value has where it is falsy: those of `&&` and `||` (the
/// type of `b || s` has the `boolean` of `b` too).
pub(super) fn falsy_values<'e>(e: &'e ast::Expr, out: &mut Vec<&'e ast::Expr>) {
    match &e.kind {
        ast::ExprKind::Paren(x) => falsy_values(x, out),
        ast::ExprKind::Binary {
            op: ast::BinaryOp::And | ast::BinaryOp::Or,
            lhs,
            rhs,
        } => {
            falsy_values(lhs, out);
            falsy_values(rhs, out);
        }
        _ => out.push(e),
    }
}

/// The left sides of the `&&`s whose value `e` may give: they are its value when falsy.
fn falsy_operands<'e>(e: &'e ast::Expr, out: &mut Vec<&'e ast::Expr>) {
    match &e.kind {
        ast::ExprKind::Paren(x) => falsy_operands(x, out),
        ast::ExprKind::Binary {
            op: ast::BinaryOp::And,
            lhs,
            rhs,
        } => {
            falsy_values(lhs, out);
            falsy_operands(rhs, out);
        }
        ast::ExprKind::Binary {
            op: ast::BinaryOp::Nullish | ast::BinaryOp::Or,
            rhs,
            ..
        } => falsy_operands(rhs, out),
        ast::ExprKind::Cond { then, els, .. } => {
            falsy_operands(then, out);
            falsy_operands(els, out);
        }
        _ => {}
    }
}

/// The arms of `e`, a ternary or a `??`, `||` or `&&`, that are not literal nothings; none for
/// another expression.
fn value_arms<'e>(e: &'e ast::Expr, out: &mut Vec<&'e ast::Expr>) {
    let mut arm = |x: &'e ast::Expr| {
        let before = out.len();
        value_arms(x, out);
        if out.len() == before && nothing_lit(x).is_none() {
            out.push(x);
        }
    };
    match &e.kind {
        ast::ExprKind::Paren(x) => value_arms(x, out),
        ast::ExprKind::Binary {
            op: ast::BinaryOp::Nullish | ast::BinaryOp::Or,
            lhs,
            rhs,
        } => {
            arm(lhs);
            arm(rhs);
        }
        ast::ExprKind::Binary {
            op: ast::BinaryOp::And,
            rhs,
            ..
        } => arm(rhs),
        ast::ExprKind::Cond { then, els, .. } => {
            arm(then);
            arm(els);
        }
        _ => {}
    }
}

/// The literal nothings that `e`, a ternary or a `??`, `||` or `&&`, may give.
fn arm_nothings(e: &ast::Expr) -> Option<Nothing> {
    let arm = |x| nothing_lit(x).or_else(|| arm_nothings(x));
    match &e.kind {
        ast::ExprKind::Paren(x) => arm_nothings(x),
        ast::ExprKind::Binary {
            op: ast::BinaryOp::Nullish | ast::BinaryOp::Or | ast::BinaryOp::And,
            rhs,
            ..
        } => arm(rhs),
        ast::ExprKind::Cond { then, els, .. } => match (arm(then), arm(els)) {
            (Some(a), Some(b)) => Some(a.join(b)),
            (a, b) => a.or(b),
        },
        _ => None,
    }
}

/// The expressions `e`'s value may come from, through parentheses, the right side of `??`, `||`
/// and `&&` (their left sides are operands checked with `chain_operand` themselves) and a
/// ternary's branches.
fn flow_leaves(e: &ast::Expr, out: &mut Vec<Span>) {
    match &e.kind {
        ast::ExprKind::Paren(x) => flow_leaves(x, out),
        ast::ExprKind::Binary {
            op: ast::BinaryOp::Nullish | ast::BinaryOp::Or | ast::BinaryOp::And,
            rhs,
            ..
        } => flow_leaves(rhs, out),
        ast::ExprKind::Cond { then, els, .. } => {
            flow_leaves(then, out);
            flow_leaves(els, out);
        }
        _ => out.push(e.span),
    }
}
