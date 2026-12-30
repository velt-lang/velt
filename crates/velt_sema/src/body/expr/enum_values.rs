//! An enum's values are strings or numbers, as in TypeScript: `k === s` compares the string `k`
//! is, `n + 1` and `n < m` compute with the number, and `s as Kind` is the member `s` equals. A
//! union with an enum's own type (`Kind | string`) is that type (`Ctx::enum_base`,
//! `crate::unions`), so what it holds is compared, narrowed and stored as any string.

use velt_common::{Diagnostic, Span};

use velt_syntax::ast;

use super::literal_union_compare::synthetic;
use super::object_builtins::strip_parens;
use super::setters::synth;
use super::union_coerce::outer_mode;
use crate::body::narrow::Fact;
use crate::body::places::is_place;
use crate::body::{FnCx, LocalKind};
use crate::ctx::Item;
use crate::hir::{self, ExprKind as H, Intrinsic, LocalId, PatKind as P, TyId, TyKind, UseMode};

impl FnCx<'_, '_> {
    /// The value of the numeric enum value `h`, as a `number`.
    pub(super) fn enum_number(&mut self, h: hir::Expr) -> hir::Expr {
        let (span, i64_, f64_) = (h.span, self.cx.ty.i64, self.cx.ty.f64);
        self.f.enum_values.insert(span, h.ty);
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

    /// A numeric enum value `h` as its number (the operand of `-`, `+=` or an index); any other
    /// value as it is.
    pub(super) fn enum_as_number(&mut self, h: hir::Expr) -> hir::Expr {
        match self.cx.enum_base(h.ty) == Some(self.cx.ty.f64) {
            true => self.enum_number(h),
            false => h,
        }
    }

    /// What `place op= h` computes with, for a place of type `to`: a brand, a value of a type
    /// parameter bounded by a primitive and, on a number, an enum's value as the primitive it is.
    pub(super) fn compound_primitive(&mut self, h: hir::Expr, to: TyId) -> hir::Expr {
        let h = self.unbrand(h);
        let h = self.bound_operand(h);
        match self.cx.ty.is_numeric(to) {
            true => self.enum_as_number(h),
            false => h,
        }
    }

    /// The enum value `h` as the string or the number it is.
    pub(super) fn enum_as_base(&mut self, h: hir::Expr) -> hir::Expr {
        let h = self.enum_as_text(h);
        self.enum_as_number(h)
    }

    /// A string enum value `h` as its string (the operand of `+`); any other value as it is.
    pub(super) fn enum_as_text(&mut self, h: hir::Expr) -> hir::Expr {
        match self.is_string_enum(h.ty) {
            true => self.string_enum_to_str(h),
            false => h,
        }
    }

    /// The variable `l`, declared with the type `written`, which is `ty`: noted when that is a
    /// union that reduces an enum.
    pub(crate) fn note_enum_local(
        &mut self,
        l: LocalId,
        written: Option<&ast::TypeExpr>,
        ty: TyId,
    ) {
        let Some(written) = written else {
            return;
        };
        let core = self.cx.ty.core(ty).unwrap_or(ty);
        let parts = (self.cx.union_members(core)).unwrap_or_else(|| vec![core]);
        let bases = [self.cx.ty.str_, self.cx.ty.f64];
        if crate::unions::is_primitive_name(written) || !parts.iter().any(|p| bases.contains(p)) {
            return;
        }
        // Its errors were reported where the type was resolved.
        let mark = self.cx.diags.len();
        let outer = std::mem::replace(&mut self.cx.type_level.keeps_enums, true);
        let whole = self.resolve(written);
        self.cx.type_level.keeps_enums = outer;
        self.cx.diags.truncate(mark);
        let whole = self.cx.ty.core(whole).unwrap_or(whole);
        let mut enums = self.cx.union_members(whole).unwrap_or_default();
        enums.retain(|t| self.cx.enum_base(*t).is_some() && !parts.contains(t));
        if !enums.is_empty() {
            self.f.enum_locals.insert(l, enums);
        }
    }

    /// Variable `l` was assigned the checked value `v`: it reads as the enum that value is of,
    /// when `l` is declared with it ([`Self::note_enum_local`]).
    pub(crate) fn narrow_to_enum(&mut self, l: LocalId, v: &hir::Expr) {
        if !self.f.enum_locals.contains_key(&l) {
            return;
        }
        if let Some(t) = self.enum_of_value(v) {
            if self.f.enum_locals[&l].contains(&t) {
                self.f.enum_claimed.remove(&l);
                self.narrow(&Fact::Class(l, t));
            }
        }
    }

    /// After `x op= v` or `x++` (`changed`): `x` may be no member of the enum any more it was found
    /// or assigned to be one of.
    pub(super) fn enum_changed(&mut self, changed: bool, target: &ast::Expr) {
        let l = match changed {
            true => self.known_token(target),
            false => None,
        };
        if let Some(l) = l.filter(|l| self.narrowed_class(*l).is_some()) {
            let cx = &self.cx;
            for s in &mut self.f.scopes {
                (s.classes)
                    .retain(|(x, k)| *x != l || k.class().and_then(|t| cx.enum_base(t)).is_none());
            }
        }
    }

    /// The enum every branch of the converted value `v` is of.
    fn enum_of_value(&self, v: &hir::Expr) -> Option<TyId> {
        match &v.kind {
            H::WrapSome(x) => return self.enum_of_value(x),
            H::Variant { args, .. } if args.len() == 1 => return self.enum_of_value(&args[0]),
            _ => {}
        }
        if let Some(t) = self.f.enum_values.get(&v.span) {
            if self.cx.enum_base(*t) == Some(v.ty) {
                return Some(*t);
            }
        }
        match &v.kind {
            H::If { then, els, .. } => {
                let t = self.enum_of_value(then)?;
                (self.enum_of_value(els) == Some(t)).then_some(t)
            }
            H::Match { arms, .. } => {
                let t = self.enum_of_value(&arms.first()?.body)?;
                let same = arms.iter().all(|a| self.enum_of_value(&a.body) == Some(t));
                same.then_some(t)
            }
            H::Block(b) => self.enum_of_value(b.value.as_deref()?),
            _ => None,
        }
    }

    /// Does `l`, known to hold a member of enum `to`, read as one: a variable it was assigned to
    /// ([`Self::note_enum_local`], also through a capture), or any variable of a string enum's? Not
    /// a field, which a call may change after the test, nor a number, which `n + 1` goes on with,
    /// nor one that only a predicate claims to be a member.
    pub(crate) fn reads_enum(&self, l: LocalId, to: TyId) -> bool {
        if self.token_path(l).is_some() || self.token_global_ty(l).is_some() {
            return false;
        }
        let mut l = l;
        for f in std::iter::once(&self.f).chain(self.outer.iter().rev()) {
            if f.enum_claimed.contains(&l) {
                return false;
            }
            match f.captures.iter().find(|c| c.inner == l) {
                Some(c) => l = c.outer,
                None => return self.is_string_enum(to) || f.enum_locals.contains_key(&l),
            }
        }
        false
    }

    /// The read `e` of `l`, a string or number found or assigned to be a member of enum `to`: that
    /// member where `l` reads as one ([`Self::reads_enum`]); else as it is, and the member where
    /// one is wanted ([`Self::tested_enum`]).
    pub(super) fn enum_read(&mut self, l: LocalId, to: TyId, e: hir::Expr) -> hir::Expr {
        let written = outer_mode(&e) == Some(UseMode::BorrowMut);
        if written || self.raw_read == Some(e.span) || !self.reads_enum(l, to) {
            return e;
        }
        let span = e.span;
        self.value_as_enum(e, to, span).unwrap_or_else(|e| e)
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
                type_args: type_args.clone().into(),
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
        let msg = format!("TypeError: type assertion failed: the value is no member of `{name}`");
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

    /// `n as Level`, a number asserted to a numeric enum: `n`, the written type and the members'
    /// numbers. Where it is compared or searched for, one that is no member equals none, as in Node
    /// (`literal_union_compare.rs` has it for strings).
    #[allow(clippy::type_complexity)]
    pub(super) fn number_as_enum<'e>(
        &mut self,
        e: &'e ast::Expr,
    ) -> Option<(&'e ast::Expr, &'e ast::TypeExpr, Vec<ast::Expr>)> {
        let ast::ExprKind::Cast { expr, ty } = &strip_parens(e).kind else {
            return None;
        };
        if super::member::is_as_const(ty) || synthetic(expr) || flags(expr) {
            return None;
        }
        // Resolved again (with its errors) where the assertion is checked.
        let mark = self.cx.diags.len();
        let target = self.resolve(ty);
        self.cx.diags.truncate(mark);
        let f64_ = self.cx.ty.f64;
        if self.cx.enum_base(target) != Some(f64_) || self.trial_type(expr) != Some(f64_) {
            return None;
        }
        let TyKind::Adt(d, _) = self.cx.ty.kind(target) else {
            return None;
        };
        let values = (self.cx.enum_info(*d)?.variants.iter())
            .map(|v| int_lit(v.discriminant, e.span))
            .collect();
        Some((expr, ty, values))
    }

    /// `(a | b) as Flags`: the numbers flags make are mostly no member, which an enum's value can't
    /// be (it is held as one of its members). Reported here, where the program
    /// would stop each time it ran. Whether it is that.
    pub(super) fn reject_flags_cast(&mut self, e: &ast::Expr, target: TyId, span: Span) -> bool {
        if self.cx.enum_base(target) != Some(self.cx.ty.f64) || !flags(e) {
            return false;
        }
        let name = self.cx.display(target);
        let msg = format!("a combination of flags can't be a `{name}` yet");
        let note = format!("a `{name}` holds one of its members; keep the combination a `number`");
        self.cx.error(Diagnostic::error(msg, span).with_note(note));
        true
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
        (target, index): (Option<TyId>, usize),
        args: &[ast::Expr],
    ) -> Option<(Vec<Fact>, Vec<Fact>)> {
        let target = target.filter(|t| self.cx.enum_base(*t).is_some())?;
        let arg = args.get(index)?;
        let facts = self.enum_facts(arg, target)?;
        if let Some(l) = self.named_local(arg) {
            if self.narrowed_class(l) != Some(target) {
                self.f.enum_claimed.insert(l);
            }
        }
        Some((facts, vec![]))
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
    pub(crate) fn tested_enum(
        &mut self,
        e: &ast::Expr,
        h: hir::Expr,
        exp: Option<TyId>,
    ) -> hir::Expr {
        let Some(exp) = exp else {
            return h;
        };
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

/// Is `e` a combination of bits (`a | b`, `a & ~b`)?
fn flags(e: &ast::Expr) -> bool {
    use ast::BinaryOp as B;
    match &strip_parens(e).kind {
        ast::ExprKind::Binary { op, .. } => matches!(
            op,
            B::BitOr | B::BitAnd | B::BitXor | B::Shl | B::Shr | B::UShr
        ),
        ast::ExprKind::Unary { op, .. } => *op == ast::UnaryOp::BitNot,
        _ => false,
    }
}

/// The integer `n` as an expression.
fn int_lit(n: i64, span: Span) -> ast::Expr {
    let value = u128::from(n.unsigned_abs());
    let lit = synth(
        ast::ExprKind::Lit(ast::Lit::Int {
            value: velt_common::U128::new(value),
            suffix: None,
        }),
        span,
    );
    match n < 0 {
        true => {
            let (op, expr) = (ast::UnaryOp::Neg, Box::new(lit));
            synth(ast::ExprKind::Unary { op, expr }, span)
        }
        false => lit,
    }
}
