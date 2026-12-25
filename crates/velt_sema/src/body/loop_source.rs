//! `for (const x of e) body` and `for (const k in e) body` where the loop assigns a variable that
//! is narrowed where it starts (#5899): `xs`, a `number[] | null` known to be an array, in
//! `for (const x of xs) { xs = null; }`. Its body sees the variable as wide as it is declared,
//! since an iteration may run after the assignment, but `e` is evaluated once, before the first
//! one, and TypeScript gives it the type it has there. So it is held first:
//!
//! ```text
//! { const <src> = e; for (const x of <src>) body }
//! ```

use velt_syntax::ast::{self, ExprKind as E};

use super::assigned::{assigned_in_stmt, written_paths, Assigned};
use super::consume::Synth;
use super::for_entries::entries_object;
use super::FnCx;
use crate::hir::{self, LocalId, StmtKind as S};

impl FnCx<'_, '_> {
    /// The loop above for the `for…of` or `for…in` loop `s`, whose narrowing still stands;
    /// `false` (nothing written) for a loop whose source has the same type in its body.
    pub(super) fn loop_over_held(
        &mut self,
        s: &ast::Stmt,
        label: Option<&ast::Ident>,
        out: &mut Vec<hir::Stmt>,
    ) -> bool {
        let ast::StmtKind::ForOf { iter, .. } = &s.kind else {
            return false;
        };
        if !self.loses_narrowing(s) {
            return false;
        }
        // `xs.entries()` of an array walks `xs` (`for_entries.rs`): that is what is held.
        let entries = entries_object(iter).filter(|xs| {
            let ty = self.trial_with(|lw| lw.receiver_expr(xs).ty);
            ty.is_some_and(|t| self.method_exists(t, velt_common::std_key!(array_entry_at)))
        });
        let in_entries = entries.is_some();
        let src = for_in_object(iter).or(entries).unwrap_or(iter);
        // As the loops read it (`for_of_source`): the value a test found there.
        let Some(before) = self.trial_with(|lw| lw.receiver_expr(src).ty) else {
            return false;
        };
        let inside = self.trial_with(|lw| {
            lw.unnarrow_loop(s);
            lw.receiver_expr(src).ty
        });
        if inside == Some(before) {
            return false;
        }
        let n = self.f.locals.len();
        let syn = Synth::new(s.span, n);
        let held = format!("<loopsrc#{n}>");
        self.push_scope_until(s.span.hi);
        let mut stmts = vec![];
        let v = self.receiver_expr(src);
        let init = self.share_if_place(v);
        self.hidden_local(syn.ident(&held), init, false, &mut stmts);
        let mut lp = s.clone();
        if let ast::StmtKind::ForOf { iter, .. } = &mut lp.kind {
            let keys = for_in_object(iter).is_some();
            let at = match &mut iter.kind {
                E::Call { args, .. } if keys => &mut args[0],
                E::Call { callee, .. } if in_entries => match &mut callee.kind {
                    E::Member { object, .. } => object,
                    _ => unreachable!("ICE: `xs.entries()`"),
                },
                _ => iter,
            };
            *at = syn.name(&held);
        }
        self.loop_stmt(&lp, label, &mut stmts);
        self.pop_scope();
        let block = hir::Block {
            stmts,
            value: None,
            span: s.span,
        };
        Self::push(out, S::Block(block), s.span);
        true
    }

    /// A loop may run its body again after what it assigns: no narrowing of that holds in it.
    pub(super) fn unnarrow_loop(&mut self, s: &ast::Stmt) {
        self.unnarrow_assigned_in(s);
        self.unnarrow_written_in(s);
    }

    /// Does a narrowing stand that [`Self::unnarrow_loop`] of `s` ends?
    fn loses_narrowing(&mut self, s: &ast::Stmt) -> bool {
        let narrowed = |f: &super::frame::Frame, l: LocalId| {
            f.scopes.iter().any(|s| {
                s.narrowed.contains(&l)
                    || s.members.iter().any(|(x, _)| *x == l)
                    || s.classes.iter().any(|(x, _)| *x == l)
                    || s.excluded.iter().any(|(x, _)| *x == l)
            })
        };
        let mut names = Assigned::default();
        assigned_in_stmt(s, &mut names);
        for name in names.into_keys() {
            let mut scopes = self.f.scopes.iter().rev();
            let mut ls = self.global_tokens_named(name);
            ls.extend(scopes.find_map(|s| s.names.get(name).copied()));
            let fields: Vec<LocalId> = (ls.iter()).flat_map(|l| self.field_tokens_of(*l)).collect();
            if ls.iter().chain(&fields).any(|l| narrowed(&self.f, *l)) {
                return true;
            }
        }
        if self.f.field_tokens.is_empty() {
            return false;
        }
        let mut paths = vec![];
        written_paths(s, &mut paths);
        !paths.is_empty()
            && self
                .f
                .field_tokens
                .iter()
                .any(|t| narrowed(&self.f, t.token))
    }
}

/// The object a `for…in` goes over, of the parser's `Object.keys(o)` for it (whose callee spans
/// nothing).
pub(super) fn for_in_object(iter: &ast::Expr) -> Option<&ast::Expr> {
    let E::Call { callee, args, .. } = &iter.kind else {
        return None;
    };
    match (&callee.kind, args.as_slice()) {
        (E::Member { prop, .. }, [obj])
            if callee.span.lo == callee.span.hi && prop.name == "keys" =>
        {
            Some(obj)
        }
        _ => None,
    }
}
