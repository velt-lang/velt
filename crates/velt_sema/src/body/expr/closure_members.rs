//! An arrow checked against a union of function types (`(() => void) | (() => Promise<void>)`):
//! the member it is typed by, the first it type-checks against (closure.rs `closure`), each try
//! rolled back. A `void` member doesn't fit an arrow whose body or a `return` gives a promise
//! when another member returns one: it would drop the promise (#3644, #3710).

use velt_syntax::ast;

use crate::body::FnCx;
use crate::hir::{self, TyId};

impl FnCx<'_, '_> {
    /// The first of `members` that arrow `e` type-checks against (each try is rolled back), or
    /// the first one, whose errors the real check then reports.
    pub(super) fn member_by_trial(
        &mut self,
        e: &ast::Expr,
        members: &[TyId],
        escaping: bool,
    ) -> TyId {
        // Remembered per arrow, members and the types of the enclosing locals it names, as
        // narrowed here: an arrow nested in one being tried is tried once, not once per try of
        // each enclosing arrow (exponential in the nesting), unless a local it uses has another
        // type in this try (`(x) => { const y = x; show(() => y); }`, `x` a number, then a string). Locals
        // it doesn't name (the enclosing arrows' other locals) don't change how it checks.
        let key = (e.span, members.to_vec(), self.named_local_types(e));
        if let Some(&m) = self.member_choices.get(&key) {
            return m;
        }
        let m = self.first_fitting(e, members, escaping);
        self.member_choices.insert(key, m);
        m
    }

    fn first_fitting(&mut self, e: &ast::Expr, members: &[TyId], escaping: bool) -> TyId {
        // A member returning a promise, for a body or a `return` that gives one: a `void` member
        // would drop it (`pull: (c) => p.then(...)`, whose rejection must reach the stream).
        let promising = members.iter().any(|&m| self.returns_promise(m));
        for &m in members {
            let mark = crate::body::recheck::Mark::here(self.cx);
            let frames = self.trial_frames();
            let diags = self.cx.diags.len();
            let saved = self.dropped_promise.replace((e.span, false));
            let h = self.closure(e, Some(m), escaping);
            let dropped = matches!(self.dropped_promise, Some((_, true)));
            self.dropped_promise = saved;
            let fits = h.ty == m || self.same_but_throws(h.ty, m);
            let ok = self.cx.diags.len() == diags && fits && !(dropped && promising);
            mark.rollback(self.cx);
            self.restore_trial_frames(frames);
            if ok {
                return m;
            }
        }
        members[0]
    }

    /// Are `a` and `b` function types alike but for what their calls throw? An `async` arrow's
    /// call throws nothing, where a member returning a promise has the site of a function type
    /// written without `throws` for what a call throws before its promise exists (`fn_types`):
    /// the arrow fits it, as it fits that type alone.
    fn same_but_throws(&self, a: TyId, b: TyId) -> bool {
        match (self.cx.ty.kind(a), self.cx.ty.kind(b)) {
            (
                hir::TyKind::FnPtr {
                    params: p,
                    ret: r,
                    rest: x,
                    ..
                },
                hir::TyKind::FnPtr {
                    params: q,
                    ret: s,
                    rest: y,
                    ..
                },
            ) => p == q && r == s && x == y,
            _ => false,
        }
    }

    /// Does the function type `m` return a promise (or a promise or nothing)?
    fn returns_promise(&self, m: TyId) -> bool {
        match self.cx.ty.kind(m) {
            hir::TyKind::FnPtr { ret, .. } => self.holds_promise(*ret),
            _ => false,
        }
    }

    /// A value of type `t` dropped by the body or a `return` of the arrow being tried
    /// (`first_fitting`), not of an arrow nested in it: a promise marks the try (#3686, #3710).
    pub(in crate::body) fn note_dropped(&mut self, t: TyId) {
        let at = self.f.return_site.closure_at;
        let promise = self.holds_promise(t);
        if let Some((tried, dropped)) = &mut self.dropped_promise {
            if at == Some(*tried) && promise {
                *dropped = true;
            }
        }
    }

    /// Is `t` a promise type, or an optional one (`Promise<void> | undefined`)?
    pub(super) fn holds_promise(&self, t: TyId) -> bool {
        match self.cx.ty.kind(t) {
            hir::TyKind::Promise(..) => true,
            hir::TyKind::Option(x, _) => matches!(self.cx.ty.kind(*x), hir::TyKind::Promise(..)),
            _ => false,
        }
    }
}
