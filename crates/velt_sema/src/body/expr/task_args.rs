//! What a spawned or an async call takes over of its arguments (`tasks`).

use velt_common::{Diagnostic, Span};

use super::tasks::{arg_place, spawned_calls};
use crate::body::places::is_place;
use crate::body::{FnCx, LocalKind};
use crate::hir::{self, Callee, ExprKind as H};

impl FnCx<'_, '_> {
    /// `spawn(g())` through a function value `g` (also in either branch of a conditional): the
    /// task needs `g`'s captures of its own. `g` is taken (a soft move): moved to the task when
    /// this is its last use, so a capture nothing else uses moves with it, and shared, then
    /// copied for the task, when `g` is used again (velt_vir callee.rs `call_indirect`).
    pub(super) fn hand_on_spawned_callee(&mut self, p: &mut hir::Expr) {
        match &mut p.kind {
            H::If { then, els, .. } => {
                self.hand_on_spawned_callee(then);
                self.hand_on_spawned_callee(els);
            }
            H::Block(b) if b.stmts.is_empty() => {
                if let Some(v) = b.value.as_deref_mut() {
                    self.hand_on_spawned_callee(v);
                }
            }
            H::Call {
                callee: Callee::Indirect(f),
                ..
            } if is_place(f) => {
                crate::body::places::set_place_mode(f, hir::UseMode::Move);
                self.f.soft_moves.push(f.span);
            }
            _ => {}
        }
    }

    /// `spawn(f(args))` transfers the call's arguments (the receiver included) to the task's
    /// thread, copying what the caller still shares: none may hold a generator.
    pub(super) fn no_spawned_generators(&mut self, h: &hir::Expr) {
        let H::Call { args, .. } = &h.kind else {
            return;
        };
        let mut calls = vec![];
        if let Some(p) = args.first() {
            spawned_calls(p, &mut calls);
        }
        let mut checks = vec![];
        for a in calls.into_iter().flatten() {
            let (place, coerced) = arg_place(a);
            let using = match place.kind {
                H::Local(l, _) => self.local_kind(l) == LocalKind::Using,
                _ => false,
            };
            checks.push((a.ty, a.span, place.span, coerced.map(|c| c.ty), using));
        }
        for (t, at, pspan, coerced, using) in checks {
            self.no_generator_copy(t, crate::body::GenCopy::Task, at);
            // A generator behind an interface value made here (`spawn(sum(gen()))` with
            // `sum(it: Iterable<T>)`): the same.
            if let Some(inner) = coerced.filter(|c| self.cx.holds_generator(*c)) {
                self.no_generator_copy(inner, crate::body::GenCopy::Task, at);
            }
            // A `using` variable is not shared with a task (its copy there would be disposed
            // too): moving it is the usual error.
            if using {
                self.f.using_shares.retain(|(s, _)| *s != pspan);
                self.f.soft_moves.retain(|s| *s != pspan);
            }
        }
    }

    /// Record that `place`, an object passed to an owned receiver or parameter, is shared with
    /// the call when it is used again (`FnInfo::soft_moves`). A `using` variable (other than
    /// its own `await using` cleanup) only with an async call awaited where it is made
    /// ([`awaited_using_shares`](Self::awaited_using_shares)): a stored promise would keep it
    /// past its block's end, where it is disposed. Moving one into a sync call stays an error.
    pub(super) fn soft_move(&mut self, place: &hir::Expr, is_async: bool) {
        if let H::Local(l, _) = place.kind {
            let decl = self.f.locals[l.0 as usize].span;
            let sync_using = self.local_kind(l) == LocalKind::Using && !self.awaited_using(place);
            if sync_using && place.span != decl {
                if is_async {
                    self.f.using_shares.push((place.span, l));
                }
                return;
            }
        }
        self.f.soft_moves.push(place.span);
    }

    /// Is `place` an `await using` variable? Its block awaits its `[Symbol.asyncDispose]()`
    /// at the end whoever shares it, so a stored promise may share it.
    fn awaited_using(&self, place: &hir::Expr) -> bool {
        matches!(place.kind, H::Local(l, _) if self.f.await_using.contains(&l))
    }

    /// `await call(...)`: the `using` variables passed to the call itself may be shared.
    pub(crate) fn awaited_using_shares(&mut self, h: &hir::Expr) {
        let H::Call { args, .. } = &h.kind else {
            return;
        };
        let spans: Vec<Span> = args.iter().map(|a| arg_place(a).0.span).collect();
        let pending = std::mem::take(&mut self.f.using_shares);
        for (s, l) in pending {
            match spans.contains(&s) {
                true => self.f.soft_moves.push(s),
                false => self.f.using_shares.push((s, l)),
            }
        }
    }

    /// End of a body: a `using` variable passed to an async call that is not awaited where it
    /// is made is an error.
    pub(crate) fn finish_using_shares(&mut self) {
        for (s, l) in std::mem::take(&mut self.f.using_shares) {
            let local = &self.f.locals[l.0 as usize];
            let (name, decl) = (local.name.clone(), local.span);
            self.cx.error(
                Diagnostic::error(
                    format!("`{name}` is declared with `using`: an async call that keeps it must be awaited here"),
                    s,
                )
                .with_label(decl, "declared with `using` here")
                .with_note(format!(
                    "`{name}` is disposed at the end of its block, and a stored or returned promise could still be using it then: await the call here (`await ...`), or declare `{name}` with `const` to keep it as long as the promise needs it"
                )),
            );
            // Reported: not again as a move out of the `using` declaration.
            self.f.soft_moves.push(s);
        }
    }
}
