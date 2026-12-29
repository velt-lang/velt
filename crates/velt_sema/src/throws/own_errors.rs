//! Does the `any` a function throws come from its calls through `any` alone (`any_calls`)? The
//! errors a function throws beside such a call are one `any` with the call's, so its error type
//! doesn't tell: the sources do. Asked of one check's types: an error a later check finds is in the
//! source's type there, and asked about again.

use rustc_hash::FxHashSet;
use velt_common::Span;

use super::infer::src_final;
use crate::ctx::Ctx;
use crate::defs::ThrowSrc;
use crate::hir::{DefId, TyId};

impl Ctx<'_> {
    /// Does function `d` throw only what `allowed` holds, beside what its calls through `any` and
    /// those of the functions it calls do? No where a source doesn't say: an `any` from a
    /// promise, from a function value or from an interface's method may stand for any error.
    pub(super) fn only_any_calls_beside(&mut self, d: DefId, allowed: Option<TyId>) -> bool {
        self.beside_any_calls(d, allowed, &mut FxHashSet::default())
    }

    /// For a function `d` that throws `m`, the `any` of calls through `any`: an error it throws
    /// itself, by a `throw` or a call whose type names it, that `allowed` doesn't hold, and where.
    /// The two are one `any` in its error type.
    pub(super) fn named_beside_any(
        &mut self,
        d: DefId,
        m: TyId,
        allowed: Option<TyId>,
    ) -> Option<(TyId, Span)> {
        if Some(m) != self.any_error() {
            return None;
        }
        let srcs = self.fn_info(d).throw_srcs.clone();
        srcs.iter().find_map(|s| {
            let t = src_final(self, s).map(|t| self.solved_type(t))?;
            let named = (self.error_members(t).into_iter()).find(|&t| {
                t != m && !self.ty.is_bottom(t) && self.error_outside(allowed, Some(t)).is_some()
            })?;
            Some((named, s.span()))
        })
    }

    fn beside_any_calls(
        &mut self,
        d: DefId,
        allowed: Option<TyId>,
        seen: &mut FxHashSet<DefId>,
    ) -> bool {
        // A recursion throws what the rest of it does.
        if !seen.insert(d) {
            return true;
        }
        let Some(f) = self.try_fn(d) else {
            return false;
        };
        let srcs = f.throw_srcs.clone();
        !srcs.is_empty() && srcs.iter().all(|s| self.src_allowed(s, allowed, seen))
    }

    fn src_allowed(
        &mut self,
        s: &ThrowSrc,
        allowed: Option<TyId>,
        seen: &mut FxHashSet<DefId>,
    ) -> bool {
        if matches!(s, ThrowSrc::AnyCall(_)) {
            return true;
        }
        let t = src_final(self, s).map(|t| self.solved_type(t));
        if self.error_outside(allowed, t).is_none() {
            return true;
        }
        let any = self.any_error();
        let holds_any =
            t.is_some_and(|t| self.error_members(t).into_iter().any(|m| Some(m) == any));
        match s {
            // Its sources are written in its own type parameters.
            ThrowSrc::Call(g, targs, _) if holds_any && targs.is_empty() => {
                self.call_allowed(*g, allowed, seen)
            }
            _ => false,
        }
    }

    /// `beside_any_calls` of what a call of `g` may run: `g`, or for a method that others override
    /// or implement, any of them.
    fn call_allowed(
        &mut self,
        g: DefId,
        allowed: Option<TyId>,
        seen: &mut FxHashSet<DefId>,
    ) -> bool {
        let groups = self.throw_groups();
        let Some(i) = groups.group_of(g) else {
            return self.beside_any_calls(g, allowed, seen);
        };
        let members = groups.list[i].members.clone();
        members.into_iter().all(|m| {
            // One that throws nothing, or has no body. (A finished unit's keeps no sources.)
            let nothing = m.0 >= self.unit_base
                && (self.try_fn(m))
                    .is_some_and(|f| f.throw_srcs.is_empty() && f.declared_throws.is_none());
            nothing || self.beside_any_calls(m, allowed, seen)
        })
    }
}
