//! Type tests: `typeof x` (as a string, and compared with a tag: `typeof x === "string"`),
//! `x instanceof C`, and `x == literal` on a union value. On unions (and `U | null`) each test is
//! a `match` on the variant (and `null`) yielding a bool; on other types `typeof` is a constant.
//! The flow narrowing the same conditions imply is computed in `body::narrow`.
//!
//! `typeof` follows JS: every number type is `"number"`, `string`, `boolean`, closures
//! `"function"`, everything else (classes, structs, arrays, maps, `null`) `"object"`.
//! `instanceof` compares classes (type arguments are not written): a member matches when its
//! class is `C` or a subclass of `C`; a member of a base class of `C`, or an interface value,
//! is tested at run time (`expr::downcast`).

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use super::eval_effects::Effects;
use super::generic_instance::Tested;
use crate::body::places::quiet_place;
use crate::body::{FnCx, Want};
use crate::ctx::{Ctx, Item};
use crate::hir::{self, DefId, ExprKind as H, Nothing, PatKind as P, TyId, TyKind};
use crate::unions::TYPEOF_TAGS;

/// Result of checking `a == b` where one side is a literal.
pub(crate) enum LitEq {
    /// A union compared with a literal of one of its members: the finished test.
    Done(hir::Expr),
    /// Ordinary operands (checked, in source order).
    Operands(hir::Expr, hir::Expr),
}

impl FnCx<'_, '_> {
    /// `typeof e` as a string value.
    /// Is the place `s` a field of a value that may be a view (`Self::may_be_typed_proxy`), whose
    /// object may lack it or hold another type there? Then reading it is what checks it.
    fn read_through_view(&mut self, s: &hir::Expr) -> bool {
        let H::Field { base, .. } = &s.kind else {
            return false;
        };
        let t = self.cx.ty.core(base.ty).unwrap_or(base.ty);
        self.may_be_typed_proxy(t)
    }

    pub(crate) fn typeof_value(&mut self, operand: &ast::Expr, span: Span) -> hir::Expr {
        if let Some(h) = self.global_typeof_value(operand, span) {
            return h;
        }
        self.note_null_kept(operand);
        let object = |s: &mut Self| s.str_lit("object", span);
        if let Some(h) = self.or_cast_null(operand, object, |s, e| s.typeof_value(e, span)) {
            return h;
        }
        self.asks_for_element(operand);
        let s = self.used_as_is(operand, |s| s.type_test_operand(operand));
        if self.reject_ptr_typeof(&s) {
            return self.error_expr(span);
        }
        let s = self.param_as_any(s);
        let s = self.caught_as_any(s);
        let s = self.missing_option(s);
        self.unset_typeof(s, span)
    }

    /// `typeof` of the operand `s` (`typeof_value`, after its checks).
    pub(crate) fn typeof_of(&mut self, s: hir::Expr, span: Span) -> hir::Expr {
        let str_ = self.cx.ty.str_;
        let sty = s.ty;
        // A read narrowed to no member (`never`) stops before it has a type to name.
        if sty == self.cx.ty.never {
            return s;
        }
        if self.cx.ty.is_bottom(sty) {
            return self.bottom_operand(vec![], s, span);
        }
        if self.cx.dynamic(sty).is_some() {
            return self.intrinsic(hir::Intrinsic::AnyTypeof, vec![s], str_, span);
        }
        if self.cx.maybe_dynamic(sty) {
            // `any | null`: the `any` it is.
            if let Some(any) = self.any_ty() {
                let s = self.coerce(s, any);
                return self.intrinsic(hir::Intrinsic::AnyTypeof, vec![s], str_, span);
            }
        }
        let inner = self.cx.ty.core(sty).unwrap_or(sty);
        if self.may_hold_nothing(sty) && self.cx.typeof_tag(sty) == "object" {
            let held = s.clone();
            let tag = self.nothing_typeof(s, span);
            return self.or_if_undefined(&held, |cx| cx.str_lit("undefined", span), tag);
        }
        if inner == sty && self.cx.union_def(sty).is_none() {
            let tag = self.str_lit(self.cx.typeof_tag(sty), span);
            if quiet_place(&s)
                && !self.read_through_view(&s)
                && !crate::ctor_reads::kept_field_read(self.cx, &s)
            {
                // An array may be the `undefined` box of an unset field (maybe_undefined.rs).
                return self.or_if_undefined(&s, |cx| cx.str_lit("undefined", span), tag);
            }
            let stmt = hir::Stmt {
                kind: hir::StmtKind::Expr(s),
                span,
            };
            let block = hir::Block {
                stmts: vec![stmt],
                value: Some(Box::new(tag)),
                span,
            };
            return self.mk(H::Block(block), str_, span);
        }
        let mut arms = vec![];
        let mut nothings = self.nothing_arms(sty).into_iter();
        for (mut pat, t) in self.member_patterns(sty, span) {
            let none = match t.is_none().then(|| nothings.next()).flatten() {
                Some(Nothing::Undefined) => "undefined",
                _ => "object",
            };
            let body = self.member_typeof(&mut pat, t, none, span);
            arms.push(hir::Arm {
                pat,
                guard: None,
                body,
            });
        }
        arms.extend(self.typeof_view_arm(&s, inner == sty, span));
        let kind = H::Match {
            scrutinee: Box::new(s),
            arms,
        };
        let tag = self.mk(kind, str_, span);
        self.undefined_arm(tag, |s| s.str_lit("undefined", span))
    }

    /// `typeof s === tag` of the checked operand `s` (unset_tests.rs `typeof_test`).
    pub(crate) fn typeof_test_of(
        &mut self,
        s: hir::Expr,
        tag: &str,
        negate: bool,
        span: Span,
    ) -> hir::Expr {
        if tag != "object"
            && self.tests_caught(&s, &format!("`typeof` compared with \"{tag}\""), span)
        {
            return self.error_expr(span);
        }
        if self.cx.dynamic(s.ty).is_some() {
            let str_ = self.cx.ty.str_;
            let t = self.intrinsic(hir::Intrinsic::AnyTypeof, vec![s], str_, span);
            let want = self.str_lit(tag, span);
            let op = if negate {
                hir::BinOp::NotEq
            } else {
                hir::BinOp::Eq
            };
            let b = self.cx.ty.bool_;
            let kind = H::Binary {
                op,
                lhs: Box::new(t),
                rhs: Box::new(want),
            };
            return self.mk(kind, b, span);
        }
        // The nothing arm answers `"undefined"` for a `T | undefined` and `"object"` for a
        // `T | null`.
        let nothing = self.cx.ty.nothing_of(s.ty);
        if tag == "undefined" && nothing == Some(crate::hir::Nothing::Null) {
            // As for `=== undefined` (`null_compare`): its `null` may be JavaScript's `undefined`.
            let tn = self.cx.display(s.ty);
            self.cx.error(
                Diagnostic::error(
                    format!("`typeof` compared with \"undefined\" on a `{tn}` is not supported yet (#930)"),
                    span,
                )
                .with_note("its `null` may be JavaScript's `undefined` (an absent optional field, `Map.get`, `find`), which later phases of #930 give their own value")
                .with_note("to test for either, write `== null`"),
            );
            return self.error_expr(span);
        }
        let s = if TYPEOF_TAGS.contains(&tag) {
            match self.open_typeof_test(s, tag, negate, span) {
                Ok(h) => return h,
                Err(s) => s,
            }
        } else {
            s
        };
        if tag == "undefined" {
            let undef = |n: Nothing| n == Nothing::Undefined;
            let test = self.type_test(s, &|_: &Ctx, _: TyId| false, &undef, span);
            return self.negated(test.expr, negate, span);
        }
        if !TYPEOF_TAGS.contains(&tag) {
            let tags: Vec<String> = TYPEOF_TAGS.iter().map(|t| format!("\"{t}\"")).collect();
            self.cx.error(
                Diagnostic::error(format!("`typeof` never returns \"{tag}\""), span)
                    .with_note(format!("`typeof` returns one of {}", tags.join(", "))),
            );
            return self.error_expr(span);
        }
        let tested = s.ty;
        self.note_typeof_of(tested, span);
        let pred = |cx: &Ctx, t: TyId| cx.typeof_tag(t) == tag;
        let null_is_object = |n: Nothing| tag == "object" && n == Nothing::Null;
        let test = self.type_test(s, &pred, &null_is_object, span);
        if let Some(what) = test.never_msg.filter(|_| !self.cast_null_has(tag)) {
            let mut d = Diagnostic::error(
                format!("this `typeof` test is always false: no member of {what} is a \"{tag}\""),
                span,
            );
            // TypeScript accepts it. A value has fewer types where a `catch` always takes the error.
            // A value of an object type may be a function in Node, which one of Velt's isn't: a
            // test for it stays an error (#2655).
            let inner = self.cx.ty.core(tested).unwrap_or(tested);
            let members = self.cx.union_members(inner).unwrap_or_default();
            let unsure =
                tag == "function" && members.iter().any(|&t| self.cx.typeof_tag(t) == "object");
            if crate::throws::common::common().types && !unsure {
                d.severity = velt_common::Severity::Warning;
            }
            self.cx.error(d);
        }
        self.negated(test.expr, negate, span)
    }

    /// `#x in o` (an ES brand check): `o instanceof C`, `C` the class whose body declares `#x`
    /// (and this code is in). In JavaScript the two differ only through prototype changes and
    /// constructors returning another object, which Velt has neither of.
    pub(crate) fn private_in(&mut self, lhs: &ast::Expr, rhs: &ast::Expr, span: Span) -> hir::Expr {
        let class = self.brand_class(lhs, true);
        let s = self.expr(rhs, None, Want::Borrow);
        if self.cx.ty.is_bottom(s.ty) {
            return self.bottom_operand(vec![], s, span);
        }
        let Some(class) = class else {
            return self.error_expr(span);
        };
        if self.cx.ty.opt_payload(s.ty).is_some() {
            // TypeScript rejects it (TS18047), and JavaScript throws a `TypeError` for `null`.
            let tn = self.cx.display(s.ty);
            let note = match (&lhs.kind, &rhs.kind) {
                (ast::ExprKind::Ident(x), ast::ExprKind::Ident(o)) => format!(
                    "test it first: `{o} !== null && {x} in {o}`",
                    o = o.name,
                    x = x.name
                ),
                _ => "test that it is not null first".to_string(),
            };
            self.cx.error(
                Diagnostic::error(
                    format!("the right operand of `in` may be null: its type is `{tn}`"),
                    rhs.span,
                )
                .with_note(note),
            );
            return self.error_expr(span);
        }
        if let Some(p) = self.primitive_member(&s) {
            // TypeScript rejects it (TS2322: not assignable to `object`), and JavaScript throws
            // a `TypeError` for a primitive.
            let (tn, pn) = (self.cx.display(s.ty), self.cx.display(p));
            self.cx.error(
                Diagnostic::error(
                    format!("the right operand of `in` may be a primitive: its type is `{tn}`"),
                    rhs.span,
                )
                .with_note(format!(
                    "`in` needs an object; JavaScript throws a `TypeError` for a `{pn}`: narrow it to an object first"
                )),
            );
            return self.error_expr(span);
        }
        let s = match self.open_instance_test(s, Tested::Class(class), span) {
            Ok(test) => return test.unwrap_or_else(|| self.error_expr(span)),
            Err(s) => s,
        };
        if !self.testable_instance(s.ty) {
            let tn = self.cx.display(s.ty);
            self.cx.err(
                format!("the right operand of `in` must be an object: a class instance, an interface value or a union with class members, found `{tn}`"),
                rhs.span,
            );
            return self.error_expr(span);
        }
        self.class_test(s, class, span)
            .unwrap_or_else(|| self.error_expr(span))
    }

    /// The class `#x in …` tests for: the class whose body this is, which must declare `#x`
    /// (a field, method or accessor). `report`: errors for anything else.
    pub(crate) fn brand_class(&mut self, lhs: &ast::Expr, report: bool) -> Option<DefId> {
        let ast::ExprKind::Ident(id) = &lhs.kind else {
            return None;
        };
        let Some(owner) = self.name_owner(&id.name).filter(|_| id.is_private_name()) else {
            if report {
                self.cx
                    .err("private names are only allowed in class bodies", id.span);
            }
            return None;
        };
        let a = self.cx.adt(owner)?;
        let declared = a
            .fields
            .iter()
            .any(|f| f.name == id.name && f.private_to == Some(owner))
            || a.methods.contains_key(&id.name)
            || a.methods
                .contains_key(&crate::defs::member_key(&id.name, true));
        if !declared && report {
            let cn = a.name.clone();
            self.cx.err(
                format!("property `{}` does not exist on class `{cn}`", id.name),
                id.span,
            );
        }
        declared.then_some(owner)
    }

    /// A primitive member (string, number, boolean, ...) that union value `h` may hold here
    /// (members a narrowing ruled out don't count).
    pub(super) fn primitive_member(&mut self, h: &hir::Expr) -> Option<TyId> {
        let members = self.cx.union_members(h.ty)?;
        let allowed = self.typed_variants(h);
        let may_hold = |i: usize| allowed.as_ref().is_none_or(|vs| vs.contains(&(i as u32)));
        let members = members
            .into_iter()
            .enumerate()
            .filter(|(i, _)| may_hold(*i));
        members.map(|(_, m)| m).find(|m| {
            matches!(
                self.cx.ty.kind(*m),
                TyKind::Int(_)
                    | TyKind::Float(_)
                    | TyKind::Bool
                    | TyKind::Str
                    | TyKind::Symbol
                    | TyKind::Unit
                    | TyKind::Literal(_)
            )
        })
    }

    /// Can a value of type `t` be tested with `instanceof` (a class, an interface value or a
    /// union with class members)?
    fn testable_instance(&mut self, t: TyId) -> bool {
        let inner = self.cx.ty.core(t).unwrap_or(t);
        let candidates = self.cx.union_members(inner).unwrap_or_else(|| vec![inner]);
        candidates.iter().any(|t| {
            self.cx.class_of(*t).is_some() || matches!(self.cx.ty.kind(*t), TyKind::Dyn(..))
        })
    }

    /// `e instanceof C`.
    pub(crate) fn instanceof(
        &mut self,
        e: &ast::Expr,
        ty: &ast::TypeExpr,
        span: Span,
    ) -> hir::Expr {
        if let Some(h) = self
            .instanceof_value(e, ty, span)
            .or_else(|| self.shared_buffer_test(e, ty, span))
            .or_else(|| self.dom_instance_test(e, ty, span))
            .or_else(|| self.cast_null_instance(e, ty, span))
        {
            return h;
        }
        // `r instanceof C` of an awaited value that is a nothing is false (`await_cleared`).
        let s = match self.is_awaited_copy(e) {
            true => self.used_as_is(e, |s| s.type_test_operand(e)),
            false => self.type_test_operand(e),
        };
        // A branded class instance is tested as that instance (`crate::brands`).
        let s = self.unbrand(s);
        if self.is_promise_ctor(ty) {
            return self.promise_test(s, span);
        }
        if self.is_function_ctor(ty) {
            return self.function_test(s, span);
        }
        let Some(class) = self.instanceof_class(ty) else {
            return self.error_expr(span);
        };
        let sty = s.ty;
        if sty == self.cx.ty.error {
            return self.error_expr(span);
        }
        // A value that can't exist (the reason of a promise that never rejects) is no
        // instance. Error-set variables alone (the reason of a promise a function type written
        // without `throws` returns) are nothing as written: assumed empty until their sets are
        // known (`throws::vars`).
        let never = sty == self.cx.ty.never
            || self.cx.mentions_err_var(sty) && {
                let plain = self.cx.plain_type(sty);
                plain == self.cx.ty.never
            };
        // One with effects, a call that never returns (`boom() instanceof C`), is evaluated,
        // and the test never made (never_operand.rs).
        if sty == self.cx.ty.never && self.hir_effects(&s) == Effects::Writes {
            return self.bottom_operand(vec![], s, span);
        }
        if never {
            self.cx.assume_empty_in(sty);
            let b = self.cx.ty.bool_;
            return self.mk(H::Lit(hir::Lit::Bool(false)), b, span);
        }
        // A union with the traps' error-set variables is tested as written, the variables
        // assumed empty: when one is not, the program is checked again with its set.
        let s = match self.object_test(class, s, span) {
            Ok(test) => return test,
            Err(s) => self.without_trap_vars(s),
        };
        let s = match self.open_instance_test(s, Tested::Class(class), span) {
            Ok(test) => return test.unwrap_or_else(|| self.error_expr(span)),
            Err(s) => s,
        };
        let sty = s.ty;
        let inner = self.cx.ty.core(sty).unwrap_or(sty);
        let candidates = self.cx.union_members(inner).unwrap_or_else(|| vec![inner]);
        let testable = |t: &TyId| {
            self.cx.class_of(*t).is_some() || matches!(self.cx.ty.kind(*t), TyKind::Dyn(..))
        };
        if !candidates.iter().any(testable) {
            let tn = self.cx.display(sty);
            self.cx.err(
                format!("`instanceof` needs a class instance, an interface value or a union with class members, found `{tn}`"),
                e.span,
            );
            return self.error_expr(span);
        }
        let held = s.clone();
        match (self.class_test(s, class, span), &held.kind) {
            // A union's member may be the `undefined` of an unset field (maybe_undefined.rs).
            (Some(test), H::UnwrapVariant { .. }) => self.bool_if_undefined(&held, false, test),
            (test, _) => test.unwrap_or_else(|| self.error_expr(span)),
        }
    }

    /// `Promise` after `instanceof`, when no class of that name is in scope: the built-in
    /// promise type, which is not a class in Velt.
    pub(crate) fn is_promise_ctor(&self, ty: &ast::TypeExpr) -> bool {
        let ast::TypeExprKind::Named { path, args } = &ty.kind else {
            return false;
        };
        path.len() == 1
            && path[0].name == "Promise"
            && args.is_empty()
            && !self.env.params.contains(&path[0].name)
            && self.instanceof_class_quiet(ty).is_none()
    }

    pub(super) fn class_def_name(&self, d: DefId) -> String {
        self.cx.adt(d).map(|a| a.name.clone()).unwrap_or_default()
    }

    /// The class named after `instanceof` (reports errors).
    fn instanceof_class(&mut self, ty: &ast::TypeExpr) -> Option<DefId> {
        if let Some(d) = self.cx.qualified_class(ty) {
            return Some(d);
        }
        if let ast::TypeExprKind::Named { args, .. } = &ty.kind {
            if !args.is_empty() {
                self.cx.err(
                    "`instanceof` takes a class name without type arguments",
                    ty.span,
                );
                return None;
            }
        }
        if let Some(d) = self.instanceof_class_quiet(ty) {
            if let ast::TypeExprKind::Named { path, .. } = &ty.kind {
                self.cx.rec_item(path[0].span, Some(Item::Def(d)));
            }
            return Some(d);
        }
        let t = self.resolve(ty);
        if !self.cx.ty.is_bottom(t) {
            let tn = self.cx.display(t);
            self.cx.err(
                format!("`instanceof` needs a class, but `{tn}` is not one"),
                ty.span,
            );
        }
        None
    }

    /// The class named after `instanceof`, without diagnostics (for flow narrowing).
    pub(crate) fn instanceof_class_quiet(&self, ty: &ast::TypeExpr) -> Option<DefId> {
        // Generated code names a class it cannot import `__qualified<"<module>", "<name>">`.
        if let Some(d) = self.cx.qualified_class(ty) {
            return Some(d);
        }
        let ast::TypeExprKind::Named { path, .. } = &ty.kind else {
            return None;
        };
        if path.len() == 1 && self.env.params.contains(&path[0].name) {
            return None;
        }
        // `x instanceof globalThis.C`: the global class `C` (#4369).
        let item = (self.cx.lookup_path_at(self.module, path, ty.span))
            .or_else(|| self.cx.global_this_type(self.module, path));
        match item? {
            Item::Def(d)
                if self
                    .cx
                    .adt(d)
                    .is_some_and(|a| a.kind == hir::AdtKind::Class) =>
            {
                Some(d)
            }
            _ => None,
        }
    }

    /// `a == b` / `a != b` where exactly one side is a literal: a union on the other side is
    /// tested for that member and value.
    pub(crate) fn literal_eq(
        &mut self,
        lhs: &ast::Expr,
        rhs: &ast::Expr,
        negate: bool,
        span: Span,
    ) -> Option<LitEq> {
        use crate::body::narrow::literal_of;
        let (lit_first, lit) = match (literal_of(lhs), literal_of(rhs)) {
            (Some(l), None) => (true, l),
            (None, Some(l)) => (false, l),
            _ => return None,
        };
        let (lit_e, other_e) = if lit_first { (lhs, rhs) } else { (rhs, lhs) };
        let other = match self.discriminant_test(other_e, &lit, negate, span) {
            Ok(done) => return Some(LitEq::Done(done)),
            Err(Some(other)) => other,
            Err(None) => self.type_test_operand(other_e),
        };
        let inner = self.cx.ty.core(other.ty).unwrap_or(other.ty);
        if let Some(done) = self.impossible_literal(other_e, inner, &lit, span) {
            return Some(LitEq::Done(done));
        }
        if self.cx.union_def(inner).is_none() {
            // Beside an `f16`/`bf16`, the literal is an `f64`, and the comparison exact (#2049,
            // as `operands`): `w == 0.1` is false for any `f16` `w`, as in JS.
            let hint = match self.cx.ty.is_storage_float(other.ty) {
                true => Some(self.cx.ty.f64),
                false => (!self.cx.ty.is_bottom(other.ty)).then_some(other.ty),
            };
            let l = self.expr(lit_e, hint, Want::Borrow);
            return Some(if lit_first {
                LitEq::Operands(l, other)
            } else {
                LitEq::Operands(other, l)
            });
        }
        let test = self.union_lit_test(other, inner, &lit, lit_e.span, span);
        Some(LitEq::Done(self.negated(test, negate, span)))
    }

    /// `x == lit` where `x` has a literal type (a narrowed discriminant, a `"box"` parameter)
    /// that `lit` can never equal: an error like TypeScript's "no overlap" (TS2367), since the
    /// branch it guards would see `x` as `never`.
    fn impossible_literal(
        &mut self,
        other_e: &ast::Expr,
        inner: TyId,
        lit: &ast::SignedLit,
        span: Span,
    ) -> Option<hir::Expr> {
        use crate::literals::{display_lit, lit_matches};
        let v = self.cx.lit_value(inner)?;
        let same_kind = matches!(
            (&v, &lit.lit),
            (hir::LitValue::Str(_), ast::Lit::Str(_))
                | (hir::LitValue::Bool(_), ast::Lit::Bool(_))
                | (hir::LitValue::Int(..), ast::Lit::Int { .. })
        );
        if !same_kind || lit_matches(&v, lit) {
            return None;
        }
        self.cx.error(
            Diagnostic::error(
                format!(
                    "this comparison is always false: `{}` is not a possible value of `{}`",
                    super::discriminated::show_lit(lit),
                    crate::body::switch::cases::source_text(other_e)
                ),
                span,
            )
            .with_note(format!("possible values: {}", display_lit(&v))),
        );
        Some(self.error_expr(span))
    }

    /// `u == lit` on a union (or nullable union) value `s` with union part `inner`.
    fn union_lit_test(
        &mut self,
        s: hir::Expr,
        inner: TyId,
        lit: &ast::SignedLit,
        lit_span: Span,
        span: Span,
    ) -> hir::Expr {
        if let Some((mut p, _)) = self.number_lit_pat(inner, lit, lit_span, span) {
            if s.ty != inner {
                p = self.present_pat(p, s.ty, span);
            }
            return self.bool_match(s, Some(p), span);
        }
        let (v, m) = match self.lit_member(inner, lit) {
            Ok(x) => x,
            Err(msg) => {
                self.cx
                    .error(Diagnostic::error("mismatched types", lit_span).with_note(msg));
                return self.error_expr(span);
            }
        };
        let lit_pat = if self.cx.lit_value(m).is_some() {
            // A literal-type member is that one value.
            self.pat(P::Wildcard, m, lit_span)
        } else {
            let Some(l) = self.pat_lit(lit, m, lit_span) else {
                return self.error_expr(span);
            };
            self.pat(P::Lit(l), m, lit_span)
        };
        let Some((def, _)) = self.cx.union_def(inner) else {
            return self.error_expr(span);
        };
        let mut p = self.pat(
            P::Variant {
                def,
                variant: v,
                args: vec![lit_pat],
            },
            inner,
            span,
        );
        if s.ty != inner {
            p = self.present_pat(p, s.ty, span);
        }
        self.bool_match(s, Some(p), span)
    }

    /// `match (s) { <members satisfying pred> => true, _ => false }`.
    pub(super) fn type_test(
        &mut self,
        s: hir::Expr,
        pred: &dyn Fn(&Ctx, TyId) -> bool,
        nothing_matches: &dyn Fn(Nothing) -> bool,
        span: Span,
    ) -> TypeTest {
        let sty = s.ty;
        let inner = self.cx.ty.core(sty).unwrap_or(sty);
        let is_union = self.cx.union_def(inner).is_some();
        let mut alts = vec![];
        let mut nothings = self.nothing_arms(sty).into_iter();
        for (p, t) in self.member_patterns(sty, span) {
            let yes = match t {
                None => nothings.next().is_some_and(nothing_matches),
                Some(t) => pred(self.cx, t),
            };
            if yes {
                alts.push(p);
            }
        }
        let never_msg =
            (is_union && alts.is_empty()).then(|| format!("`{}`", self.cx.display(sty)));
        let yes = match alts.len() {
            0 => None,
            1 => alts.pop(),
            _ => Some(self.pat(P::Or(alts), sty, span)),
        };
        let expr = self.bool_match(s, yes, span);
        TypeTest { expr, never_msg }
    }

    /// Patterns for each possible member of `sty` (`None` type: the `null` pattern).
    pub(crate) fn member_patterns(
        &mut self,
        sty: TyId,
        span: Span,
    ) -> Vec<(hir::Pat, Option<TyId>)> {
        let (inner, nullable) = match self.present_payload(sty) {
            Some(p) => (p, true),
            None => (sty, false),
        };
        let mut out = vec![];
        // One arm per nothing, in `nothing_arms` order.
        for n in self.nothing_arms(sty) {
            out.push((self.one_nothing_pat(n, sty, span), None));
        }
        let parts: Vec<(hir::Pat, TyId)> = match self.cx.union_def(inner) {
            Some((def, _)) => {
                let members = self.cx.union_members(inner).unwrap_or_default();
                members
                    .iter()
                    .enumerate()
                    .map(|(v, m)| (self.variant_pat(def, v as u32, *m, inner, span), *m))
                    .collect()
            }
            None => vec![(self.pat(P::Wildcard, inner, span), inner)],
        };
        for (p, t) in parts {
            let p = if nullable {
                self.present_pat(p, sty, span)
            } else {
                p
            };
            out.push((p, Some(t)));
        }
        out
    }

    /// The nothings of `sty`, in the order `member_patterns` gives their arms.
    pub(crate) fn nothing_arms(&self, sty: TyId) -> Vec<Nothing> {
        match self.cx.ty.nothing_of(sty) {
            Some(Nothing::Both) => vec![Nothing::Undefined, Nothing::Null],
            Some(n) => vec![n],
            None => vec![],
        }
    }

    /// `Variant(_)` of union `u`.
    pub(crate) fn variant_pat(
        &self,
        def: DefId,
        v: u32,
        member: TyId,
        u: TyId,
        span: Span,
    ) -> hir::Pat {
        let wild = self.pat(P::Wildcard, member, span);
        self.pat(
            P::Variant {
                def,
                variant: v,
                args: vec![wild],
            },
            u,
            span,
        )
    }

    pub(crate) fn bool_match(
        &mut self,
        s: hir::Expr,
        yes: Option<hir::Pat>,
        span: Span,
    ) -> hir::Expr {
        let sty = s.ty;
        let b = self.cx.ty.bool_;
        let lit = |x: bool| hir::Expr {
            kind: H::Lit(hir::Lit::Bool(x)),
            ty: b,
            span,
        };
        let mut arms = vec![];
        if let Some(p) = yes {
            arms.push(hir::Arm {
                pat: p,
                guard: None,
                body: lit(true),
            });
        }
        arms.push(hir::Arm {
            pat: self.pat(P::Wildcard, sty, span),
            guard: None,
            body: lit(false),
        });
        let kind = H::Match {
            scrutinee: Box::new(s),
            arms,
        };
        self.mk(kind, b, span)
    }

    pub(super) fn negated(&self, e: hir::Expr, negate: bool, span: Span) -> hir::Expr {
        if !negate || self.cx.ty.is_bottom(e.ty) {
            return e;
        }
        let b = self.cx.ty.bool_;
        let kind = H::Unary {
            op: hir::UnOp::Not,
            expr: Box::new(e),
        };
        self.mk(kind, b, span)
    }

    /// Hint for using a member of a union (or nullable union) value without narrowing it.
    pub(crate) fn narrowing_note(&self, t: TyId) -> Option<String> {
        let inner = self.cx.ty.core(t).unwrap_or(t);
        self.cx.union_def(inner)?;
        Some(format!(
            "`{}` is a union: narrow it to one member first with `switch`, `typeof`, `instanceof` or `==`",
            self.cx.display(inner)
        ))
    }

    pub(crate) fn pat(&self, kind: P, ty: TyId, span: Span) -> hir::Pat {
        hir::Pat { kind, ty, span }
    }
}

/// A built type test and, if it can never be true on a union, the union's name.
pub(super) struct TypeTest {
    pub(super) expr: hir::Expr,
    pub(super) never_msg: Option<String>,
}
