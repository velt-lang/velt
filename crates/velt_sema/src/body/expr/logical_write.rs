//! `a ??= b`, `a ||= b` and `a &&= b` on a variable, a field or an element (#5801): the `if` each
//! stands for, `if (a == null) a = b;`, `if (!a) a = b;` and `if (a) a = b;`, as in JavaScript,
//! which writes only when it assigns. `b` is checked as the value of a plain assignment, with the
//! target's type expected (#5802) and what the test says about `a`.
//!
//! What holds after it is what holds after both ways: the test's other facts where `a` is kept, and
//! what the assignment narrows it to.

use velt_common::Span;
use velt_syntax::ast;

use super::accessor_rmw::{binary, block, stmt};
use super::setters::synth;
use crate::body::assign_narrow::is_cast;
use crate::body::narrow::literal_facts::{scope_known, Known};
use crate::body::narrow::Fact;
use crate::body::FnCx;
use crate::hir::{self, ExprKind as H};

impl FnCx<'_, '_> {
    /// `target op= value` (`op`: `??`, `||` or `&&`) on a place that evaluating twice has no
    /// effect (module docs).
    pub(super) fn logical_write(
        &mut self,
        op: ast::BinaryOp,
        target: &ast::Expr,
        value: &ast::Expr,
        span: Span,
    ) -> hir::Expr {
        let (assigns, keeps) = match op {
            ast::BinaryOp::Nullish => {
                let null = synth(ast::ExprKind::Lit(ast::Lit::Null), target.span);
                let test = binary(ast::BinaryOp::Eq, target.clone(), null, target.span);
                self.narrowing(&test)
            }
            ast::BinaryOp::Or => {
                let (truthy, falsy) = self.narrowing(target);
                (falsy, truthy)
            }
            _ => self.narrowing(target),
        };
        let cond = self.decides(op, target.clone(), span);
        let before = self.narrow_state();
        let (write, written) = self.ending_in(&assigns, |s| {
            let write = s.assign(None, target, value, span);
            // A cast to the target's whole type narrows no plain assignment's target
            // (`narrow_after_assign`); one that gives a value still rules out what `target` was
            // tested for.
            if is_cast(value) && super::assign_paths::assigns_some(&write) {
                s.truthy_facts(target).iter().for_each(|f| s.narrow(f));
            }
            write
        });
        let after_write = self.narrow_state();
        self.restore_narrowing(&before);
        // A constructor's field is assigned either way: its slot holds what it keeps.
        let keep = match self.ctor_target(target.span) {
            true => {
                let same = self.assign(None, target, target, span);
                // It is what it was.
                self.restore_narrowing(&before);
                vec![stmt(hir::StmtKind::Expr(same), span)]
            }
            false => vec![],
        };
        let ((), kept) = self.ending_in(&keeps, |_| ());
        // What was known before the assignment holds where `a` is kept.
        let known: Vec<Fact> = written.iter().filter_map(|f| self.known_fact(f)).collect();
        self.meet_narrowing(&after_write);
        for f in &written {
            // Not null either way, or without the one nothing on both.
            let holds = match f {
                Fact::Excludes(l, _) => {
                    kept.contains(f) || kept.contains(&Fact::NonNull(*l)) || known.contains(f)
                }
                _ => false,
            };
            if holds {
                self.narrow(f);
            }
        }
        let mut kept = kept;
        kept.extend(known);
        for f in self.join_facts(&written, &kept) {
            self.narrow(&f);
        }
        let unit = self.cx.ty.unit;
        let write = vec![stmt(hir::StmtKind::Expr(write), span)];
        let then = self.mk(H::Block(block(write, None, span)), unit, span);
        let els = self.mk(H::Block(block(keep, None, span)), unit, span);
        let kind = H::If {
            cond: Box::new(cond),
            then: Box::new(then),
            els: Box::new(els),
        };
        self.mk(kind, unit, span)
    }

    /// What is known here about the field path or variable `e`.
    pub(super) fn facts_about(&mut self, e: &ast::Expr) -> Vec<Fact> {
        let Some(l) = self.known_token(e) else {
            return vec![];
        };
        let class = self.narrowed_class(l);
        let kinds = [
            Fact::NonNull(l),
            Fact::Excludes(l, hir::Nothing::Null),
            Fact::Excludes(l, hir::Nothing::Undefined),
            Fact::NotBool(l, true),
            Fact::NotBool(l, false),
            Fact::Members(l, vec![]),
            Fact::Literals(l, [].into()),
        ];
        let facts = kinds.iter().filter_map(|f| self.known_fact(f));
        facts.chain(class.map(|t| Fact::Class(l, t))).collect()
    }

    /// The path `target` is, with the object it is a member of held in a temporary, as reading that
    /// twice could run a proxy's trap twice (`read_twice`): `facts`, known of it as it was, are
    /// known of it.
    pub(super) fn narrow_as(&mut self, target: &ast::Expr, facts: &[Fact]) {
        if facts.is_empty() {
            return;
        }
        let Some(l) = self.field_token(target) else {
            return;
        };
        facts.iter().for_each(|f| self.narrow(&f.about(l)));
    }

    /// `target` was written as [`Self::narrow_as`] says, and is not null if `facts` say so: where
    /// only that will do, as after a cast (`cast_narrowed`). Something else may replace the object
    /// meanwhile, and a read that takes any value (`const z = x.a.b`) gives what is there then.
    pub(super) fn narrow_written(&mut self, target: &ast::Expr, facts: &[Fact]) {
        let not_null = facts.iter().any(|f| matches!(f, Fact::NonNull(_)));
        if !not_null || !self.held_in_fields(target) {
            return;
        }
        if let Some(l) = self.field_token(target) {
            self.narrow(&Fact::Excludes(l, hir::Nothing::Both));
            let now = self.effects_now();
            self.f.written_paths.insert(l, now);
        }
    }

    /// What is known here about the variable or path `f` is about, as a fact of the same kind.
    fn known_fact(&self, f: &Fact) -> Option<Fact> {
        match f {
            Fact::NonNull(l) => self.is_narrowed(*l).then(|| f.clone()),
            Fact::Excludes(l, n) => {
                (self.is_narrowed(*l) || self.excludes(*l, *n)).then(|| f.clone())
            }
            Fact::NotBool(l, b) => self.not_bool(*l, *b).then(|| f.clone()),
            Fact::HasKey(l, k) => self.knows_key(*l, *k).then(|| f.clone()),
            Fact::Members(l, _) => (self.allowed_members(*l)).map(|vs| Fact::Members(*l, vs)),
            Fact::Class(l, _) => self.narrowed_class(*l).map(|t| Fact::Class(*l, t)),
            Fact::Literals(l, _) => match scope_known(&self.f.scopes, *l) {
                Some(k @ Known::Literals(_)) => Some(k.fact(*l)),
                _ => None,
            },
        }
    }

    /// `f` in a scope that starts with `facts`, and the facts that hold where it ends.
    fn ending_in<R>(&mut self, facts: &[Fact], f: impl FnOnce(&mut Self) -> R) -> (R, Vec<Fact>) {
        self.push_scope();
        facts.iter().for_each(|x| self.narrow(x));
        let r = f(self);
        let end = self.scope_end_facts();
        self.pop_scope();
        (r, end)
    }
}
