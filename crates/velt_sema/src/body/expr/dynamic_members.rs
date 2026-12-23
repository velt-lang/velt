//! A dynamic value converted to a union (`FnCx::dynamic_to_members`), and which members it is
//! told apart by: the one interface or object type member with no test of its own (several are
//! told apart by their literal fields, dynamic_discriminants.rs), and the one function type
//! member, told by `typeof`. A struct is told by its exact type beside another such member; alone,
//! it is the one with no test, which also takes an object with its fields. Of several function type members (`((e: Event) => void) | (() =>
//! void)`, std's listeners), a function converts to the one with the most parameters (two with
//! as many are ambiguous, an error): it is called through the `any` it came from, which passes
//! the arguments a function without them leaves alone, as in JavaScript.

use velt_common::{Diagnostic, Span};

use crate::body::{FnCx, LocalKind};
use crate::hir::{self, ExprKind as H, Intrinsic, TyId, TyKind, UseMode};

impl FnCx<'_, '_> {
    /// A dynamic value as the union or literal type `exp` (`members`: its members, or `exp`
    /// itself): the first member whose test the value passes (`typeof` for a primitive,
    /// `instanceof` for a class, `===` for a literal, `Array.isArray` for the one array
    /// member), converted; else a `TypeError`, the member that is `any` / `unknown` itself
    /// (dynamic_whole.rs), or the one interface or object type member, converted with its own
    /// run-time check.
    pub(super) fn dynamic_to_members(
        &mut self,
        h: hir::Expr,
        exp: TyId,
        members: Vec<TyId>,
    ) -> hir::Expr {
        let span = h.span;
        let dty = h.ty;
        let init = self.share_if_place(h);
        // `typeof` doesn't tell an integer member from a float one (`i32 | number`, where `2.5`
        // became the `i32` 2): lowering tells them apart by the type the number is held as.
        if self.mixes_numbers(&members) {
            return self.intrinsic(Intrinsic::AnyTo, vec![init], exp, span);
        }
        let tmp = self.new_local("<any>", dty, false, span, LocalKind::Temp);
        let name = self.cx.display(exp);
        let msg = self.str_lit(&format!("TypeError: the value is not a {name}"), span);
        let never = self.cx.ty.never;
        let mut result = self.intrinsic(Intrinsic::Panic, vec![msg], never, span);
        let catch_all = self.dynamic_member(&members, dty);
        if let Some(c) = catch_all {
            result = self.whole_as_member(tmp, dty, c, exp, span);
        }
        // One member with no test of its own (an interface or object type: `VNode` in
        // `VNode | string | number`): a value that passes no other member's test converts to
        // it, checked at run time as `x as VNode` is.
        let rest = match catch_all {
            None => self.remaining_member(&members),
            Some(_) => None,
        };
        let rest = rest.map(|r| self.record_over_literal_member(r, &members));
        if let Some(r) = rest {
            let x = self.mk(H::Local(tmp, UseMode::Borrow), dty, span);
            let share = self.intrinsic(Intrinsic::Share, vec![x], dty, span);
            self.note_dynamic_iface(r, span);
            let value = self.intrinsic(Intrinsic::AnyTo, vec![share], r, span);
            result = self.coerce(value, exp);
        }
        let skip = |m: &TyId| Some(*m) != catch_all && Some(*m) != rest;
        let arrays = self.array_members(&members);
        let mut reads = None;
        for &m in members.iter().rev().filter(|m| skip(m)) {
            // `Array.isArray` tells one array member from the others, not two arrays apart.
            let tested = match self.cx.ty.kind(m) {
                TyKind::Array(_) if arrays > 1 => None,
                TyKind::FnPtr { .. } if self.fn_members(&members) > 1 => {
                    match self.widest_fn_member(&members) == Some(m) {
                        true => self.member_test(tmp, dty, m, span),
                        false => continue,
                    }
                }
                // `typeof K` (a `unique symbol`): a symbol that is `K`.
                _ if self.unique_symbol_of(m).is_some() => {
                    self.unique_member_from_any(tmp, dty, m, span)
                }
                // An interface or object type among several: told apart by its literal fields
                // (dynamic_discriminants.rs).
                _ => match self.member_test(tmp, dty, m, span) {
                    Some(t) => Some(t),
                    None => self.discriminated_member_test(
                        (tmp, dty, exp),
                        m,
                        &members,
                        &mut reads,
                        span,
                    ),
                },
            };
            let Some((test, value)) = tested else {
                if catch_all.is_some() {
                    continue;
                }
                let d = Diagnostic::error(
                    format!(
                        "converting an `any` to `{name}` is not supported yet (#924): no run-time test for `{}`",
                        self.cx.display(m)
                    ),
                    span,
                )
                .with_note("test the value first (`typeof`, `instanceof`) and convert it to that member");
                self.cx.error(d);
                return self.error_expr(span);
            };
            let value = self.coerce(value, exp);
            let kind = H::If {
                cond: Box::new(test),
                then: Box::new(value),
                els: Box::new(result),
            };
            result = self.mk(kind, exp, span);
        }
        let mut stmts = vec![hir::Stmt {
            kind: hir::StmtKind::Let {
                local: tmp,
                init: Some(init),
            },
            span,
        }];
        // The fields the literal-field tests read, once (dynamic_discriminants.rs).
        if let Some(r) = reads {
            stmts.extend(r.stmts);
        }
        let block = hir::Block {
            stmts,
            value: Some(Box::new(result)),
            span,
        };
        self.mk(H::Block(block), exp, span)
    }

    /// Are `members` primitives, with an integer and a float type among them?
    fn mixes_numbers(&self, members: &[TyId]) -> bool {
        let is = |f: fn(&TyKind) -> bool| members.iter().any(|m| f(self.cx.ty.kind(*m)));
        is(|k| matches!(k, TyKind::Int(_)))
            && is(|k| matches!(k, TyKind::Float(_)))
            && !is(|k| {
                !matches!(
                    k,
                    TyKind::Int(_) | TyKind::Float(_) | TyKind::Str | TyKind::Bool
                )
            })
    }

    /// The function type member of `members` with the most parameters, when no other has as
    /// many (two would be ambiguous: no test tells them apart) and none takes a rest parameter.
    fn widest_fn_member(&self, members: &[TyId]) -> Option<TyId> {
        let mut best: Option<(TyId, usize)> = None;
        let mut tied = false;
        for &m in members {
            match self.cx.ty.kind(m) {
                TyKind::FnPtr { rest: true, .. } => return None,
                TyKind::FnPtr { params, .. } => match best {
                    Some((_, n)) if params.len() < n => {}
                    Some((_, n)) if params.len() == n => tied = true,
                    _ => {
                        best = Some((m, params.len()));
                        tied = false;
                    }
                },
                _ => {}
            }
        }
        best.filter(|_| !tied).map(|b| b.0)
    }

    /// [`Self::untested_member`], or where every member has a test, the one `Record` with string
    /// keys: an object no other member's test takes is read as one, as `x as Record<string, V>`
    /// reads it.
    pub(super) fn remaining_member(&self, members: &[TyId]) -> Option<TyId> {
        (self.untested_member(members)).or_else(|| self.string_record_member(members))
    }

    /// The one `Record` with string keys among `members`.
    fn string_record_member(&self, members: &[TyId]) -> Option<TyId> {
        let mut records = members.iter().copied().filter(|&m| {
            let key = self.record_args(m).map(|(k, _)| k);
            key.is_some_and(|k| k == self.cx.ty.str_)
        });
        let one = records.next();
        one.filter(|_| records.next().is_none())
    }

    /// The member that takes what no other member's test takes, `r`, or in `X | Record<string,
    /// V>` where `X` has literal fields (`t: "x"`), the record: an object whose fields are not
    /// `X`'s literals is no `X` but is a record, as TypeScript reads it, so `X` is told by its
    /// literal fields (dynamic_discriminants.rs) and the record takes the rest.
    fn record_over_literal_member(&mut self, r: TyId, members: &[TyId]) -> TyId {
        let Some(record) = self.string_record_member(members) else {
            return r;
        };
        match self.literal_fields(r) {
            Some(fields) if record != r && !fields.is_empty() => record,
            _ => r,
        }
    }

    /// The one member of `members` that [`Self::member_test`] has no test for, when every other
    /// member has one and it is an interface or object type, or a struct (which `AnyTo`
    /// checks); beside an interface or object type a struct has one. A promise is never held as
    /// `any`, so it needs none.
    pub(super) fn untested_member(&self, members: &[TyId]) -> Option<TyId> {
        let arrays = self.array_members(members);
        let fns = self.fn_members(members);
        let untested = members.iter().copied().filter(|&m| {
            let tested = match self.cx.ty.kind(m) {
                TyKind::Int(_) | TyKind::Float(_) | TyKind::Str | TyKind::Bool | TyKind::Symbol => {
                    true
                }
                TyKind::Array(_) => arrays == 1,
                TyKind::FnPtr { rest: false, .. } => {
                    fns == 1 || self.widest_fn_member(members).is_some()
                }
                TyKind::Promise(..) => true,
                // `typeof K` (a `unique symbol`): `=== K`.
                _ if self.cx.unique_symbols.values().any(|&u| u == m) => true,
                _ => self.cx.lit_value(m).is_some() || self.cx.class_of(m).is_some(),
            };
            !tested
        });
        let (structs, others): (Vec<TyId>, Vec<TyId>) = untested.partition(|&m| self.is_struct(m));
        match (&others[..], &structs[..]) {
            (&[m], _) => {
                let checked =
                    matches!(self.cx.ty.kind(m), TyKind::Dyn(..)) || self.cx.is_object_type(m);
                (checked && self.cx.dynamic(m).is_none()).then_some(m)
            }
            (&[], &[m]) => Some(m),
            _ => None,
        }
    }

    /// Is `t` a type declared with `struct` (an interface of fields alone is stored as one)?
    fn is_struct(&self, t: TyId) -> bool {
        let TyKind::Adt(d, _) = self.cx.ty.kind(t) else {
            return false;
        };
        (self.cx.adt(*d)).is_some_and(|a| a.kind == hir::AdtKind::Struct)
            && !self.cx.is_object_type(t)
    }

    /// The test that the dynamic value `x` holds a struct of exactly the type `m`.
    pub(super) fn struct_test(&mut self, x: hir::Expr, m: TyId, span: Span) -> Option<hir::Expr> {
        if !self.is_struct(m) {
            return None;
        }
        let b = self.cx.ty.bool_;
        let opt = self.cx.ty.option_of(m, hir::Nothing::Undefined);
        let exact = self.intrinsic(Intrinsic::AnyToExact, vec![x], opt, span);
        let arm = |s: &Self, kind, holds| hir::Arm {
            pat: hir::Pat {
                kind,
                ty: opt,
                span,
            },
            guard: None,
            body: s.mk(H::Lit(hir::Lit::Bool(holds)), b, span),
        };
        let any = hir::Pat {
            kind: hir::PatKind::Wildcard,
            ty: m,
            span,
        };
        let arms = vec![
            arm(self, hir::PatKind::Some(Box::new(any)), true),
            arm(self, hir::PatKind::None, false),
        ];
        let kind = H::Match {
            scrutinee: Box::new(exact),
            arms,
        };
        Some(self.mk(kind, b, span))
    }

    /// How many of `members` are arrays.
    pub(super) fn array_members(&self, members: &[TyId]) -> usize {
        let is_array = |m: &&TyId| matches!(self.cx.ty.kind(**m), TyKind::Array(_));
        members.iter().filter(is_array).count()
    }

    /// How many of `members` are function types: `typeof` tells one of them from the others
    /// (`ViewFn | Promise<ViewFn>`), not two apart.
    pub(super) fn fn_members(&self, members: &[TyId]) -> usize {
        let is_fn = |m: &&TyId| matches!(self.cx.ty.kind(**m), TyKind::FnPtr { .. });
        members.iter().filter(is_fn).count()
    }

    /// The test that the dynamic value `x` holds a function (`typeof x === "function"`), and
    /// `owned` (the same value, owned) as the function type `m`, called through `any` as a
    /// conversion to `m` alone makes it (`dynamic_as_fn`).
    pub(super) fn fn_member_test(
        &mut self,
        x: hir::Expr,
        owned: hir::Expr,
        m: TyId,
        span: Span,
    ) -> Option<(hir::Expr, hir::Expr)> {
        let (b, str_) = (self.cx.ty.bool_, self.cx.ty.str_);
        let t = self.intrinsic(Intrinsic::AnyTypeof, vec![x], str_, span);
        let want = self.str_lit("function", span);
        let kind = H::Binary {
            op: hir::BinOp::Eq,
            lhs: Box::new(t),
            rhs: Box::new(want),
        };
        let test = self.mk(kind, b, span);
        Some((test, self.unbox_dynamic(owned, m)))
    }
}
