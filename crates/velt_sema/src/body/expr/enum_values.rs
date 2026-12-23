//! An enum's values are strings or numbers, as in TypeScript: `k === s` compares the string `k`
//! is, `n + 1` and `n < m` compute with the number, and `s as Kind` is the member `s` equals. A
//! union with an enum's own type (`Kind | string`) is that type (`Ctx::enum_base`,
//! `crate::unions`), so what it holds is compared, narrowed and stored as any string.

use velt_common::Span;

use velt_syntax::ast;

use super::object_builtins::strip_parens;
use crate::body::narrow::Fact;
use crate::body::places::is_place;
use crate::body::{FnCx, LocalKind};
use crate::ctx::Item;
use crate::hir::{self, ExprKind as H, Intrinsic, PatKind as P, TyId, TyKind, UseMode};

impl FnCx<'_, '_> {
    /// The value of the numeric enum value `h`, as a `number`.
    pub(super) fn enum_number(&mut self, h: hir::Expr) -> hir::Expr {
        let (span, i64_, f64_) = (h.span, self.cx.ty.i64, self.cx.ty.f64);
        if let (H::Variant { variant, .. }, TyKind::Adt(d, _)) = (&h.kind, self.cx.ty.kind(h.ty)) {
            // `Level.Low`: its number.
            if let Some(v) = (self.cx.enum_info(*d)).and_then(|e| e.variants.get(*variant as usize))
            {
                return self.mk(H::Lit(hir::Lit::Float(v.discriminant as f64)), f64_, span);
            }
        }
        let n = self.mk(H::Cast(Box::new(h)), i64_, span);
        self.mk(H::Cast(Box::new(n)), f64_, span)
    }

    /// The operands of a comparison (`eq`: `===` and its like) or of arithmetic where one is an
    /// enum value (also inside `null` / `undefined`): that one as its string or number, beside a
    /// value of that type or, but for `eq`, a value of the enum.
    pub(crate) fn enum_operands(
        &mut self,
        l: hir::Expr,
        r: hir::Expr,
        eq: bool,
    ) -> (hir::Expr, hir::Expr) {
        let core = |s: &Self, t: TyId| s.cx.ty.core(t).unwrap_or(t);
        let (lt, rt) = (core(self, l.ty), core(self, r.ty));
        let (lb, rb) = (self.cx.enum_base(lt), self.cx.enum_base(rt));
        let Some(base) = lb.or(rb) else {
            return (l, r);
        };
        let holds = |s: &Self, t: TyId, b: Option<TyId>| match b {
            Some(b) => b == base,
            None => t == base || (base == s.cx.ty.f64 && s.cx.ty.is_numeric(t)),
        };
        if (eq && lt == rt) || !holds(self, lt, lb) || !holds(self, rt, rb) {
            return (l, r);
        }
        let mut value = |h: hir::Expr, b: Option<TyId>| {
            if b.is_none() {
                return h;
            }
            let to = match self.cx.ty.nothing_of(h.ty) {
                Some(n) => self.cx.ty.option_of(base, n),
                None => base,
            };
            self.try_coerce(h, to).unwrap_or_else(|h| h)
        };
        (value(l, lb), value(r, rb))
    }

    /// `h as target` of a `string` or a number for an enum: the member with that value. One that
    /// is none stops with a `TypeError`, as other failed assertions do (`literal_union_cast.rs`).
    pub(super) fn value_as_enum(
        &mut self,
        h: hir::Expr,
        target: TyId,
        span: Span,
    ) -> Result<hir::Expr, hir::Expr> {
        let Some(base) = self.cx.enum_base(target) else {
            return Err(h);
        };
        let TyKind::Adt(def, type_args) = self.cx.ty.kind(target).clone() else {
            return Err(h);
        };
        let h = match h.ty == base {
            true => h,
            false if self.cx.enum_base(h.ty).is_none() => self.try_coerce(h, base)?,
            false => return Err(h),
        };
        let h = match is_place(&h) {
            true => self.share_if_place(h),
            false => h,
        };
        let values = self.enum_member_values(def, span);
        let mut arms = vec![];
        for (variant, v) in values.into_iter().enumerate() {
            let H::Lit(lit) = v.kind else {
                continue;
            };
            let kind = H::Variant {
                def,
                type_args: type_args.clone(),
                variant: variant as u32,
                args: vec![],
            };
            arms.push(hir::Arm {
                pat: self.pat(P::Lit(lit), base, span),
                guard: None,
                body: self.mk(kind, target, span),
            });
        }
        let name = self.cx.display(target);
        let msg = format!("TypeError: type assertion failed: the value is not of type `{name}`");
        let msg = self.str_lit(&msg, span);
        let never = self.cx.ty.never;
        arms.push(hir::Arm {
            pat: self.pat(P::Wildcard, base, span),
            guard: None,
            body: self.intrinsic(Intrinsic::Panic, vec![msg], never, span),
        });
        let tmp = self.new_local("<value>", base, false, span, LocalKind::Temp);
        let mode = match self.cx.is_copy(base) {
            true => UseMode::Copy,
            false => UseMode::Borrow,
        };
        let scrutinee = Box::new(self.mk(H::Local(tmp, mode), base, span));
        let member = self.mk(H::Match { scrutinee, arms }, target, span);
        let bind = hir::Stmt {
            kind: hir::StmtKind::Let {
                local: tmp,
                init: Some(h),
            },
            span,
        };
        Ok(self.with_temps_value(vec![bind], member))
    }

    /// The strings of the members of string enum `t`.
    pub(super) fn enum_strings(&self, t: TyId) -> Option<Vec<String>> {
        let TyKind::Adt(d, _) = self.cx.ty.kind(t) else {
            return None;
        };
        let e = self.cx.enum_info(*d).filter(|e| !e.is_union)?;
        let strings: Option<Vec<_>> = e.variants.iter().map(|v| v.str_value.clone()).collect();
        strings.filter(|s| !s.is_empty())
    }

    /// `n` of `n as Level`, a number asserted to a numeric enum: where it is compared, one that is
    /// no member equals none, as in Node (`literal_union_compare.rs` has it for strings).
    pub(super) fn number_as_enum<'e>(&mut self, e: &'e ast::Expr) -> Option<&'e ast::Expr> {
        let ast::ExprKind::Cast { expr, ty } = &strip_parens(e).kind else {
            return None;
        };
        if super::member::is_as_const(ty) {
            return None;
        }
        // Resolved again (with its errors) where the assertion is checked.
        let mark = self.cx.diags.len();
        let target = self.resolve(ty);
        self.cx.diags.truncate(mark);
        let f64_ = self.cx.ty.f64;
        let number = self.cx.enum_base(target) == Some(f64_) && self.trial_type(expr) == Some(f64_);
        number.then_some(&**expr)
    }

    /// The enum `Kind` of an expression `Kind.A` that names one of its members.
    fn enum_of_member(&mut self, e: &ast::Expr) -> Option<TyId> {
        let ast::ExprKind::Member { object, prop, .. } = &e.kind else {
            return None;
        };
        let ast::ExprKind::Ident(id) = &object.kind else {
            return None;
        };
        if self.is_local_name(&id.name) {
            return None;
        }
        let Some(Item::Def(d)) = self.cx.lookup_item_at(self.module, &id.name, id.span) else {
            return None;
        };
        let e = self.cx.enum_info(d).filter(|e| !e.is_union)?;
        (e.variants.iter().any(|v| v.name == prop.name))
            .then(|| self.cx.ty.intern(TyKind::Adt(d, vec![])))
    }

    /// `e`, a variable or a field path of enum `to`'s string or number (or that or a nothing), is
    /// one of its members.
    fn enum_facts(&mut self, e: &ast::Expr, to: TyId) -> Option<Vec<Fact>> {
        let ty = match self.named_local(e) {
            Some(l) => self.local_ty(l),
            None if matches!(e.kind, ast::ExprKind::Member { .. }) => self.trial_type(e)?,
            None => return None,
        };
        let core = self.cx.ty.core(ty);
        if Some(core.unwrap_or(ty)) != self.cx.enum_base(to) {
            return None;
        }
        let l = match self.named_local(e) {
            Some(l) => l,
            None => self.field_token(e)?,
        };
        let mut facts = vec![Fact::Class(l, to)];
        if core.is_some() {
            facts.push(Fact::NonNull(l));
        }
        Some(facts)
    }

    /// The facts of `x === Kind.A` (when true / when false) for a string or a number `x`: it is
    /// one of the enum's members.
    pub(crate) fn enum_test_facts(
        &mut self,
        lhs: &ast::Expr,
        rhs: &ast::Expr,
    ) -> Option<(Vec<Fact>, Vec<Fact>)> {
        let (x, to) = match self.enum_of_member(rhs) {
            Some(t) => (lhs, t),
            None => (rhs, self.enum_of_member(lhs)?),
        };
        Some((self.enum_facts(x, to)?, vec![]))
    }

    /// The facts of a call of a predicate `(x: string) => x is Kind`.
    pub(crate) fn enum_predicate_facts(
        &mut self,
        callee: &ast::Expr,
        args: &[ast::Expr],
    ) -> Option<(Vec<Fact>, Vec<Fact>)> {
        let (target, index) = self.predicate_of(callee, false)?;
        let target = target.filter(|t| self.cx.enum_base(*t).is_some())?;
        Some((self.enum_facts(args.get(index)?, target)?, vec![]))
    }

    /// The body of `cases` of a `switch` on `x` (`case Kind.A: case Kind.B: …`) reads `x` as a
    /// member of the enum they name.
    pub(crate) fn enum_case_facts(&mut self, x: &ast::Expr, cases: &[ast::SwitchCase]) {
        let mut to = None;
        for c in cases {
            let Some(t) = c.test.as_ref().and_then(|t| self.enum_of_member(t)) else {
                return;
            };
            if to.is_some_and(|u| u != t) {
                return;
            }
            to = Some(t);
        }
        for f in to.and_then(|t| self.enum_facts(x, t)).unwrap_or_default() {
            self.narrow(&f);
        }
    }

    /// `h`, read from the path `e`, where an `exp` is wanted: a string or number that a test found
    /// to be a member of the enum `exp` ([`Self::enum_facts`]) as that member.
    pub(crate) fn tested_enum(&mut self, e: &ast::Expr, h: hir::Expr, exp: TyId) -> hir::Expr {
        let to = self.cx.ty.core(exp).unwrap_or(exp);
        if h.ty == exp || self.cx.enum_base(to) != Some(h.ty) {
            return h;
        }
        match self.known_token(e) {
            Some(l) if self.narrowed_class(l) == Some(to) => {
                let span = h.span;
                self.value_as_enum(h, to, span).unwrap_or_else(|h| h)
            }
            _ => h,
        }
    }
}
