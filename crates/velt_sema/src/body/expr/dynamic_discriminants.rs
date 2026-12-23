//! A dynamic value converted to a union of several interface or object types told apart by
//! literal fields (sigx's `AsyncState<T>`: `AsyncIdle<T> | AsyncReady<T> | … | AsyncStateBase<T>
//! & { state: "errored" } & { hasValue: true }`, #924): each such member is tested by its literal
//! fields, read through the `any` (`x.state === "errored" && x.hasValue === true`), as a
//! TypeScript narrowing tells the members apart, then converted to that member as `x as M`
//! converts it. Only where the tests are exclusive: every other such member has one of those
//! fields with another literal type, so a value passes at most one of them. A primitive, array
//! or function member keeps its own test, which no object passes.
//!
//! The fields are read once, before the tests (a getter runs once), and only of an object:
//! `null` or a primitive passes none of these tests and goes on to the others or the
//! `TypeError`. A conversion the glue makes (a field of an object converted through `any`)
//! tells the members apart the same way (velt_vir `any_unbox_slow/union_literal_fields.rs`).

use velt_common::Span;
use velt_syntax::ast;

use super::callback::synth;
use crate::body::{FnCx, LocalId, LocalKind, Want};
use crate::hir::{self, ExprKind as H, Intrinsic, LitValue, TyId, TyKind, UseMode};

/// The reads the literal-field tests of one conversion share: whether the value is an object,
/// and each field the tests look at, read once (`Stmt`s run after the value's own `let`).
pub(super) struct FieldReads {
    is_obj: LocalId,
    fields: Vec<(String, LocalId)>,
    pub(super) stmts: Vec<hir::Stmt>,
}

impl FnCx<'_, '_> {
    /// The test that the dynamic value in `tmp` (of type `dty`) holds the interface or object
    /// type member `m` of `members`, by its literal fields, and the value converted to `m`
    /// (module docs); the first one made also makes the shared reads (`reads`). `None` when `m`
    /// has no such fields, or another member has them too.
    pub(super) fn discriminated_member_test(
        &mut self,
        (tmp, dty, u): (LocalId, TyId, TyId),
        m: TyId,
        members: &[TyId],
        reads: &mut Option<FieldReads>,
        span: Span,
    ) -> Option<(hir::Expr, hir::Expr)> {
        let mine = self.literal_fields(m)?;
        if mine.is_empty() {
            return None;
        }
        for &o in members.iter().filter(|&&o| o != m) {
            if self.literal_fields(o).is_none() {
                continue;
            }
            let differs = mine.iter().any(|(f, l)| {
                (self.cx.member_field_ty(o, f))
                    .and_then(|t| self.cx.lit_value(t))
                    .is_some_and(|ol| ol != *l)
            });
            if !differs {
                return None;
            }
        }
        let any = self.any_ty()?;
        if reads.is_none() {
            *reads = Some(self.field_reads((tmp, dty), members, any, span));
        }
        let r = reads.as_ref()?;
        let (is_obj, fields) = (r.is_obj, r.fields.clone());
        let b = self.cx.ty.bool_;
        let mut test = self.mk(H::Local(is_obj, UseMode::Copy), b, span);
        for (f, l) in &mine {
            let (_, local) = fields.iter().find(|(g, _)| g == f)?;
            let got = self.mk(H::Local(*local, UseMode::Borrow), any, span);
            let base = self.base_lit_expr(l, span);
            let want = self.coerce(base, any);
            let eq = self.intrinsic(Intrinsic::AnyStrictEq, vec![got, want], b, span);
            let kind = H::Logical {
                op: hir::LogicOp::And,
                lhs: Box::new(test),
                rhs: Box::new(eq),
            };
            test = self.mk(kind, b, span);
        }
        let x = self.mk(H::Local(tmp, UseMode::Borrow), dty, span);
        let share = self.intrinsic(Intrinsic::Share, vec![x], dty, span);
        // Converted as `x as M` converts it (an object of another object type is filled or
        // viewed, an interface value converts through its implementation).
        // The union's view first, where it has one: the object whose fields may change.
        let value = match self.view_from_any(u) {
            true => self.intrinsic(Intrinsic::AnyTo, vec![share], u, span),
            false => self.cast_dynamic(share, m),
        };
        Some((test, value))
    }

    /// Converting an `any` to the union `u`: may what it holds be `u`'s view
    /// (`crate::union_views`)? Known from the round after the one that found so.
    fn view_from_any(&mut self, u: TyId) -> bool {
        self.cx.union_view_from_any(u);
        self.cx.note_dyn_object_target(u);
        self.cx.union_view(u).is_some()
    }

    /// The reads the tests share (`FieldReads`): `typeof x === "object" && x !== null`, then
    /// every literal field of the object members, read when the value is an object.
    fn field_reads(
        &mut self,
        (tmp, dty): (LocalId, TyId),
        members: &[TyId],
        any: TyId,
        span: Span,
    ) -> FieldReads {
        let b = self.cx.ty.bool_;
        let str_ = self.cx.ty.str_;
        let x = self.mk(H::Local(tmp, UseMode::Borrow), dty, span);
        let kind = self.intrinsic(Intrinsic::AnyTypeof, vec![x], str_, span);
        let object = self.str_lit("object", span);
        let is_object = self.mk(
            H::Binary {
                op: hir::BinOp::Eq,
                lhs: Box::new(kind),
                rhs: Box::new(object),
            },
            b,
            span,
        );
        let x = self.mk(H::Local(tmp, UseMode::Borrow), dty, span);
        let null = self.expr(
            &synth(ast::ExprKind::Lit(ast::Lit::Null), span),
            Some(any),
            Want::Move,
        );
        let null = self.coerce(null, any);
        let is_null = self.intrinsic(Intrinsic::AnyStrictEq, vec![x, null], b, span);
        let not_null = self.mk(
            H::Unary {
                op: hir::UnOp::Not,
                expr: Box::new(is_null),
            },
            b,
            span,
        );
        let cond = self.mk(
            H::Logical {
                op: hir::LogicOp::And,
                lhs: Box::new(is_object),
                rhs: Box::new(not_null),
            },
            b,
            span,
        );
        let is_obj = self.new_local("<is object>", b, false, span, LocalKind::Temp);
        let mut stmts = vec![hir::Stmt {
            kind: hir::StmtKind::Let {
                local: is_obj,
                init: Some(cond),
            },
            span,
        }];
        let mut fields: Vec<(String, LocalId)> = vec![];
        for &m in members {
            for (f, _) in self.literal_fields(m).unwrap_or_default() {
                if fields.iter().any(|(g, _)| *g == f) {
                    continue;
                }
                // Read when the value is an object; else the value itself, which no test reads.
                let x = self.mk(H::Local(tmp, UseMode::Borrow), dty, span);
                let key = self.key_lit(&f, span);
                let got = self.any_op(Intrinsic::AnyGet, vec![x, key], any, span);
                let x = self.mk(H::Local(tmp, UseMode::Borrow), dty, span);
                let held = self.intrinsic(Intrinsic::Share, vec![x], dty, span);
                let held = self.coerce(held, any);
                let cond = self.mk(H::Local(is_obj, UseMode::Copy), b, span);
                let read = self.mk(
                    H::If {
                        cond: Box::new(cond),
                        then: Box::new(got),
                        els: Box::new(held),
                    },
                    any,
                    span,
                );
                let local = self.new_local("<field>", any, false, span, LocalKind::Temp);
                stmts.push(hir::Stmt {
                    kind: hir::StmtKind::Let {
                        local,
                        init: Some(read),
                    },
                    span,
                });
                fields.push((f, local));
            }
        }
        FieldReads {
            is_obj,
            fields,
            stmts,
        }
    }

    /// The fields of the interface or object type `t` that have a literal type (a string, a
    /// boolean or a number), with their literals; `None` for another type.
    pub(super) fn literal_fields(&mut self, t: TyId) -> Option<Vec<(String, LitValue)>> {
        let names: Vec<String> = match self.cx.iface_member(t) {
            Some((d, _)) => (self.cx.iface(d)?.fields.iter())
                .map(|f| f.name.clone())
                .collect(),
            None => {
                let TyKind::Adt(d, _) = *self.cx.ty.kind(t) else {
                    return None;
                };
                if !self.cx.is_object_type(t) {
                    return None;
                }
                (self.cx.adt(d)?.fields.iter())
                    .map(|f| f.name.clone())
                    .collect()
            }
        };
        let mut out = vec![];
        for n in names {
            let Some(l) = (self.cx.member_field_ty(t, &n)).and_then(|ft| self.cx.lit_value(ft))
            else {
                continue;
            };
            if matches!(l, LitValue::Str(_) | LitValue::Bool(_) | LitValue::Int(..)) {
                out.push((n, l));
            }
        }
        Some(out)
    }
}
