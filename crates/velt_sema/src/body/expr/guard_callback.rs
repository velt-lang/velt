//! Type guards as callbacks (#5621): TypeScript gives `entries.filter(isFile)` the type `File[]`
//! and `entries.find(isFile)` the type `File | undefined` when the callback is a type guard of
//! the element's type. That is:
//! - an arrow written with a predicate, `(e): e is File => …`;
//! - a function or a constant declared with one (`predicates`, `guard_consts`), also a generic
//!   one (`function present<T>(x: T | null): x is T`);
//! - an arrow without a result type whose body is a test that tells the two apart:
//!   `(x) => x !== null`, `(e) => e.kind === "file"`. As in TypeScript 5.5, the test must hold
//!   for each value of the narrowed type: `(x) => x !== null && x > 3` is no guard, since a
//!   `number` may fail it.
//!
//! The call is checked as any other. Its result is then made of the narrowed type: the new
//! array's elements move into an array of it, each checked to be what the guard said, as a
//! guard's answer is in a condition (`predicates`).
//!
//! A `File[]` is no `Entry[]` in Velt (`widen_fresh`), where TypeScript passes one for the
//! other. So all this happens only for a call whose narrowed type the program needs
//! (`asked_guards`); every other gives an `Entry[]`, and so does one whose context asks for it.

use velt_common::Span;
use velt_syntax::ast;

use super::assign_paths::strip_parens;
use super::callback::synth;
use crate::body::assigned::{assigned_in_expr, Assigned};
use crate::body::guard_consts::arrow_guard;
use crate::body::narrow::{nothing_word, typeof_compare};
use crate::body::recheck::Mark;
use crate::body::{FnCx, LocalKind, Want};
use crate::hir::{self, ExprKind as H, Nothing, TyId, TyKind};

/// The names of the narrowed type and of an element in the code written here.
const GUARDED: &str = "<guarded>";
const ELEMENT: &str = "<element>";

impl FnCx<'_, '_> {
    /// `h`, the checked call `callee(args)`, of the type a guard among `args` gives it (module
    /// docs); any other call as it is.
    pub(super) fn narrowed_by_guard(
        &mut self,
        callee: &ast::Expr,
        args: &[ast::Expr],
        exp: Option<TyId>,
        h: hir::Expr,
        span: Span,
    ) -> hir::Expr {
        let ast::ExprKind::Member { prop, .. } = &callee.kind else {
            return h;
        };
        let finds = match prop.name.as_str() {
            "filter" => false,
            "find" | "findLast" => true,
            _ => return h,
        };
        let Some(guard) = args.first() else {
            return h;
        };
        let Some(elem) = array_elem_of(self, &h) else {
            return h;
        };
        let undefined = Nothing::Undefined;
        let plain = match finds {
            true => self.cx.ty.option_of(elem, undefined),
            false => self.cx.ty.array(elem),
        };
        if h.ty != plain || !self.cx.note_guard_call(span, None) {
            return h;
        }
        let Some(to) = self.guard_type(guard, elem) else {
            return h;
        };
        // An element that may be `undefined` can't be told from none found.
        if finds && self.cx.ty.core(to).is_some() {
            return h;
        }
        if self.keeps_elements(exp, elem, finds) || !self.element_casts(elem, to, span) {
            return h;
        }
        if !finds {
            // Made of the type the context asks for at once (`Named[]` for a `Person[]`).
            let wanted = exp.map(|t| self.cx.ty.core(t).unwrap_or(t));
            let wanted = wanted.and_then(|t| self.cx.ty.array_elem(t));
            let made = wanted.filter(|&t| self.converts_to(to, t)).unwrap_or(to);
            let exp = self.cx.ty.array(made);
            return self.converted_array(h, exp, None, &mut |cx, e| {
                let e = cx.with_temp(ELEMENT, e, span, span, |cx, v| cx.cast_element(v, elem, to));
                cx.coerce(e, made)
            });
        }
        let found = self.cx.ty.option_of(to, undefined);
        self.with_temp(ELEMENT, h, span, span, |cx, v| {
            // A narrowed element is no nothing (`guard_type`), so one says none was found.
            let missing = synth(
                ast::ExprKind::Binary {
                    op: ast::BinaryOp::Eq,
                    lhs: Box::new(v.clone()),
                    rhs: Box::new(synth(ast::ExprKind::Lit(ast::Lit::Undefined), span)),
                },
                span,
            );
            let (_, when_false) = cx.narrowing(&missing);
            let cond = cx.cond(&missing);
            cx.push_scope();
            when_false.iter().for_each(|f| cx.narrow(f));
            let value = cx.cast_element(v, elem, to);
            let value = cx.coerce(value, found);
            cx.pop_scope();
            let kind = H::If {
                cond: Box::new(cond),
                then: Box::new(cx.nothing_value(undefined, found, span)),
                els: Box::new(value),
            };
            cx.mk(kind, found, span)
        })
    }

    /// The arrow `(x) => present(x)` for the generic guard `present` as the only argument of
    /// `xs.filter(present)`: the element gives the call's type arguments, which the function
    /// `filter` expects (its parameter may be a `T | null` for a `string` element) does not.
    pub(super) fn generic_guard_called(
        &mut self,
        callee: &ast::Expr,
        args: &[ast::Expr],
        at: Span,
    ) -> Option<ast::Expr> {
        let ast::ExprKind::Member { prop, .. } = &callee.kind else {
            return None;
        };
        let [f] = args else {
            return None;
        };
        let methods = [
            "filter",
            "find",
            "findLast",
            "findIndex",
            "findLastIndex",
            "some",
            "every",
        ];
        let named = matches!(
            f.kind,
            ast::ExprKind::Ident(_) | ast::ExprKind::Member { .. }
        );
        if !named || !methods.contains(&prop.name.as_str()) {
            return None;
        }
        let (d, _) = self.generic_predicate(f)?;
        if self.cx.fn_info(d).params.len() != 1 || !self.cx.note_guard_call(at, None) {
            return None;
        }
        let span = f.span;
        let name = ast::Ident {
            name: ELEMENT.into(),
            span,
        };
        let call = ast::ExprKind::Call {
            callee: Box::new(f.clone()),
            type_args: vec![],
            args: vec![synth(ast::ExprKind::Ident(name.clone()), span)],
            optional: false,
        };
        let param = ast::ArrowParam {
            name,
            pattern: None,
            ty: None,
            default: None,
            optional: false,
            rest: false,
        };
        let arrow = ast::ExprKind::Arrow {
            type_params: vec![].into(),
            params: vec![param].into(),
            ret: None,
            throws: None,
            body: ast::ArrowBody::Expr(Box::new(synth(call, span))),
            is_async: false,
        };
        Some(synth(arrow, span))
    }

    /// Does the context `exp` of a call that gives elements of type `elem` take them as they
    /// are?
    fn keeps_elements(&mut self, exp: Option<TyId>, elem: TyId, finds: bool) -> bool {
        let Some(exp) = exp else {
            return false;
        };
        let (given, wanted) = match finds {
            true => (self.cx.ty.option_of(elem, Nothing::Undefined), Some(exp)),
            false => {
                let array = self.cx.ty.core(exp).unwrap_or(exp);
                (elem, self.cx.ty.array_elem(array))
            }
        };
        wanted.is_some_and(|t| {
            given == t || (self.keeps_nothings(given, t) && self.converts_to(given, t))
        })
    }

    /// Does `to` take the `null` and `undefined` that `from` allows?
    fn keeps_nothings(&self, from: TyId, to: TyId) -> bool {
        match (self.cx.ty.nothing_of(from), self.cx.ty.nothing_of(to)) {
            (None, _) => true,
            (Some(f), Some(t)) => f == t || t == Nothing::Both,
            (Some(_), None) => self.cx.dynamic(to).is_some(),
        }
    }

    /// `v as <to>`: of an element that may be `null` or `undefined`, `v! as <to>`, or `v ??
    /// undefined` (`v ?? null`) when one of both is left.
    fn cast_element(&mut self, v: &ast::Expr, elem: TyId, to: TyId) -> hir::Expr {
        let span = v.span;
        match (self.cx.ty.nothing_of(elem), self.cx.ty.nothing_of(to)) {
            (Some(_), None) => {
                // In a variable of its own: only one can be cast to a subclass.
                let v = synth(ast::ExprKind::NonNull(Box::new(v.clone())), span);
                let (v, elem) = (self.expr(&v, None, Want::Move), self.cx.ty.core(elem));
                let elem = elem.unwrap_or(v.ty);
                if v.ty == to {
                    return v;
                }
                return self
                    .with_temp(ELEMENT, v, span, span, |cx, v| cx.cast_element(v, elem, to));
            }
            (Some(from), Some(left)) if from != left => {
                let left = match left {
                    Nothing::Null => ast::Lit::Null,
                    _ => ast::Lit::Undefined,
                };
                let kind = ast::ExprKind::Binary {
                    op: ast::BinaryOp::Nullish,
                    lhs: Box::new(v.clone()),
                    rhs: Box::new(synth(ast::ExprKind::Lit(left), span)),
                };
                return self.expr(&synth(kind, span), Some(to), Want::Move);
            }
            _ => {}
        }
        let ty = ast::TypeExpr {
            kind: ast::TypeExprKind::Named {
                path: vec![ast::Ident {
                    name: GUARDED.into(),
                    span,
                }],
                args: vec![],
            },
            span,
        };
        self.env.locals.push((GUARDED.into(), to));
        let h = self.cast(v, &ty, Want::Move, span);
        self.env.locals.pop();
        h
    }

    /// Can an element of type `elem` be cast to `to`?
    fn element_casts(&mut self, elem: TyId, to: TyId, span: Span) -> bool {
        self.trial(|cx| {
            let v = cx.declare_element(ELEMENT, elem, span);
            let before = cx.cx.diags.len();
            let h = cx.cast_element(&v, elem, to);
            (cx.cx.diags.len() == before && h.ty == to).then_some(())
        })
        .is_some()
    }

    /// The type the guard `callback` narrows an element of type `elem` to; `None` when it is no
    /// guard, or narrows nothing.
    fn guard_type(&mut self, callback: &ast::Expr, elem: TyId) -> Option<TyId> {
        if !self.narrows(elem) {
            return None;
        }
        let callback = strip_parens(callback);
        let to = match &callback.kind {
            ast::ExprKind::Arrow {
                ret: None,
                is_async: false,
                params,
                body,
                ..
            } => self.tested_type(params.first()?, body, elem)?,
            ast::ExprKind::Arrow { .. } => match arrow_guard(callback)? {
                (ty, 0) => self.resolve_quiet(ty)?,
                _ => return None,
            },
            _ => match self.guard_of(callback) {
                Some((Some(t), 0)) => t,
                Some(_) => return None,
                None => self.generic_guard(callback, elem)?,
            },
        };
        let to = self.kept_as(elem, to)?;
        let ty = &self.cx.ty;
        let none = to == elem || ty.is_bottom(to) || ty.has_error(to);
        // As TypeScript's `filter<S extends T>`.
        (!none && self.converts_to(to, elem)).then_some(to)
    }

    /// The type the elements of type `elem` that a guard for `to` lets through keep. In a union
    /// it is that of every member a value of which is a `to`, as TypeScript has it: `(e): e is
    /// File => "size" in e` is right to let a `{ size: number; name: string }` through, which
    /// stays what it is. `None` when the elements are objects that would be copied to be a `to`.
    fn kept_as(&mut self, elem: TyId, to: TyId) -> Option<TyId> {
        if self.cx.dynamic(elem).is_some() {
            return Some(to);
        }
        let (nothing, core) = (self.cx.ty.nothing_of(to), self.cx.ty.core(to));
        let core = core.unwrap_or(to);
        let whole = self.cx.ty.core(elem).unwrap_or(elem);
        let members = self.cx.union_members(whole).unwrap_or_else(|| vec![whole]);
        let mut kept = vec![];
        for m in members {
            if self.predicate_covers(m, core) {
                kept.push(m);
            }
        }
        let span = Span::default();
        let union = match kept.as_slice() {
            [] => None,
            [one] => Some(*one),
            _ => Some(self.cx.union_of(&kept, false, span)),
        };
        match union.filter(|&u| self.predicate_covers(core, u)) {
            Some(u) => Some(match nothing {
                Some(n) => self.cx.ty.option_of(u, n),
                None => u,
            }),
            // A literal of a `string`, a subclass, a class of an interface: the same value.
            None => {
                let same = self.cx.primitive_only(core) || self.cx.class_of(core).is_some();
                same.then_some(to)
            }
        }
    }

    /// Can a value of type `t` be narrowed: a nullable, a union, a class, an interface
    /// or an `unknown`?
    fn narrows(&mut self, t: TyId) -> bool {
        self.cx.ty.core(t).is_some()
            || self.cx.union_def(t).is_some()
            || self.cx.class_of(t).is_some()
            || matches!(self.cx.ty.kind(t), TyKind::Dyn(..))
            || self.cx.dynamic(t) == Some(crate::any::Dynamic::Unknown)
    }

    /// The type of the predicate of the generic function `f` for an element of type `elem`:
    /// what the type arguments of the call `f(element)` make it.
    fn generic_guard(&mut self, f: &ast::Expr, elem: TyId) -> Option<TyId> {
        let (d, ty) = self.generic_predicate(f)?;
        self.trial(|cx| {
            let arg = cx.declare_element(ELEMENT, elem, f.span);
            let call = cx.call(f, &[], &[arg], false, None, f.span);
            match call.kind {
                H::Call {
                    callee: hir::Callee::Def(c, targs),
                    ..
                } if c == d => Some(cx.cx.subst(ty, &targs)),
                _ => None,
            }
        })
    }

    /// The type an arrow `(p) => body` narrows its parameter of type `elem` to when its body is
    /// a test that holds for exactly the values of that type.
    fn tested_type(
        &mut self,
        p: &ast::ArrowParam,
        body: &ast::ArrowBody,
        elem: TyId,
    ) -> Option<TyId> {
        if p.rest || p.default.is_some() || p.pattern.is_some() {
            return None;
        }
        let test = match body {
            ast::ArrowBody::Expr(e) => &**e,
            ast::ArrowBody::Block(b) => match b.stmts.as_slice() {
                [ast::Stmt {
                    kind: ast::StmtKind::Return(Some(e)),
                    ..
                }] => e,
                _ => return None,
            },
        };
        let mut assigned = Assigned::default();
        assigned_in_expr(test, &mut assigned);
        if !may_test(test) || assigned.contains_key(p.name.name.as_str()) {
            return None;
        }
        if let Some(t) = &p.ty {
            if self.resolve_quiet(t)? != elem {
                return None;
            }
        }
        self.trial(|cx| {
            let x = cx.declare_element(&p.name.name, elem, p.name.span);
            let outer = cx.cx.trying_guards(true);
            let told = cx.tells_apart(test, &x);
            cx.cx.trying_guards(outer);
            told.map(|()| cx.type_now(&x))
        })
    }

    /// Narrows `x` to what it is when `test` is true, `None` when a value of that type may fail
    /// the test.
    fn tells_apart(&mut self, test: &ast::Expr, x: &ast::Expr) -> Option<()> {
        match &test.kind {
            ast::ExprKind::Paren(e) => return self.tells_apart(e, x),
            ast::ExprKind::Binary {
                op: ast::BinaryOp::And,
                lhs,
                rhs,
            } => {
                self.tells_apart(lhs, x)?;
                return self.tells_apart(rhs, x);
            }
            _ => {}
        }
        let (when_true, when_false) = self.narrowing(test);
        let known = splits(test, x);
        if !known {
            let state = self.narrow_state();
            when_false.iter().for_each(|f| self.narrow(f));
            let failing = self.type_now(x);
            self.restore_narrowing(&state);
            when_true.iter().for_each(|f| self.narrow(f));
            let passing = self.type_now(x);
            return self.no_common_part(passing, failing).then_some(());
        }
        when_true.iter().for_each(|f| self.narrow(f));
        (!when_true.is_empty()).then_some(())
    }

    /// Is no member of the union (or nothing) `a` one of `b`?
    fn no_common_part(&mut self, a: TyId, b: TyId) -> bool {
        let nothings = |cx: &Self, t: TyId| {
            let n = cx.cx.ty.nothing_of(t);
            n.map_or((false, false), |n| (n.has_null(), n.has_undefined()))
        };
        let ((an, au), (bn, bu)) = (nothings(self, a), nothings(self, b));
        if (an && bn) || (au && bu) {
            return false;
        }
        let parts = |cx: &mut Self, t: TyId| {
            let t = cx.cx.ty.core(t).unwrap_or(t);
            cx.cx.union_members(t).unwrap_or_else(|| vec![t])
        };
        let (a, b) = (parts(self, a), parts(self, b));
        !a.iter().any(|t| b.contains(t))
    }

    /// The type of the variable `x` as narrowed here: also the union of the members left, and
    /// the subclass, where a read of it gives the declared type.
    fn type_now(&mut self, x: &ast::Expr) -> TyId {
        let read = self.expr(x, None, Want::Borrow).ty;
        let Some(l) = self.named_local(x) else {
            return read;
        };
        let declared = self.local_ty(l);
        if self.cx.dynamic(declared).is_some() {
            return read;
        }
        let mut t = self.cx.ty.core(declared).unwrap_or(declared);
        if let (Some(members), Some(left)) = (self.cx.union_members(t), self.allowed_members(l)) {
            let left: Vec<TyId> = left.iter().map(|&v| members[v as usize]).collect();
            t = match left.as_slice() {
                [] => self.cx.ty.never,
                [one] => *one,
                _ => self.cx.union_of(&left, false, x.span),
            };
        }
        if let Some(c) = self.narrowed_class(l) {
            // An instance: no `null`.
            return c;
        }
        let nothing = match self.cx.ty.nothing_of(declared) {
            Some(_) if self.is_narrowed(l) => None,
            Some(Nothing::Both) if self.excludes(l, Nothing::Null) => Some(Nothing::Undefined),
            Some(Nothing::Both) if self.excludes(l, Nothing::Undefined) => Some(Nothing::Null),
            n => n,
        };
        match nothing {
            Some(n) => self.cx.ty.option_of(t, n),
            None => t,
        }
    }

    /// A hidden variable `name` of type `ty`, in the innermost scope.
    fn declare_element(&mut self, name: &str, ty: TyId, span: Span) -> ast::Expr {
        let name = ast::Ident {
            name: name.into(),
            span,
        };
        self.declare_local(&name, ty, LocalKind::Const);
        synth(ast::ExprKind::Ident(name), span)
    }

    /// What `check` finds in a scope of its own, leaving nothing of it behind.
    fn trial<R>(&mut self, check: impl FnOnce(&mut Self) -> Option<R>) -> Option<R> {
        let (mark, frames) = (Mark::here(self.cx), self.trial_frames());
        self.push_scope();
        let found = check(self);
        mark.rollback(self.cx);
        self.restore_trial_frames(frames);
        found
    }
}

/// The element type of the array the call `h` of an array's method is made on.
fn array_elem_of(cx: &FnCx, h: &hir::Expr) -> Option<TyId> {
    match &h.kind {
        H::Call { args, .. } => cx.cx.ty.array_elem(args.first()?.ty),
        H::Block(b) => array_elem_of(cx, b.value.as_deref()?),
        _ => None,
    }
}

/// May `e` be a test that narrows?
fn may_test(e: &ast::Expr) -> bool {
    match &e.kind {
        ast::ExprKind::Paren(e) => may_test(e),
        ast::ExprKind::Unary { op, .. } => *op == ast::UnaryOp::Not,
        ast::ExprKind::Binary { op, lhs, rhs } => match op {
            ast::BinaryOp::And | ast::BinaryOp::Or => may_test(lhs) && may_test(rhs),
            _ => matches!(
                op,
                ast::BinaryOp::Eq
                    | ast::BinaryOp::NotEq
                    | ast::BinaryOp::StrictEq
                    | ast::BinaryOp::StrictNotEq
                    | ast::BinaryOp::In
            ),
        },
        ast::ExprKind::InstanceOf { .. } | ast::ExprKind::Call { .. } => true,
        _ => false,
    }
}

/// Is `test` one that a value's type decides, so that no value of the type it narrows `x` to
/// fails it: a comparison with `null` or `undefined`, `typeof`, `instanceof`, or a guard?
fn splits(test: &ast::Expr, x: &ast::Expr) -> bool {
    let is_x = |e: &ast::Expr| match (&strip_parens(e).kind, &x.kind) {
        (ast::ExprKind::Ident(a), ast::ExprKind::Ident(b)) => a.name == b.name,
        _ => false,
    };
    match &test.kind {
        ast::ExprKind::Paren(e) => splits(e, x),
        ast::ExprKind::Unary {
            op: ast::UnaryOp::Not,
            expr,
        } => splits(expr, x),
        ast::ExprKind::Binary {
            op:
                ast::BinaryOp::Eq
                | ast::BinaryOp::NotEq
                | ast::BinaryOp::StrictEq
                | ast::BinaryOp::StrictNotEq,
            lhs,
            rhs,
        } => {
            (is_x(lhs) && nothing_word(rhs).is_some())
                || (nothing_word(lhs).is_some() && is_x(rhs))
                || typeof_compare(lhs, rhs).is_some_and(|(e, _)| is_x(e))
        }
        ast::ExprKind::InstanceOf { expr, .. } => is_x(expr),
        // The facts of a call are a guard's.
        ast::ExprKind::Call { args, .. } => args.iter().any(is_x),
        _ => false,
    }
}
