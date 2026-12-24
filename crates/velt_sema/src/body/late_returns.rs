//! `try { o.n = 9; } catch (e) { return (e as Error).message; } return "ok";` in a function whose
//! result type is inferred. The `catch` takes the `TypeError` of a check only when the function's
//! result is the same without it (`expr/catch_any.rs`), which an earlier `return` tells at once. A
//! later one is known when the body has been checked: a `catch` that needed no more than that
//! ([`FnCx::wants_returned`]) is noted there ([`FnCx::late_returned`]), and the body is checked
//! again with it taking the error ([`decide`]).

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::Span;

use super::FnCx;
use crate::any::Dynamic;
use crate::ctx::Ctx;
use crate::hir::{DefId, TyId, TyKind};

/// The `catch`es of the body being checked, by the span of their block.
#[derive(Default)]
pub(crate) struct LateReturns {
    /// Those that take the error, as the check before found.
    granted: FxHashSet<Span>,
    /// Those that return values of these types, which no `return` before them gives.
    wanted: Vec<(Span, Vec<TyId>)>,
    /// Those of `wanted` that another `return` gives the types of.
    found: Vec<Span>,
    /// One that takes the error returns a type no other `return` gives any more.
    broken: bool,
}

/// What is known of the bodies that are checked again.
#[derive(Clone, Default)]
pub(crate) struct Decided {
    granted: FxHashMap<DefId, FxHashSet<Span>>,
    /// What the last check found, and whether what it was given still held.
    found: FxHashMap<DefId, (Vec<Span>, bool)>,
    /// The bodies that don't check with what was found: it is left out.
    refused: FxHashSet<DefId>,
}

impl Decided {
    /// Forgets the body `def`, which was edited.
    pub(crate) fn forget(&mut self, def: DefId) {
        self.granted.remove(&def);
        self.refused.remove(&def);
    }
}

impl FnCx<'_, '_> {
    /// Starts the check of `def`'s body with what the one before found.
    pub(super) fn late_returns_of(&mut self, def: DefId) {
        if let Some(g) = self.cx.late_returns.granted.get(&def) {
            self.late_returns.granted = g.clone();
        }
    }

    /// Notes what the check of `def`'s body found.
    pub(super) fn late_returns_done(&mut self, def: DefId) {
        let l = std::mem::take(&mut self.late_returns);
        if l.broken || !l.found.is_empty() {
            self.cx.late_returns.found.insert(def, (l.found, l.broken));
        }
    }

    /// Do the `return`s of the `catch` at `at`, which give values of the types `tys` that no
    /// `return` before it gives, leave the function's result as it is? Noted for the end of the
    /// body when that isn't known (not in std, whose check leaves nothing to check again).
    pub(super) fn wants_returned(&mut self, at: Span, tys: Vec<TyId>) -> bool {
        if self.cx.scopes[self.module].is_std {
            return false;
        }
        self.late_returns.wanted.push((at, tys));
        self.late_returns.granted.contains(&at)
    }

    /// At the end of a body at `body` whose result is inferred, with the values it returns known:
    /// which `catch`es in it needed the type of a later one?
    pub(super) fn late_returned(&mut self, values: &[super::returns::Value], body: Span) {
        let within =
            |s: Span, outer: Span| s.file == outer.file && outer.lo <= s.lo && s.hi <= outer.hi;
        let (mine, rest) = std::mem::take(&mut self.late_returns.wanted)
            .into_iter()
            .partition(|(at, _)| within(*at, body));
        self.late_returns.wanted = rest;
        let mine: Vec<(Span, Vec<TyId>)> = mine;
        for (at, tys) in mine {
            let others = values.iter().filter(|v| !within(v.span, at)).map(|v| v.ty);
            let others: Vec<TyId> = others.filter(|t| *t != self.cx.ty.never).collect();
            let any = |t: &TyId| self.cx.dynamic(*t) == Some(Dynamic::Any);
            let given = others.iter().any(any)
                || (tys.iter()).all(|t| others.iter().any(|o| self.converts(*t, *o)));
            match (given, self.late_returns.granted.contains(&at)) {
                (true, false) => self.late_returns.found.push(at),
                (false, true) => self.late_returns.broken = true,
                _ => {}
            }
        }
    }
}

impl Ctx<'_> {
    /// Is `t` a value made from a `never` one: `never` itself, or an array, a tuple or an object
    /// literal with one in it (`{ ok: false, why: e.message }` of an `e` of type `never`)?
    pub(super) fn holds_never(&mut self, t: TyId) -> bool {
        let (mut stack, mut seen) = (vec![t], FxHashSet::default());
        while let Some(t) = stack.pop() {
            if !seen.insert(t) {
                continue;
            }
            match self.ty.kind(t).clone() {
                TyKind::Never => return true,
                TyKind::Array(e) | TyKind::Option(e, _) => stack.push(e),
                TyKind::Tuple(es) => stack.extend(es),
                TyKind::Adt(d, args) => {
                    let fields = self.shape_fields(d, &args).unwrap_or_default();
                    stack.extend(fields.into_iter().map(|(_, t, _)| t));
                }
                _ => {}
            }
        }
        false
    }
}

/// Whether `def`'s body is checked again: its last check, which reported errors when `failed`,
/// found a `catch` that can take a `TypeError`, or doesn't check with one found before.
pub(crate) fn decide(cx: &mut Ctx, def: DefId, failed: bool) -> bool {
    let k = &mut cx.late_returns;
    let (found, broken) = k.found.remove(&def).unwrap_or_default();
    if k.refused.contains(&def) {
        return false;
    }
    if failed || broken {
        let had = k.granted.remove(&def).is_some();
        if had {
            k.refused.insert(def);
        }
        return had;
    }
    if found.is_empty() {
        return false;
    }
    let granted = k.granted.entry(def).or_default();
    let before = granted.len();
    granted.extend(found);
    granted.len() > before
}

#[cfg(test)]
impl crate::units::codec::unit::Fresh for Decided {
    fn shape(&self) -> String {
        let n = self.granted.len() + self.found.len() + self.refused.len();
        n.to_string()
    }
}
