//! A `null` in a value held as `any` that is cast to `T | undefined` (#5572):
//! `held.parent as Node | undefined`. TypeScript lets it through, and Node goes on with the
//! `null`. A `T | undefined` holds no `null`, so the cast stops with a `TypeError`, except where
//! the program can go on as Node does.
//!
//! A variable the cast initializes takes the `null`: its value is `undefined`, and next to it, in
//! the same scope, a hidden `v#null` says whether it was `null`. The variable's type and what
//! tests narrow it to are those of any other `T | undefined`, and a read of it stops with the
//! cast's `TypeError` when it holds a `null`, except in the places below.
//!
//! **The places that take a `null`**, of the cast itself or of such a variable (all others stop):
//!
//! | place | gives | here |
//! |---|---|---|
//! | `=== null`, `=== undefined`, `===` another value | what Node gives | `cast_null_compare`, `cast_null_eq` |
//! | `typeof` | `"object"` | `or_cast_null` |
//! | `switch` on it, or on its `typeof` | the case Node takes | `body/switch/cases.rs` |
//! | `instanceof` | `false` | `cast_null_instance` |
//! | truthiness, `== null`, `??`, `\|\|`, `?.`, the left of `&&` in a condition | what Node gives | `null_tested` |
//! | `console.log`, a template, `String()`, string `+` | `null` | `shown_cast_null` |
//! | converted to an `any`, `unknown` or `T \| null \| undefined` | the `null` | `or_cast_null` |
//! | `const w = v`, `v = <cast>` | `w`, `v` hold the `null` | `cast_null_decl`, `cast_null_assign` |
//! | a variable with a written type, a written result type, an assignment | `undefined` | `null_place` |
//! | a parameter of a function called by its name, with no default and not optional | `undefined` | `null_args` |
//!
//! In a program with proxies, where a cast between object types goes through `any`
//! (`comparable_cast`), all this holds of a `T | null` cast to `T | undefined` too
//! (`state.value as Cat | undefined`, #6287).
//!
//! After `v !== undefined` or `typeof v`, which a `null` passes, the reads of `v` as a `T` are
//! checked too (`null_kept`); after a test a `null` fails (`if (v)`, `v != null`) they need not be.

use velt_common::Span;
use velt_syntax::ast;

use super::object_builtins::strip_parens;
use super::setters::synth;
use crate::body::{FnCx, Frame, LocalId, Want};
use crate::hir::{self, ExprKind as H, Nothing, StmtKind as S, TyId};

/// The name of the hidden variable next to `name` (no source name holds a `#` there).
fn flag_name(name: &str) -> String {
    format!("{name}#null")
}

/// How the hidden variable holding a cast's operand is named.
const HELD: &str = "#cast";

fn ident(name: String, span: Span) -> ast::Expr {
    synth(ast::ExprKind::Ident(ast::Ident { name, span }), span)
}

fn boolean(b: bool, span: Span) -> ast::Expr {
    synth(ast::ExprKind::Lit(ast::Lit::Bool(b)), span)
}

/// Is `l` a variable of an enclosing function that frame `f` captures?
fn captured(f: &Frame, l: LocalId) -> bool {
    f.captures.iter().any(|c| c.inner == l)
}

impl FnCx<'_, '_> {
    /// `e` as the cast of a dynamic value to a `T | undefined` that may take its `null`: the
    /// operand and the type as written.
    fn cast_to_undefined<'e>(
        &mut self,
        e: &'e ast::Expr,
    ) -> Option<(&'e ast::Expr, &'e ast::TypeExpr)> {
        let ast::ExprKind::Cast { expr, ty } = &strip_parens(e).kind else {
            return None;
        };
        // One this module made (`split_cast`).
        let held = match &expr.kind {
            ast::ExprKind::NonNull(x) => &x.kind,
            k => k,
        };
        if matches!(held, ast::ExprKind::Ident(id) if id.name.starts_with(HELD)) {
            return None;
        }
        // Its errors are the cast's own check's to report.
        let diags = self.cx.diags.len();
        let target = self.resolve(ty);
        self.cx.diags.truncate(diags);
        self.takes_null(target).then_some(())?;
        let operand = self.remembered_type(expr)?;
        let null = self.cx.dynamic(operand).is_some()
            || self.object_or_null(operand)
                && self.viewable(self.cx.ty.core(target).unwrap_or(target));
        null.then_some((expr, ty))
    }

    /// Is `t` a `T | null` (or `T | null | undefined`) of an object type `T`?
    fn object_or_null(&mut self, t: TyId) -> bool {
        (self.cx.ty.nothing_of(t)).is_some_and(Nothing::has_null)
            && !self.cx.has_type_params(t)
            && (self.cx.ty.core(t))
                .is_some_and(|c| self.cx.dynamic(c).is_none() && self.object_members(c).is_some())
    }

    /// Is `t` a `T | undefined` whose `T` holds no `null` itself?
    fn takes_null(&self, t: TyId) -> bool {
        self.cx.ty.nothing_of(t) == Some(Nothing::Undefined)
            && (self.cx.ty.opt_payload(t)).is_some_and(|p| {
                self.cx.dynamic(p).is_none()
                    && !self.cx.has_type_params(p)
                    && !self.cx.ty.has_error(p)
            })
    }

    /// The hidden variable of the variable `e` names, when it has one: declared in the scope
    /// that declares the variable.
    fn null_flag(&self, e: &ast::Expr) -> Option<ast::Expr> {
        if !self.null_flags {
            return None;
        }
        let ast::ExprKind::Ident(id) = &strip_parens(e).kind else {
            return None;
        };
        let flag = flag_name(&id.name);
        let frames = std::iter::once(&self.f).chain(self.outer.iter().rev());
        for f in frames {
            for s in f.scopes.iter().rev() {
                match s.names.get(&id.name) {
                    Some(&l) if captured(f, l) => {}
                    Some(_) => {
                        return s.names.contains_key(&flag).then(|| ident(flag, id.span));
                    }
                    None => {}
                }
            }
        }
        None
    }

    /// The statements that evaluate the operand of `e`, a cast that may take a `null`, into a
    /// hidden variable, with the test whether it is `null` and the value of the cast.
    fn split_cast(
        &mut self,
        (operand, ty): (&ast::Expr, &ast::TypeExpr),
        span: Span,
        out: &mut Vec<hir::Stmt>,
    ) -> (ast::Expr, ast::Expr) {
        let name = ast::Ident {
            name: format!("{HELD}{}", self.f.locals.len()),
            span: operand.span,
        };
        let held = self.expr(operand, None, Want::Move);
        // A `T | null` that is no `null` is a `T`.
        let present = self.cx.ty.nothing_of(held.ty) == Some(Nothing::Null)
            && self.cx.dynamic(held.ty).is_none();
        self.hidden_local(name.clone(), held, false, out);
        let held = synth(ast::ExprKind::Ident(name), operand.span);
        let null = synth(ast::ExprKind::Lit(ast::Lit::Null), span);
        let test = synth(
            ast::ExprKind::Binary {
                op: ast::BinaryOp::StrictEq,
                lhs: Box::new(held.clone()),
                rhs: Box::new(null),
            },
            span,
        );
        let held = match present {
            true => synth(ast::ExprKind::NonNull(Box::new(held)), operand.span),
            false => held,
        };
        let cast = ast::ExprKind::Cast {
            expr: Box::new(held),
            ty: Box::new(ty.clone()),
        };
        (test, synth(cast, span))
    }

    /// `flag ? undefined : cast`.
    fn null_as_undefined(flag: ast::Expr, cast: ast::Expr, span: Span) -> ast::Expr {
        let kind = ast::ExprKind::Cond {
            cond: Box::new(flag),
            then: Box::new(synth(ast::ExprKind::Lit(ast::Lit::Undefined), span)),
            els: Box::new(cast),
        };
        synth(kind, span)
    }

    /// The untyped `const name = held.parent as T | undefined` (`simple_decl`): declared here
    /// (`true`) when the cast may take a `null`. One with a written type is a place for it.
    pub(crate) fn cast_null_let(
        &mut self,
        v: &ast::VarDecl,
        name: &ast::Ident,
        ann: Option<TyId>,
        span: Span,
        out: &mut Vec<hir::Stmt>,
    ) -> bool {
        let Some(e) = &v.init else {
            return false;
        };
        if ann.is_some() {
            self.null_place(e);
            return false;
        }
        let Some(init) = self.cast_null_decl(name, e, out) else {
            return false;
        };
        let v = ast::VarDecl {
            init: Some(init),
            ..v.clone()
        };
        self.simple_decl(&v, name, ann, span, out);
        true
    }

    /// `const v = <cast that may take a null>`, or `const v = w` of a variable that has a hidden
    /// one: declares `v`'s and gives the initializer to check instead, when it is another.
    fn cast_null_decl(
        &mut self,
        name: &ast::Ident,
        e: &ast::Expr,
        out: &mut Vec<hir::Stmt>,
    ) -> Option<ast::Expr> {
        if name.name.starts_with('#') {
            return None;
        }
        let bool_ = self.cx.ty.bool_;
        let flag = ast::Ident {
            name: flag_name(&name.name),
            span: name.span,
        };
        if let Some(of) = self.null_flag(e) {
            // A narrowed one is copied as its `T` (`cast_null_read`).
            if !(self.named_local(strip_parens(e))).is_some_and(|l| self.is_narrowed(l)) {
                let h = self.expr(&of, Some(bool_), Want::Move);
                self.hidden_local(flag, h, true, out);
                self.null_place(e);
            }
            return None;
        }
        let cast = self.cast_to_undefined(e)?;
        let (test, cast) = self.split_cast(cast, e.span, out);
        let h = self.expr(&test, Some(bool_), Want::Move);
        self.hidden_local(flag.clone(), h, true, out);
        self.null_flags = true;
        let flag = synth(ast::ExprKind::Ident(flag), e.span);
        Some(Self::null_as_undefined(flag, cast, e.span))
    }

    /// `target = value` (or `op=`). A variable with a hidden one takes whether `value` is a
    /// cast's `null`; `v ??= d` and `v ||= d` replace a `null`, and any other operator leaves one.
    /// Any other target takes `undefined` for it. `None` when nothing is to be done.
    pub(super) fn cast_null_assign(
        &mut self,
        op: Option<ast::BinaryOp>,
        target: &ast::Expr,
        value: &ast::Expr,
        as_value: bool,
        span: Span,
    ) -> Option<(hir::Expr, bool)> {
        if op.is_none() {
            self.null_place(value);
        }
        let flag = self.null_flag(target)?;
        let ast::ExprKind::Ident(id) = &strip_parens(target).kind else {
            return None;
        };
        if self.null_set.contains(&id.name) {
            return None;
        }
        use ast::BinaryOp as B;
        let mut lets = vec![];
        let test = match op {
            None => match self.cast_to_undefined(value) {
                Some(cast) => {
                    let (test, cast) = self.split_cast(cast, span, &mut lets);
                    let value = Self::null_as_undefined(flag.clone(), cast, span);
                    self.null_flag_set(&flag, &test, span, &mut lets);
                    let r = self.assign_null_set(&id.name, op, target, &value, as_value, span);
                    return Some((self.with_lets(lets, r.0), r.1));
                }
                None => self
                    .null_flag(value)
                    .unwrap_or_else(|| boolean(false, span)),
            },
            Some(B::Nullish | B::Or) => boolean(false, span),
            Some(_) => {
                return Some(self.assign_null_set(&id.name, op, target, value, as_value, span))
            }
        };
        // The value may read the variable as it was: what it holds is set after it.
        let (h, valued) = self.assign_null_set(&id.name, op, target, value, as_value, span);
        let unit = h.ty == self.cx.ty.unit;
        let kept = (!unit).then(|| {
            let l = self.new_local(
                "<assigned>",
                h.ty,
                false,
                span,
                crate::body::LocalKind::Temp,
            );
            (l, h.ty)
        });
        let kind = match kept {
            Some((local, _)) => S::Let {
                local,
                init: Some(h),
            },
            None => S::Expr(h),
        };
        lets.push(hir::Stmt { kind, span });
        self.null_flag_set(&flag, &test, span, &mut lets);
        let value = match kept {
            Some((l, ty)) => self.mk(H::Local(l, hir::UseMode::Move), ty, span),
            None => self.unit_expr(span),
        };
        Some((self.with_lets(lets, value), valued))
    }

    /// `flag = test;`.
    fn null_flag_set(
        &mut self,
        flag: &ast::Expr,
        test: &ast::Expr,
        span: Span,
        out: &mut Vec<hir::Stmt>,
    ) {
        let set = self.assign(None, flag, test, span);
        out.push(hir::Stmt {
            kind: S::Expr(set),
            span,
        });
    }

    /// The assignment itself, of a variable whose hidden one is set beside it.
    fn assign_null_set(
        &mut self,
        name: &str,
        op: Option<ast::BinaryOp>,
        target: &ast::Expr,
        value: &ast::Expr,
        as_value: bool,
        span: Span,
    ) -> (hir::Expr, bool) {
        self.null_set.push(name.to_string());
        let r = self.assign_as(op, target, value, as_value, span);
        self.null_set.pop();
        r
    }

    /// `e`, a variable with a hidden one or a cast that may take a `null`, where the program can
    /// tell a `null` from `undefined`: `null_is` when it is one, else what `other` gives for the
    /// value. `None` for any other expression.
    pub(crate) fn or_cast_null(
        &mut self,
        e: &ast::Expr,
        null_is: impl FnOnce(&mut Self) -> hir::Expr,
        other: impl FnOnce(&mut Self, &ast::Expr) -> hir::Expr,
    ) -> Option<hir::Expr> {
        if self.null_flag_read {
            return None;
        }
        let mut lets = vec![];
        let (test, value) = match self.null_flag(e) {
            Some(flag) => (flag, e.clone()),
            None => {
                let cast = self.cast_to_undefined(e)?;
                self.split_cast(cast, e.span, &mut lets)
            }
        };
        let bool_ = self.cx.ty.bool_;
        let cond = self.expr(&test, Some(bool_), Want::Move);
        let then = null_is(self);
        self.null_flag_read = true;
        let els = other(self, &value);
        self.null_flag_read = false;
        let (ty, span) = (els.ty, e.span);
        let kind = H::If {
            cond: Box::new(cond),
            then: Box::new(then),
            els: Box::new(els),
        };
        let h = self.mk(kind, ty, span);
        Some(self.with_lets(lets, h))
    }

    /// `other === null` or `other === undefined` (`word`, `null_compare`) where `other` may be the
    /// `null` of a cast.
    pub(super) fn cast_null_compare(
        &mut self,
        other: &ast::Expr,
        word: &str,
        strict: bool,
        is_eq: bool,
        span: Span,
    ) -> Option<hir::Expr> {
        if !strict {
            return None;
        }
        if word == "undefined" {
            self.note_null_kept(other);
        }
        let holds = (word == "null") == is_eq;
        let null_is = |s: &mut Self| s.bool_lit(holds, span);
        let test = |s: &mut Self, e: &ast::Expr| s.null_compare(e, word, strict, is_eq, span);
        self.or_cast_null(other, null_is, test)
    }

    /// `e`, a variable with a hidden one or a cast that may take a `null`, as it is in Node:
    /// `null_is ? null : e`, a `T | null | undefined`. `None` for any other expression.
    fn as_in_node(&mut self, e: &ast::Expr, lets: &mut Vec<hir::Stmt>) -> Option<ast::Expr> {
        if self.null_flag_read {
            return None;
        }
        let (test, value) = match self.null_flag(e) {
            Some(flag) => {
                self.null_place(e);
                (flag, e.clone())
            }
            None => {
                let cast = self.cast_to_undefined(e)?;
                self.split_cast(cast, e.span, lets)
            }
        };
        let kind = ast::ExprKind::Cond {
            cond: Box::new(test),
            then: Box::new(synth(ast::ExprKind::Lit(ast::Lit::Null), e.span)),
            els: Box::new(value),
        };
        Some(synth(kind, e.span))
    }

    /// `f` of `e` where its value is used as it is (printed, a part of a string, `String(e)`),
    /// with the `null` of a cast in its place. `None` for any other expression.
    pub(crate) fn shown_cast_null(
        &mut self,
        e: &ast::Expr,
        f: impl FnOnce(&mut Self, &ast::Expr) -> hir::Expr,
    ) -> Option<hir::Expr> {
        let mut lets = vec![];
        let e = self.as_in_node(e, &mut lets)?;
        let h = f(self, &e);
        Some(self.with_lets(lets, h))
    }

    /// `lhs === rhs` (`op`, without its strictness) where an operand may be the `null` of a cast, which is not
    /// an `undefined`. `None` when neither is.
    pub(super) fn cast_null_eq(
        &mut self,
        op: ast::BinaryOp,
        lhs: &ast::Expr,
        rhs: &ast::Expr,
        span: Span,
    ) -> Option<hir::Expr> {
        let literal = |e: &ast::Expr| matches!(strip_parens(e).kind, ast::ExprKind::Lit(_));
        if literal(lhs) || literal(rhs) {
            return None;
        }
        let mut lets = vec![];
        let l = self.as_in_node(lhs, &mut lets);
        // A cast on the right is evaluated after the left operand, in its place.
        let r = match strip_parens(rhs).kind {
            ast::ExprKind::Ident(_) => self.as_in_node(rhs, &mut lets),
            _ => None,
        };
        // The one that may be `null` first: its type is what the other is checked against.
        let (first, second) = match (l, r) {
            (Some(l), Some(r)) => (l, r),
            (Some(l), None) => (l, rhs.clone()),
            (None, Some(r)) => (r, lhs.clone()),
            (None, None) => return None,
        };
        let kind = ast::ExprKind::Binary {
            op: match op {
                ast::BinaryOp::Eq => ast::BinaryOp::StrictEq,
                _ => ast::BinaryOp::StrictNotEq,
            },
            lhs: Box::new(first),
            rhs: Box::new(second),
        };
        let h = self.expr(&synth(kind, span), None, Want::Borrow);
        Some(self.with_lets(lets, h))
    }

    /// `e instanceof ty` where `e` may be the `null` of a cast, which is no instance.
    pub(super) fn cast_null_instance(
        &mut self,
        e: &ast::Expr,
        ty: &ast::TypeExpr,
        span: Span,
    ) -> Option<hir::Expr> {
        let no = |s: &mut Self| s.bool_lit(false, span);
        self.or_cast_null(e, no, |s, e| s.instanceof(e, ty, span))
    }

    /// Is the value tested for `typeof` `tag` one whose `null` was asked first (`or_cast_null`) and
    /// has that tag? The test is no mistake then, when no member of the type has it.
    pub(super) fn cast_null_has(&self, tag: &str) -> bool {
        self.null_flag_read && tag == "object"
    }

    /// Is `e` a cast that may take a `null`?
    pub(crate) fn is_null_cast(&mut self, e: &ast::Expr) -> bool {
        !self.null_flag_read && self.cast_to_undefined(e).is_some()
    }

    /// Is `e` a variable that may hold the `null` of a cast?
    pub(crate) fn may_be_cast_null(&self, e: &ast::Expr) -> bool {
        !self.null_flag_read && self.null_flag(e).is_some()
    }

    /// `f` with the reads of variables with hidden ones as they are: it asks the hidden ones.
    fn null_sure(&mut self, f: impl FnOnce(&mut Self) -> hir::Expr) -> hir::Expr {
        let outer = std::mem::replace(&mut self.null_flag_read, true);
        let h = f(self);
        self.null_flag_read = outer;
        h
    }

    /// The program told `e`, a variable with a hidden one, apart from `undefined`
    /// (`v !== undefined`, `typeof v`), which a `null` passes.
    pub(crate) fn note_null_kept(&mut self, e: &ast::Expr) {
        if self.null_flag(e).is_some() {
            if let Some(l) = self.named_local(strip_parens(e)) {
                self.f.null_kept.insert(l);
            }
        }
    }

    /// May variable `l`, narrowed to its `T`, be `null` (`note_null_kept`)?
    fn is_null_kept(&self, l: LocalId) -> bool {
        let mut l = l;
        for f in std::iter::once(&self.f).chain(self.outer.iter().rev()) {
            if f.null_kept.contains(&l) {
                return true;
            }
            match f.captures.iter().find(|c| c.inner == l) {
                Some(c) => l = c.outer,
                None => return false,
            }
        }
        false
    }

    /// `e` is in a place that has `undefined` for a `null`: a written type's. Not a variable
    /// narrowed to its `T`, which the place takes as one.
    pub(crate) fn null_place(&mut self, e: &ast::Expr) {
        let narrowed = |s: &mut Self| {
            let l = s.named_local(strip_parens(e));
            l.is_some_and(|l| s.is_narrowed(l))
        };
        if !(self.null_flags && narrowed(self)) {
            self.takes_null_at(e);
        }
    }

    fn takes_null_at(&mut self, e: &ast::Expr) {
        let e = strip_parens(e);
        if self.null_flags || matches!(e.kind, ast::ExprKind::Cast { .. }) {
            self.null_ok.push(e.span);
        }
    }

    /// `e` is tested (`test_operand`): a `null` is as falsy and nullish as `undefined`. Not the
    /// left of a `&&` whose value is used, which is the `null` itself in Node.
    pub(crate) fn null_tested(&mut self, e: &ast::Expr) {
        // (`v &&= d` is checked as `v = v && d`, which leaves the hidden one as it is.)
        let set = matches!(&e.kind, ast::ExprKind::Ident(i) if self.null_set.contains(&i.name));
        if !std::mem::take(&mut self.null_kept_by_and) || set {
            self.takes_null_at(e);
        }
    }

    /// The arguments `args` of a call of `c` that give `undefined` for a `null`: those for a
    /// parameter of a function called by its name, with no default. (An optional one may have a
    /// default in the function a value or an overriding method is.) How long the list was.
    pub(super) fn null_args(&mut self, c: &super::args::Callable, args: &[ast::Expr]) -> usize {
        let before = self.null_ok.len();
        if c.what.starts_with("function `") {
            for (a, p) in args.iter().zip(&c.params) {
                if p.default.is_none() && self.cx.ty.nothing_of(p.ty) == Some(Nothing::Undefined) {
                    self.null_place(a);
                }
            }
        }
        before
    }

    /// Does the cast or name at `span` give `undefined` for a `null`?
    fn null_taken(&self, span: Span) -> bool {
        self.null_flag_read || self.null_ok.contains(&span)
    }

    /// A read of variable `l` that stops when it holds a `null`; `None` for one that takes it, or
    /// that can't be one.
    pub(crate) fn cast_null_read(
        &mut self,
        l: LocalId,
        want: Want,
        span: Span,
    ) -> Option<hir::Expr> {
        if !self.null_flags || want == Want::BorrowMut && !self.is_narrowed(l) {
            return None;
        }
        let name = ident(self.f.locals[l.0 as usize].name.clone(), span);
        let flag = self.null_flag(&name)?;
        if self.named_local(&name) != Some(l) || self.null_flag_read {
            return None;
        }
        let ty = self.local_ty(l);
        let narrowed = self.is_narrowed(l);
        if narrowed && !self.is_null_kept(l) {
            return None;
        }
        if self.null_taken(span) {
            // As it is, narrowed or not.
            let mode = self.use_mode(ty, want);
            return narrowed.then(|| self.mk(H::Local(l, mode), ty, span));
        }
        if want == Want::BorrowMut {
            return Some(self.checked_narrowed_read(l, ty, want, span));
        }
        let bool_ = self.cx.ty.bool_;
        let cond = self.expr(&flag, Some(bool_), Want::Move);
        let mut els = None;
        self.null_sure(|s| {
            let h = s.local_expr(l, Want::Borrow, span);
            els = Some(s.share_if_place(h));
            s.unit_expr(span)
        });
        let els = els?;
        let null = synth(ast::ExprKind::Lit(ast::Lit::Null), span);
        let any = self.any_ty()?;
        let null = self.expr_coerce(&null, any, Want::Move);
        let then = self.cast_dynamic(null, els.ty);
        let ty = els.ty;
        let kind = H::If {
            cond: Box::new(cond),
            then: Box::new(then),
            els: Box::new(els),
        };
        Some(self.mk(kind, ty, span))
    }

    /// `expr as ty` at `span` where a `null` is taken as `undefined`.
    pub(super) fn cast_null_value(
        &mut self,
        expr: &ast::Expr,
        ty: &ast::TypeExpr,
        span: Span,
    ) -> Option<hir::Expr> {
        if !self.null_ok.contains(&span) {
            return None;
        }
        let kind = ast::ExprKind::Cast {
            expr: Box::new(expr.clone()),
            ty: Box::new(ty.clone()),
        };
        let cast = synth(kind, span);
        let parts = self.cast_to_undefined(&cast)?;
        let mut lets = vec![];
        let (test, value) = self.split_cast(parts, span, &mut lets);
        let e = Self::null_as_undefined(test, value, span);
        let h = self.expr(&e, None, Want::Move);
        Some(self.with_lets(lets, h))
    }
}
