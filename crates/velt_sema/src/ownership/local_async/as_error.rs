//! A generic argument that crosses as an error. A closure `(error: Error) => { throw error; }`
//! lets its parameter cross (what is thrown may be caught on another task), and so each value a call
//! through a function value may give it. Where that call is in generic code,
//!
//! ```text
//! function each<T>(v: T, f: (v: T) => void): void { f(v); }
//! ```
//!
//! `v` is of every type `each` is called with, and only at those that can be an `Error` does the
//! closure get it: an `each(window, show)` elsewhere puts no window on another thread. So `v`
//! crosses there as an error alone: its values at the instances, and from the callers, that can't be
//! one stay.
//!
//! Only where all of `v`'s values are known: it is a parameter, of the bare type `T`, of a named
//! function that is no value, no method a dispatched call may reach and not std's. Anything else
//! crosses whole, as does a `v` that crosses for another reason too, whichever came first.

use crate::ctx::Ctx;
use crate::defs::FnKind;
use crate::hir::{AdtKind, DefId, TyId, TyKind};

use super::graph::{Boundary, Graph, Node, Site, Why, CROSSES};
use super::Propagation;

/// Is `t` an error's class: `Error`, or one that extends it?
fn is_error(cx: &Ctx, t: TyId) -> bool {
    matches!(cx.ty.kind(t), TyKind::Adt(d, _) if cx.adt(*d).is_some_and(|a| a.kind == AdtKind::Class))
        && crate::error_message::error_class(cx, t).is_some()
}

/// Can no value of type `t` be an error? A function, a number, a string or an array is none, nor an
/// object of a class that extends no error's and has no `message`, nor `null`.
pub(super) fn no_error(cx: &Ctx, t: TyId) -> bool {
    if let Some(p) = cx.ty.opt_payload(t) {
        return no_error(cx, p);
    }
    match cx.ty.kind(t) {
        TyKind::Str
        | TyKind::Bool
        | TyKind::Int(_)
        | TyKind::Float(_)
        | TyKind::FnPtr { .. }
        | TyKind::Closure(_)
        | TyKind::Array(_) => true,
        TyKind::Adt(d, _) => no_error_class(cx, *d),
        _ => false,
    }
}

fn no_error_class(cx: &Ctx, d: DefId) -> bool {
    let mut at = Some(d);
    // A chain in error (a class extending itself) ends too.
    for _ in 0..64 {
        let Some(d) = at else { return true };
        let Some(a) = cx.adt(d).filter(|a| a.kind == AdtKind::Class) else {
            return false;
        };
        let named =
            a.methods.contains_key("message") || a.fields.iter().any(|f| f.name == "message");
        if named || cx.scopes[a.module].is_std {
            return false;
        }
        at = match a.base.map(|b| cx.ty.kind(b)) {
            Some(TyKind::Adt(b, _)) => Some(*b),
            Some(_) => return false,
            None => None,
        };
    }
    false
}

/// Is `n` a parameter all of whose values are known (module docs)?
fn known_param(cx: &Ctx, g: &Graph, n: usize) -> bool {
    let Node::Local(d, _) = g.nodes[n] else {
        return false;
    };
    let Some(f) = cx.try_fn(d) else { return false };
    let named = matches!(f.kind, FnKind::Free | FnKind::Method | FnKind::Static);
    named
        && !cx.scopes[f.module].is_library
        && g.wild.binary_search(&n).is_ok()
        && !g.held.referenced.contains(&d)
        && g.dispatched.binary_search_by_key(&d.0, |x| x.0).is_err()
        && !g.forced.get(n).copied().unwrap_or(false)
        && !g.std_inflows.contains_key(&n)
        && g.std_fed.binary_search(&n).is_err()
        && !g.reads.contains_key(&n)
        && !g.captures.contains_key(&n)
        // What the body assigns to it, or a capture of it, isn't what a caller passed.
        && g.srcs[n].iter().all(|(_, site)| site.is_some())
        && g.inflows[n].iter().all(|(_, site)| site.is_some())
}

impl Propagation {
    /// Argument `a` of a call through a function value crosses for `w`, as the parameter `param` of a
    /// closure the call may reach: as an error alone, where that is one and `a` is generic (module
    /// docs). False when it doesn't cross that way: then it crosses whole.
    pub(super) fn cross_as_error(
        &mut self,
        cx: &Ctx,
        g: &Graph,
        (a, param): (usize, usize),
        w: Why,
    ) -> bool {
        // One in a `shared(...)`, a `Mutex` or installed is followed for more than its type.
        let kept = matches!(
            w.boundary,
            Boundary::Shared | Boundary::Mutex | Boundary::Install
        );
        if kept || self.flags[a] & CROSSES != 0 || !is_error(cx, g.tys[param]) {
            return false;
        }
        // Each generic value on the way, with why it crosses: none of them crosses whole.
        let mut seen: Vec<(usize, Why)> = vec![(a, w)];
        let mut values: Vec<(usize, Why)> = vec![];
        let mut at = 0;
        while let Some(&(n, w)) = seen.get(at) {
            at += 1;
            let bare = matches!(cx.ty.kind(g.tys[n]), TyKind::Param(_));
            let known = match g.nodes[n] {
                Node::Arg(..) => {
                    !g.unknown[n] && g.inflows[n].is_empty() && !g.reads.contains_key(&n)
                }
                _ => known_param(cx, g, n),
            };
            if !bare || !known || seen.len() > 64 {
                return false;
            }
            for &(m, site) in &g.srcs[n] {
                let Some(w) = w.step(false, site) else {
                    continue;
                };
                match cx.ty.kind(g.tys[m]) {
                    TyKind::Param(_) if seen.iter().all(|(s, _)| *s != m) => seen.push((m, w)),
                    TyKind::Param(_) => {}
                    _ => values.push((m, w)),
                }
            }
        }
        for (n, w) in seen {
            let Node::Local(d, _) = g.nodes[n] else {
                continue;
            };
            // A stronger or a shallower reason replaces the first, as in `Propagation::set`.
            let known = self.as_error.get(&n).is_some_and(|old| {
                !w.replaces(old) && !(old.library && w.library && w.depth < old.depth)
            });
            if !known {
                self.as_error.insert(n, w);
                self.crossing += 1;
                // Values of unknown origin, at the instances that can be an error.
                if g.unknown[n] {
                    self.error_hits.push((d, g.tys[n], w));
                }
            }
        }
        for (m, w) in values {
            if !no_error(cx, g.tys[m]) {
                self.set(m, CROSSES, Some(w));
            }
        }
        true
    }

    /// Does the value of type `ty`, an argument that flows from node `n` over an edge of a wired
    /// call (`site`), cross as [`Self::cross_as_error`] says?
    pub(super) fn passes_error(
        &mut self,
        cx: &Ctx,
        g: &Graph,
        (m, n): (usize, usize),
        (site, w): (Site, Why),
    ) -> bool {
        site.is_some()
            && matches!(g.nodes[m], Node::Arg(..))
            && self.cross_as_error(cx, g, (m, n), w)
    }
}
