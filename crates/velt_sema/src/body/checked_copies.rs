//! Where a narrowed value that a call may have changed reads as its payload, and untyped copies
//! of one (#1280).
//!
//! A module variable (`global_narrow`) or a field path (`field_narrow`, also `r[k]`) that a
//! null check narrowed may be set to `null` by any call before a read, which TypeScript ignores.
//! Such a read is the payload, checked where it happens, only where the payload is needed: as a
//! receiver (`x.m()`, `x.f = v`), a callee, an operand of arithmetic or a comparison
//! (`n + 1`, `n > 2`; `+` with a string converts it as it is), a spread (`...xs`), a value of a
//! type that does not take the value as it is (`use(x)` with `a: Foo`, `return x`), or what a
//! write goes through. Everywhere else (`console.log(x)`, a template, `x === y`, `"a" + x`, a
//! `Foo | null | undefined` or `Base | null` parameter, an untyped object or array element) the
//! value is read as it is, so a program that reads it after a call cleared it sees `null`, as
//! in JavaScript.
//!
//! An untyped `let c = x` / `const c = x` of such a value is a *checked copy*: `c` has the
//! nullable type and the narrowing of `x`, and its reads follow the same rule, checked where the
//! payload is needed (`c.n` stops with a `TypeError` where JavaScript throws one, `console.log(c)`
//! prints `null`). A copy of a field `typeof` narrowed to one member has the union type,
//! narrowed to that member, and its member reads are checked (`checked_member_read`). A closure
//! that captures a copy checks its reads too, and a copy of a copy is one too.

use velt_common::Span;
use velt_syntax::ast;

use super::frame::Frame;
use super::narrow::Fact;
use super::switch::cases::strip_parens;
use super::{FnCx, Want};
use crate::any::Dynamic;
use crate::hir::{self, ExprKind as H, LocalId, TyId};

impl FnCx<'_, '_> {
    /// Does the read at `span` (expected type `exp`) need the payload of a narrowed value of
    /// type `raw` (where a `raw` is expected, the value as it is will do)?
    pub(crate) fn needs_payload(
        &mut self,
        span: Span,
        exp: Option<TyId>,
        want: Want,
        taken: bool,
        raw: TyId,
    ) -> bool {
        if self.raw_read == Some(span) || self.as_is_spans.contains(&span) {
            return false;
        }
        if want == Want::BorrowMut || self.payload_spans.contains(&span) {
            return true;
        }
        // With `taken` (a field path of a local, which was always its payload before), a read
        // where no type is expected is the payload (`const { n } = o.f`, `"n" in o.f`), except
        // in the positions that use the value as it is (`as_is_spans`: a log argument, a
        // template, a string `+`; a test is a `raw_read`).
        if taken && exp.is_none() {
            return true;
        }
        // A `C | undefined` narrowed where a `C` is expected, `C` a type parameter.
        if exp.is_some_and(|t| t != raw && self.cx.ty.core(raw) == Some(t)) {
            return true;
        }
        // An `object` or a `Function` holds no nothing, nor a primitive member of a union.
        let object = exp.filter(|&t| {
            let d = self.cx.dynamic(t);
            matches!(d, Some(Dynamic::Object | Dynamic::Function))
        });
        if let Some(t) = object {
            return self.cx.dynamic(raw).is_none() && !self.fits_as_is(raw, t);
        }
        exp.is_some_and(|t| {
            self.cx.dynamic(t).is_none()
                && !matches!(self.cx.ty.kind(t), hir::TyKind::Param(_))
                && !self.fits_as_is(raw, t)
        })
    }

    /// Does a value of type `raw` fit where a `t` is expected as it is: `t` has the nothings of
    /// `raw` (`Box | null` where a `Box | null | undefined` or a `Base | null` is expected) and
    /// each of its value's members converts to `t`'s value (`string | number` where a `string |
    /// number | null` is, `S1 | S2` subclasses where a `Base | null` is)?
    pub(super) fn fits_as_is(&mut self, raw: TyId, t: TyId) -> bool {
        if raw == t {
            return true;
        }
        let covered = match (self.cx.ty.nothing_of(raw), self.cx.ty.nothing_of(t)) {
            (None, _) => true,
            (Some(_), None) => false,
            (Some(r), Some(n)) => n == r || n == hir::Nothing::Both,
        };
        let rc = self.cx.ty.core(raw).unwrap_or(raw);
        let tc = self.cx.ty.core(t).unwrap_or(t);
        let tm = self.cx.union_members(tc).unwrap_or_else(|| vec![tc]);
        let rm = self.cx.union_members(rc).unwrap_or_else(|| vec![rc]);
        // A nullable value of one type converts as it is (`Box | null` as a `Base | null`).
        let one = self.cx.ty.nothing_of(raw).is_some() && self.cx.union_members(rc).is_none();
        covered
            && (one
                || rm
                    .iter()
                    .all(|m| tm.contains(m) || self.converts_to(*m, tc)))
    }

    /// Is `e` a string for `+` (a string literal or template, a concatenation with one, or an
    /// expression whose value is a `string`): `+` with one converts the other operand as it
    /// is, `null` included.
    pub(crate) fn string_operand(&mut self, e: &ast::Expr) -> bool {
        let mut inner = e;
        while let ast::ExprKind::Paren(x) = &inner.kind {
            inner = x;
        }
        match &inner.kind {
            ast::ExprKind::Lit(ast::Lit::Str(_)) | ast::ExprKind::Template { .. } => true,
            ast::ExprKind::Lit(_) => false,
            ast::ExprKind::Binary {
                op: ast::BinaryOp::Add,
                lhs,
                rhs,
            } if self.string_operand(lhs) || self.string_operand(rhs) => true,
            ast::ExprKind::Cond { then, els, .. } => {
                self.string_operand(then) && self.string_operand(els)
            }
            _ => self.peek_ty(inner).is_some_and(|t| {
                let p = self.cx.ty.core(t).unwrap_or(t);
                self.cx.widened(p) == self.cx.ty.str_
            }),
        }
    }

    /// Is argument `e`, of parameter type `pty`, of a type parameter this call infers from it
    /// (no type argument, receiver or context fixed it, and no bound constrains it: a narrowed
    /// `D | null` passed for `T extends Node` is its payload, as TypeScript infers `T`)? It is passed as it is when the call's
    /// result `ret` does not mention the parameter (`JSON.stringify(x)`), or when it is a
    /// module variable or a field path of one, whose type main infers as it is too (`id(x)` is a
    /// `Box | null`); a field path of a local stays its payload (`Promise.reject(this.err)`), and so
    /// does a copy of an element.
    fn inferred_from_arg(
        &mut self,
        e: &ast::Expr,
        (pty, ret): (TyId, TyId),
        (given, context): (&[bool], &[Option<TyId>]),
        expected: TyId,
    ) -> bool {
        match self.cx.ty.kind(pty).clone() {
            hir::TyKind::Param(k) => {
                let mut in_ret = vec![];
                crate::types::collect_params(&self.cx.ty, ret, &mut in_ret);
                let open =
                    !in_ret.contains(&k) || self.as_is_source(e) && !self.names_element_copy(e);
                let k = k as usize;
                open && !given.get(k).copied().unwrap_or(true)
                    && context.get(k).is_none_or(Option::is_none)
            }
            _ => matches!(self.cx.ty.kind(expected), hir::TyKind::Param(_)),
        }
    }

    /// Argument `e` of a parameter of type `pty` (of a call returning `ret`), checked against
    /// `expected` (`inferred_from_arg`).
    pub(crate) fn param_arg(
        &mut self,
        e: &ast::Expr,
        sig: (TyId, TyId),
        slots: (&[bool], &[Option<TyId>]),
        (expected, want): (TyId, Want),
    ) -> hir::Expr {
        match self.inferred_from_arg(e, sig, slots, expected) {
            // `id(v)`: the result has the value's own type.
            true if self.result_names_param(sig) && self.asks_member(e) => {
                self.payload_expr(e, Some(expected), want)
            }
            true if self.result_names_param(sig) && self.cast_narrowed_source(e) => {
                self.as_is_expr(e, Some(expected), want)
            }
            true => self.generic_arg(e, expected, want),
            false => self.expr(e, Some(expected), want),
        }
    }

    /// Does the program need `e`, a path that a `switch` narrowed, as the members left
    /// (`id(o.shape).r`, `asked_guards`)?
    fn asks_member(&mut self, e: &ast::Expr) -> bool {
        self.switched_source(e) && self.cx.note_guard_call(strip_parens(e).span, None)
    }

    /// Is `e` a field path that a `switch` narrowed (`Frame::asserted_paths`)?
    fn switched_source(&mut self, e: &ast::Expr) -> bool {
        let token = self.existing_field_token(strip_parens(e));
        token.is_some_and(|t| self.f.asserted_paths.contains(&t))
    }

    /// Is `e` a copy of an element that another may have been moved to (`moved_elements`)? Its
    /// type is what the test left, as a field path's of a local is.
    pub(crate) fn names_element_copy(&mut self, e: &ast::Expr) -> bool {
        (self.named_local(super::switch::cases::strip_parens(e)))
            .is_some_and(|l| self.is_element_copy(l))
    }

    /// Is parameter type `pty` a type parameter that result type `ret` mentions?
    fn result_names_param(&self, (pty, ret): (TyId, TyId)) -> bool {
        let mut in_ret = vec![];
        crate::types::collect_params(&self.cx.ty, ret, &mut in_ret);
        matches!(self.cx.ty.kind(pty), hir::TyKind::Param(k) if in_ret.contains(k))
    }

    /// Is `e` a name or a field path that only a cast assigned to it narrowed
    /// (`cast_narrowed`)?
    pub(crate) fn cast_narrowed_source(&mut self, e: &ast::Expr) -> bool {
        let mut inner = e;
        while let ast::ExprKind::Paren(x) = &inner.kind {
            inner = x;
        }
        (self.narrowed_source(inner)).is_some_and(|t| self.cast_narrowed(t))
    }

    /// Argument `e` of a type parameter the call infers from it, as it is; a maybe-`undefined`
    /// value as its payload, as before (`JSON.stringify` of one is not supported).
    fn generic_arg(&mut self, e: &ast::Expr, expected: TyId, want: Want) -> hir::Expr {
        let h = self.as_is_expr(e, Some(expected), want);
        match self.cx.ty.nothing_of(h.ty) {
            Some(n) if n.has_undefined() => self.expr(e, Some(expected), want),
            _ => h,
        }
    }

    /// Does this function (or one it is in) hold a narrowing a call may break (`needs_payload`
    /// matters only then)?
    pub(crate) fn has_breakable_narrowing(&self) -> bool {
        !self.f.field_tokens.is_empty()
            || !self.f.global_tokens.is_empty()
            || std::iter::once(&self.f)
                .chain(self.outer.iter())
                .any(|f| !f.checked_copies.is_empty())
            || self.closure_narrowed()
    }

    /// Is some variable narrowed here, and does a closure assign some variable?
    fn closure_narrowed(&self) -> bool {
        let frames = || std::iter::once(&self.f).chain(self.outer.iter());
        frames().any(|f| !f.closure_assigned.is_empty())
            && frames().any(|f| f.scopes.iter().any(|s| !s.narrowed.is_empty()))
    }

    /// Is `e`, beside a `+` whose other operand a call may have cleared, a string
    /// (`string_operand`), also as the result of a call (`s + f()`), which is checked for its type
    /// and undone?
    pub(crate) fn text_operand(&mut self, e: &ast::Expr) -> bool {
        let mut inner = e;
        while let ast::ExprKind::Paren(x) = &inner.kind {
            inner = x;
        }
        if !matches!(
            inner.kind,
            ast::ExprKind::Call { .. } | ast::ExprKind::Await(_)
        ) {
            return self.string_operand(e);
        }
        let mark = super::recheck::Mark::here(self.cx);
        let frames = self.trial_frames();
        let t = self.expr(inner, None, Want::Borrow).ty;
        mark.rollback(self.cx);
        self.restore_trial_frames(frames);
        let p = self.cx.ty.core(t).unwrap_or(t);
        self.cx.widened(p) == self.cx.ty.str_
    }

    /// `e` checked where its value is used as it is (`s += x` on a string): a narrowed name or
    /// path is not taken as its payload, nor one that is a branch of it (`s += c ? x : "z"`).
    pub(crate) fn as_is_expr(&mut self, e: &ast::Expr, exp: Option<TyId>, want: Want) -> hir::Expr {
        let mut inner = e;
        while let ast::ExprKind::Paren(x) = &inner.kind {
            inner = x;
        }
        let outer = self.raw_read.replace(inner.span);
        let mark = self.as_is_spans.len();
        self.mark_value(e, true);
        let h = self.expr(e, exp, want);
        self.as_is_spans.truncate(mark);
        self.raw_read = outer;
        h
    }

    /// Mark the reads that give `e`'s value: `e` itself and the branches of `c ? a : b` (and,
    /// with `as_is`, of `a || b` and `a ?? b`), as used as they are (`as_is_spans`) or as
    /// payloads (`payload_spans`). The caller truncates the list.
    pub(crate) fn mark_value(&mut self, e: &ast::Expr, as_is: bool) {
        let mut inner = e;
        while let ast::ExprKind::Paren(x) = &inner.kind {
            inner = x;
        }
        // Only a name or a path reads a narrowed value (code a call is lowered to may reuse
        // the call's span).
        let path = matches!(
            inner.kind,
            ast::ExprKind::Ident(_) | ast::ExprKind::Member { .. } | ast::ExprKind::Index { .. }
        );
        match as_is {
            true if path
                || matches!(
                    inner.kind,
                    ast::ExprKind::NonNull(_) | ast::ExprKind::Await(_)
                ) =>
            {
                self.as_is_spans.push(inner.span)
            }
            false if path => self.payload_spans.push(inner.span),
            _ => {}
        }
        match &inner.kind {
            ast::ExprKind::Cond { then, els, .. } => {
                self.mark_value(then, as_is);
                self.mark_value(els, as_is);
            }
            ast::ExprKind::Binary {
                op: ast::BinaryOp::Or | ast::BinaryOp::Nullish,
                lhs,
                rhs,
            } if as_is => {
                self.mark_value(lhs, as_is);
                self.mark_value(rhs, as_is);
            }
            _ => {}
        }
    }

    /// `f` with `e`'s value, which `f` checks, used as it is: converted to a text or a truth value
    /// (`String(x)`), tested by `typeof`.
    pub(crate) fn used_as_is<R>(&mut self, e: &ast::Expr, f: impl FnOnce(&mut Self) -> R) -> R {
        let mark = self.as_is_spans.len();
        self.mark_value(e, true);
        let r = f(self);
        self.as_is_spans.truncate(mark);
        r
    }

    /// Mark `e`'s value, and what it holds as an object or array literal, as used as it is: a
    /// value only printed or written as JSON, whose type nothing sees.
    pub(crate) fn mark_shown(&mut self, e: &ast::Expr) {
        match &e.kind {
            ast::ExprKind::Paren(x) => self.mark_shown(x),
            ast::ExprKind::Array(items) => items.iter().for_each(|x| self.mark_shown(x)),
            ast::ExprKind::Object(props) => {
                for p in props {
                    match p {
                        ast::ObjectProp::KeyValue(_, x) => self.mark_shown(x),
                        ast::ObjectProp::Shorthand(id) => self.as_is_spans.push(id.span),
                        _ => {}
                    }
                }
            }
            _ => self.mark_value(e, true),
        }
    }

    /// May a read that gives `e`'s value (`mark_value`) read a narrowed value a call cleared?
    pub(crate) fn value_may_read_cleared(&mut self, e: &ast::Expr) -> bool {
        let mut inner = e;
        while let ast::ExprKind::Paren(x) = &inner.kind {
            inner = x;
        }
        match &inner.kind {
            ast::ExprKind::Cond { then, els, .. } => {
                self.value_may_read_cleared(then) || self.value_may_read_cleared(els)
            }
            ast::ExprKind::Binary {
                op: ast::BinaryOp::Or | ast::BinaryOp::Nullish,
                lhs,
                rhs,
            } => self.value_may_read_cleared(lhs) || self.value_may_read_cleared(rhs),
            ast::ExprKind::Await(p) => self.cleared_operand(p, false).is_some(),
            _ => self.may_read_cleared(inner),
        }
    }

    /// `e` checked where its value is printed or written into a template as it is: a field
    /// path of a local is not taken as its payload there either (`needs_payload`).
    /// In a program that can hold a view of a nothing (it has loaded `Proxy`), an optional chain
    /// printed there takes `undefined` (nothing_slot.rs): `console.log(f?.v)` on a slot holding one
    /// prints `undefined`, and no type the program sees changes. Elsewhere the chain keeps its own
    /// type, printed as it was.
    pub(crate) fn printed_expr(&mut self, e: &ast::Expr) -> hir::Expr {
        let h = self.shown_literal(e, |s| s.text_expr(e));
        self.missing_option(h)
    }

    /// `printed_expr` of a value written in text, where a missing `s[i]` stays one
    /// (`missing_text`).
    pub(crate) fn text_expr(&mut self, e: &ast::Expr) -> hir::Expr {
        let mut inner = e;
        while let ast::ExprKind::Paren(x) = &inner.kind {
            inner = x;
        }
        let outer = self.printed_arg.replace(inner.span);
        let h = self.printed_expr_in(e);
        self.printed_arg = outer;
        h
    }

    fn printed_expr_in(&mut self, e: &ast::Expr) -> hir::Expr {
        if let Some(h) = self.shown_cast_null(e, Self::printed_expr_in) {
            return h;
        }
        if !self.has_breakable_narrowing() {
            return self.chain_object(e, true, |s| s.expr(e, None, Want::Borrow));
        }
        let mark = self.as_is_spans.len();
        self.mark_shown(e);
        let h = self.chain_object(e, true, |s| s.expr(e, None, Want::Borrow));
        self.as_is_spans.truncate(mark);
        h
    }

    /// `f` with `e`'s value taken as a payload (`needs_payload`).
    pub(crate) fn with_payload<R>(&mut self, e: &ast::Expr, f: impl FnOnce(&mut Self) -> R) -> R {
        let mut inner = e;
        while let ast::ExprKind::Paren(x) = &inner.kind {
            inner = x;
        }
        self.with_payload_at(inner.span, f)
    }

    /// `f` with the read at `span` taken as a payload (a callee name).
    pub(crate) fn with_payload_at<R>(&mut self, span: Span, f: impl FnOnce(&mut Self) -> R) -> R {
        self.payload_spans.push(span);
        let r = f(self);
        self.payload_spans.pop();
        r
    }

    /// `e` checked as an operand whose payload is used (`n + 1`, `...xs`).
    pub(crate) fn payload_expr(
        &mut self,
        e: &ast::Expr,
        exp: Option<TyId>,
        want: Want,
    ) -> hir::Expr {
        self.with_payload(e, |s| s.expr(e, exp, want))
    }

    /// `object` evaluated as the receiver of a member access or call (a value of a type
    /// parameter bounded by a class as that class, `class_bound`; one bounded by a primitive as
    /// that primitive, `primitive_bound_value`).
    pub(crate) fn receiver_expr(&mut self, object: &ast::Expr) -> hir::Expr {
        let h = self.payload_expr(object, None, Want::Borrow);
        let h = self.as_class_bound(h);
        self.bound_operand(h)
    }

    /// The initializer `e` of an untyped `let` or `const` `name`: a narrowed module variable or
    /// field path is read as it is (the local is a checked copy, `note_checked_copy`). A hidden
    /// `#dN` that a pattern takes apart (`pattern_defaults`) holds the payload; an `#eN`, which a
    /// name of a pattern binds whole (`literal_patterns`), of a path a `switch` narrowed what that
    /// name would.
    pub(crate) fn copy_init(&mut self, e: &ast::Expr, name: &ast::Ident, want: Want) -> hir::Expr {
        let whole = name.name.starts_with("#e") && self.switched_source(e);
        if name.name.starts_with('#') && !whole {
            if !self.has_breakable_narrowing() || !self.may_read_cleared(e) {
                return self.expr(e, None, want);
            }
            // Another reference to the payload, which stays where it is (a module variable's
            // or a field's, not moved out of it).
            let h = self.payload_expr(e, None, Want::Borrow);
            let (ty, span) = (h.ty, h.span);
            return self.intrinsic(hir::Intrinsic::Share, vec![h], ty, span);
        }
        let mut inner = e;
        while let ast::ExprKind::Paren(x) = &inner.kind {
            inner = x;
        }
        let path = matches!(
            inner.kind,
            ast::ExprKind::Ident(_)
                | ast::ExprKind::Member {
                    optional: false,
                    ..
                }
                | ast::ExprKind::Index {
                    optional: false,
                    ..
                }
        );
        if let Some(h) = self.awaited_copy(e, want) {
            return h;
        }
        // A field path of a local stays its payload (`as_is_source`).
        let moves = (path.then(|| self.existing_field_token(inner)).flatten())
            .is_some_and(|t| self.element_may_move(t, inner.span));
        let narrowed =
            self.narrowed_source(inner).is_some() || moves && self.member_source(inner).is_some();
        // One that a test narrowed further (`instanceof`, a literal, a kind) stays that.
        let token = (self.existing_field_token(inner)).or_else(|| self.named_local(inner));
        let further = token.is_some_and(|t| {
            super::narrow::literal_facts::scope_known(&self.f.scopes, t).is_some()
                || self.allowed_members(t).is_some()
        });
        let copy = self.is_awaited_copy(inner);
        let whole = moves || copy && !further || self.as_is_source(inner);
        // But where something ran since the test that may have cleared it (`this.user = "ann";
        // this.logout(); const u = this.user`, #6847).
        let cleared = !whole
            && !copy
            && !further
            && path
            && narrowed
            && self.cleared_operand(inner, false).is_some()
            && !self.loses_facts(&name.name);
        if !path || !narrowed || !(whole || cleared) {
            if !path && self.only_shown(inner, name) {
                let mark = self.as_is_spans.len();
                self.mark_shown(inner);
                let h = self.expr(e, None, want);
                self.as_is_spans.truncate(mark);
                return h;
            }
            return self.expr(e, None, want);
        }
        // A function stays its payload (`const f = o.cb; f()`), as before.
        let callable = self
            .peek_ty(inner)
            .and_then(|t| self.cx.ty.opt_payload(t))
            .is_some_and(|p| {
                matches!(
                    self.cx.ty.kind(p),
                    hir::TyKind::Closure(_) | hir::TyKind::FnPtr { .. }
                )
            });
        if callable {
            return self.payload_expr(e, None, want);
        }
        let outer = self.raw_read.replace(inner.span);
        let h = self.expr(e, None, want);
        self.raw_read = outer;
        if cleared && self.cx.ty.opt_payload(h.ty).is_some() {
            self.note_cleared_copy(inner.span);
        }
        h
    }

    /// The untyped local `local`, just declared from `init`: a checked copy when `init` is a
    /// narrowed module variable or field path read as it is.
    pub(crate) fn note_checked_copy(
        &mut self,
        local: LocalId,
        untyped: bool,
        init: Option<&ast::Expr>,
    ) {
        let Some(init) = init.filter(|_| untyped) else {
            return;
        };
        let mut inner = init;
        while let ast::ExprKind::Paren(x) = &inner.kind {
            inner = x;
        }
        // `const r = await this.q`, or `const r = this.q`, where `q` was cleared after its test.
        if self.note_awaited_copy(local, inner) {
            self.f.checked_copies.insert(local);
            return self.narrow(&Fact::NonNull(local));
        }
        // `const c = xs[0]!` after a test of `xs[0]!.kind`.
        if let ast::ExprKind::NonNull(x) = &inner.kind {
            let token = self.existing_field_token(x);
            if !token.is_some_and(|t| self.f.asserted_paths.contains(&t)) {
                return;
            }
            inner = x;
        }
        // `const c = st.v` after `typeof st.v === "string"`: `c` holds the union, narrowed to
        // that member, whose reads are checked (`UnwrapVariant`).
        let nullable = self.cx.ty.opt_payload(self.local_ty(local)).is_some();
        let element = self.existing_field_token(inner);
        let source = element.or_else(|| self.named_local(inner));
        let asserted = source.is_some_and(|t| self.is_asserted(t));
        if !asserted && element.is_some_and(|t| self.element_may_move(t, inner.span)) {
            self.f.element_copies.insert(local);
        }
        if let Some(vs) = self.member_source(inner).filter(|_| !nullable) {
            self.f.checked_copies.insert(local);
            if asserted {
                self.f.asserted_paths.insert(local);
            }
            self.narrow(&Fact::Members(local, vs));
            return;
        }
        if !nullable {
            return;
        }
        let token = self.narrowed_source(inner);
        if token.is_some() {
            self.f.checked_copies.insert(local);
            self.narrow(&Fact::NonNull(local));
        }
    }

    /// The token of `inner` (a name or a field path) when a null test narrowed it and a call
    /// may have changed it since: a module variable, a variable a closure assigns, a field path.
    pub(crate) fn narrowed_source(&mut self, inner: &ast::Expr) -> Option<LocalId> {
        let token = match &inner.kind {
            // A variable a closure assigns is checked the same way (`closure_assigned`).
            ast::ExprKind::Ident(_) => match self.named_local(inner) {
                Some(l) if self.closure_assignment(l).is_some() || self.is_checked_copy(l) => {
                    Some(l)
                }
                Some(_) => None,
                None => self.existing_global_token(inner),
            },
            ast::ExprKind::Member {
                optional: false, ..
            }
            | ast::ExprKind::Index {
                optional: false, ..
            } => self.existing_field_token(inner),
            _ => None,
        };
        token.filter(|t| self.is_narrowed(*t))
    }

    /// The members a test or an assignment narrowed `inner` to, when it is a module variable, a field path
    /// of one or an `r[k]` (a field path of a local is read as its payload, as before).
    fn member_source(&mut self, inner: &ast::Expr) -> Option<Vec<u32>> {
        // A copy of a copy (`const d = c`), or of a module variable.
        if let ast::ExprKind::Ident(_) = &inner.kind {
            let copied = match self.named_local(inner) {
                Some(l) => Some(l).filter(|l| self.is_checked_copy(*l)),
                None => return self.narrowed_global_members(inner),
            }?;
            return self.allowed_members(copied).filter(|vs| !vs.is_empty());
        }
        if !matches!(
            inner.kind,
            ast::ExprKind::Member {
                optional: false,
                ..
            } | ast::ExprKind::Index {
                optional: false,
                ..
            }
        ) {
            return None;
        }
        let token = self.existing_field_token(inner)?;
        let (root, path) = self.token_path(token)?;
        let keyed = path.iter().any(|p| p.starts_with('\0'))
            || self.cast_narrowed(token)
            || self.element_may_move(token, inner.span);
        let module = keyed || self.token_global_ty(root).is_some();
        let vs = self.allowed_members(token)?;
        (module && vs.len() == 1).then_some(vs)
    }

    /// May `e` read a narrowed value that a call cleared (a module variable, a field path, an
    /// `r[k]`, a checked copy or a variable a closure assigns, narrowed here)?
    pub(crate) fn may_read_cleared(&mut self, e: &ast::Expr) -> bool {
        let mut inner = e;
        while let ast::ExprKind::Paren(x) = &inner.kind {
            inner = x;
        }
        if let ast::ExprKind::Ident(_) = &inner.kind {
            if let Some(l) = self.named_local(inner) {
                if self.is_checked_copy(l) {
                    return true;
                }
            }
        }
        self.narrowed_source(inner).is_some() || self.member_source(inner).is_some()
    }

    /// Is `e` a narrowed value read as it is where no type is expected (a module variable, a
    /// field path of one, an `r[k]`, a checked copy, a variable a closure assigns; not a field
    /// path of a local, which an untyped element reads as its payload)?
    pub(crate) fn as_is_source(&mut self, e: &ast::Expr) -> bool {
        let mut inner = e;
        while let ast::ExprKind::Paren(x) = &inner.kind {
            inner = x;
        }
        if self.is_awaited_copy(inner) || !self.may_read_cleared(inner) {
            return false;
        }
        let Some(token) = self.existing_field_token(inner) else {
            return true;
        };
        if self.cast_narrowed(token) {
            return true;
        }
        match self.token_path(token) {
            Some((root, path)) => {
                path.iter().any(|p| p.starts_with('\0')) || self.token_global_ty(root).is_some()
            }
            None => true,
        }
    }

    /// Is `value` a checked copy that a null test narrowed (`const b = st.b` after `if
    /// (st.b)`)? Its reads where the payload is needed are checked.
    pub(crate) fn narrowed_copy(&mut self, value: &ast::Expr) -> bool {
        let mut inner = value;
        while let ast::ExprKind::Paren(x) = &inner.kind {
            inner = x;
        }
        if !matches!(inner.kind, ast::ExprKind::Ident(_)) {
            return false;
        }
        match self.named_local(inner) {
            Some(l) => self.is_checked_copy(l) && self.is_narrowed(l),
            None => false,
        }
    }

    /// Is local `l` (of this frame, or the variable it captures) a checked copy?
    pub(crate) fn is_checked_copy(&self, l: LocalId) -> bool {
        self.captured_from(l, |f, l| f.checked_copies.contains(&l))
    }

    /// Is it a copy of an element (`moved_elements`)?
    fn is_element_copy(&self, l: LocalId) -> bool {
        self.captured_from(l, |f, l| f.element_copies.contains(&l))
    }

    /// Does `is` hold for local `l` of this frame, or for a variable it captures, in its frame?
    fn captured_from(&self, l: LocalId, is: impl Fn(&Frame, LocalId) -> bool) -> bool {
        let mut l = l;
        for f in std::iter::once(&self.f).chain(self.outer.iter().rev()) {
            if is(f, l) {
                return true;
            }
            match f.captures.iter().find(|c| c.inner == l) {
                Some(c) => l = c.outer,
                None => return false,
            }
        }
        false
    }

    /// The member `m` (variant `variant`) of checked copy `l` that a `typeof` test narrowed it
    /// to, checked: `match (l) { M(v) => v, _ => panic }` (a call may have changed the field
    /// it was copied from before the copy).
    pub(crate) fn checked_member_read(
        &mut self,
        l: LocalId,
        variant: u32,
        m: TyId,
        span: Span,
    ) -> hir::Expr {
        use hir::PatKind as P;
        let ty = self.local_ty(l);
        let def = self
            .cx
            .union_def(ty)
            .map(|(d, _)| d)
            .expect("ICE: a checked copy narrowed to a member is a union");
        let scrutinee = self.mk(H::Local(l, hir::UseMode::Borrow), ty, span);
        let (sub, value) = if self.cx.lit_value(m).is_some() {
            (self.pat(P::Wildcard, m, span), self.lit_const(m, span))
        } else {
            let mode = match self.cx.is_copy(m) {
                true => hir::UseMode::Copy,
                false => hir::UseMode::Borrow,
            };
            let b = self.new_local("<checked member>", m, false, span, super::LocalKind::Bind);
            let value = self.mk(H::Local(b, mode), m, span);
            (self.pat(P::Binding(b, mode), m, span), value)
        };
        let name = self.f.locals[l.0 as usize].name.clone();
        let msg = format!(
            "TypeError: `{name}` was copied from a checked value, but it is a value of another type"
        );
        let msg = self.str_lit(&msg, span);
        let never = self.cx.ty.never;
        let fail = self.intrinsic(hir::Intrinsic::Panic, vec![msg], never, span);
        let args = vec![sub];
        let arms = vec![
            hir::Arm {
                pat: self.pat(P::Variant { def, variant, args }, ty, span),
                guard: None,
                body: value,
            },
            hir::Arm {
                pat: self.pat(P::Wildcard, ty, span),
                guard: None,
                body: fail,
            },
        ];
        let kind = H::Match {
            scrutinee: Box::new(scrutinee),
            arms,
        };
        self.mk(kind, m, span)
    }

    /// A read of checked copy `l` (or one `cast_narrowed`, or that a closure assigns) that does not need its payload: the value as it is.
    pub(crate) fn checked_copy_read(
        &mut self,
        l: LocalId,
        exp: Option<TyId>,
        want: Want,
        span: Span,
    ) -> Option<hir::Expr> {
        let copy = self.is_checked_copy(l) || self.cast_narrowed(l);
        if !copy && self.closure_assignment(l).is_none()
            || !(self.is_narrowed(l) || self.allowed_members(l).is_some())
        {
            return None;
        }
        // A variable a closure assigns is its payload where no type is expected, as a field path; so is
        // a copy of an element (`moved_elements`).
        let element = self.is_element_copy(l) || self.is_awaited_local(l);
        let generic = |t: TyId| matches!(self.cx.ty.kind(t), hir::TyKind::Param(_));
        let as_is = self.raw_read == Some(span) || self.as_is_spans.contains(&span);
        // The receiver of a shared read is taken as it is (`global_narrow::member_receiver`).
        let shared = self.shared_receivers.contains(&span);
        if !shared
            && ((!copy || element) && !as_is && exp.is_some_and(generic)
                || self.needs_payload(span, exp, want, !copy || element, self.local_ty(l)))
        {
            return None;
        }
        let ty = self.local_ty(l);
        let mode = self.use_mode(ty, want);
        Some(self.mk(H::Local(l, mode), ty, span))
    }
}
