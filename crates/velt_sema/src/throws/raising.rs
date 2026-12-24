//! The `TypeError`s of Velt's own checks that leave a function (#5594): a member of `null`
//! through `any`, a conversion out of an `any` that doesn't fit, a call of what is no function, a
//! write to a frozen value (`body::expr::catch_any`). They are in no function's error type:
//! written `throws` clauses, function types and diagnostics know nothing of them. A `catch` takes
//! one raised in a function its `try` calls all the same, as in JavaScript: lowering calls a
//! second instance of such a function there, whose error type holds a `TypeError` too
//! (`hir::Program::raisers`, velt_vir any_not_fn.rs). Every other call is the code it was, and
//! stops the program with the error's message.
//!
//! Followed are direct calls of the program's functions and methods, not those of async
//! functions and generators, nor of function values.

use rustc_hash::{FxHashMap, FxHashSet};

use crate::ctx::Ctx;
use crate::defs::{FnKind, ThrowSrc};
use crate::hir::{DefId, TyId, TyKind};

impl Ctx<'_> {
    /// Can the errors function `d`'s own code raises leave it: a function or method of the
    /// program's that runs when it is called?
    fn raising_kind(&self, d: DefId) -> bool {
        self.try_fn(d).is_some_and(|f| {
            let sync = !f.is_async && !f.is_generator && f.kind != FnKind::Closure;
            sync && !self.scopes[f.module].is_std
        })
    }

    /// May a direct call among `srcs` raise such an error (module docs)? The bodies called are
    /// checked on demand; one being checked now (recursion) counts as raising nothing.
    pub(crate) fn srcs_raise(&mut self, srcs: &[ThrowSrc]) -> bool {
        let mut seen = FxHashSet::default();
        let mut todo: Vec<DefId> = called(srcs).collect();
        while let Some(d) = todo.pop() {
            if !seen.insert(d) || !self.raising_kind(d) {
                continue;
            }
            crate::body::ensure_body(self, d);
            if self.fault_fns.contains(&d) {
                return true;
            }
            if let Some(f) = self.try_fn(d) {
                todo.extend(called(&f.throw_srcs));
            }
        }
        false
    }

    /// `hir::Program::raisers`, once every error type is known.
    pub(crate) fn raisers(&mut self) -> FxHashMap<DefId, TyId> {
        let mut out = FxHashMap::default();
        if self.fault_fns.is_empty() {
            return out;
        }
        let Some(te) = self.prelude_adt("TypeError") else {
            return out;
        };
        let te = self.ty.intern(TyKind::Adt(te, vec![]));
        let fns: Vec<DefId> = (self.unit_fns().into_iter())
            .filter(|&d| self.raising_kind(d))
            .collect();
        let mut callers: FxHashMap<DefId, Vec<DefId>> = FxHashMap::default();
        for &d in &fns {
            for g in called(&self.fn_info(d).throw_srcs) {
                callers.entry(g).or_default().push(d);
            }
        }
        let mut todo: Vec<DefId> = (fns.iter().copied())
            .filter(|d| self.fault_fns.contains(d))
            .collect();
        let mut raising: FxHashSet<DefId> = todo.iter().copied().collect();
        while let Some(d) = todo.pop() {
            for &c in callers.get(&d).into_iter().flatten() {
                if raising.insert(c) {
                    todo.push(c);
                }
            }
        }
        for d in fns.into_iter().filter(|d| raising.contains(d)) {
            let own = self.fn_throws(d);
            let all: Vec<TyId> = own.into_iter().chain([te]).collect();
            if let Some(t) = self.error_union(&all) {
                out.insert(d, t);
            }
        }
        out
    }
}

/// The functions `srcs` call directly.
fn called(srcs: &[ThrowSrc]) -> impl Iterator<Item = DefId> + '_ {
    srcs.iter().filter_map(|s| match s {
        ThrowSrc::Call(d, ..) => Some(*d),
        _ => None,
    })
}
