//! A value that crosses as an error alone. A closure `(error: Error) => { throw error; }` lets its
//! parameter cross (what is thrown may be caught on another task), and so each value a call may give
//! it. Where that one is an `any` or a generic function's `T`,
//!
//! ```text
//! function each<T>(v: T, f: (v: T) => void): void { f(v); }
//! ```
//!
//! its type says nothing of what it is, but only an error ever gets to `error`: an `each(window,
//! show)` elsewhere puts no window on another thread, nor does every value the program holds as an
//! `any` go where one is given as an `Error`. So the value crosses with `Why::error` there: what is
//! found to flow into it and can't be an error stays, whether it is followed by the graph, by the
//! function's instances or as what the program made dynamic. An error that is found crosses with
//! all it holds.
//!
//! What another reason needs whole crosses so, whichever came first.

use crate::ctx::Ctx;
use crate::hir::{AdtKind, DefId, TyId, TyKind};

use super::graph::{Boundary, Graph, Node, Why, CROSSES};
use super::{types, Propagation};

/// Is `t` an error's class: `Error`, or one that extends it?
fn is_error(cx: &Ctx, t: TyId) -> bool {
    matches!(cx.ty.kind(t), TyKind::Adt(d, _) if cx.adt(*d).is_some_and(|a| a.kind == AdtKind::Class))
        && crate::error_message::error_class(cx, t).is_some()
}

/// Can no value of type `t` be an error? A function, a number, a string or an array is none, nor an
/// object, of a class or a literal's, that extends no error's and has no `message`, nor `null`. Only
/// an `Error` or a `Proxy` is taken as an `Error` where one that is held as `any` becomes one.
pub(super) fn no_error(cx: &Ctx, t: TyId) -> bool {
    if let Some(p) = cx.ty.opt_payload(t) {
        return no_error(cx, p);
    }
    if let Some(all) = members(cx, t) {
        return all.into_iter().all(|m| no_error(cx, m));
    }
    match cx.ty.kind(t) {
        TyKind::Str
        | TyKind::Bool
        | TyKind::Int(_)
        | TyKind::Float(_)
        | TyKind::FnPtr { .. }
        | TyKind::Closure(_)
        | TyKind::Array(_)
        | TyKind::Tuple(_)
        | TyKind::Map(..) => true,
        TyKind::Adt(d, _) => no_error_class(cx, *d),
        _ => false,
    }
}

fn no_error_class(cx: &Ctx, d: DefId) -> bool {
    let mut at = Some(d);
    // A chain in error (a class extending itself) ends too.
    for _ in 0..64 {
        let Some(d) = at else { return true };
        let Some(a) = cx.adt(d) else {
            return false;
        };
        let taken = [cx.prelude_adt("Error"), cx.prelude_adt("Proxy")];
        let named =
            a.methods.contains_key("message") || a.fields.iter().any(|f| f.name == "message");
        if named || taken.contains(&Some(d)) {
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

/// The type of the class `Error`, if the program has it.
pub(super) fn class(cx: &mut Ctx) -> Option<TyId> {
    let d = cx.prelude_adt("Error")?;
    Some(cx.ty.intern(TyKind::Adt(d, vec![])))
}

/// Does a type not say whether a value of it is an error, or gives one: a type parameter, a
/// dynamic type, a union, a promise (awaited, it is what it settles with), or one that may be
/// missing?
fn open(cx: &Ctx, t: TyId) -> bool {
    let t = cx.ty.opt_payload(t).unwrap_or(t);
    matches!(cx.ty.kind(t), TyKind::Param(_) | TyKind::Promise(..))
        || types::is_dynamic(cx, t)
        || matches!(cx.ty.kind(t), TyKind::Adt(d, _) if cx.enum_info(*d).is_some_and(|e| e.is_union))
}

/// The members of union type `t`.
fn members(cx: &Ctx, t: TyId) -> Option<Vec<TyId>> {
    let TyKind::Adt(d, args) = cx.ty.kind(t) else {
        return None;
    };
    // A generic one's members are written with its own parameters.
    let e = cx.enum_info(*d).filter(|e| e.is_union && args.is_empty())?;
    let all = e.variants.iter().flat_map(|v| v.payload.iter().copied());
    Some(all.collect())
}

/// `w` for what flows into a value of type `to` that crosses for it: an error alone, where that is
/// one. One in a `shared(...)`, a `Mutex` or installed is followed for more than its type.
pub(super) fn into(cx: &Ctx, to: TyId, w: Why) -> Why {
    let kept = matches!(
        w.boundary,
        Boundary::Shared | Boundary::Mutex | Boundary::Install
    );
    Why {
        error: !kept && (w.error || is_error(cx, cx.ty.opt_payload(to).unwrap_or(to))),
        ..w
    }
}

/// `w` for a value of type `t`: one whose type says what it is crosses whole. `None` if it crosses
/// as an error alone and is none.
pub(super) fn at_type(cx: &Ctx, t: TyId, w: Why) -> Option<Why> {
    if w.error && no_error(cx, t) {
        return None;
    }
    Some(Why {
        error: w.error && open(cx, t),
        ..w
    })
}

/// Does what flows into a value of type `t` that crosses for `w` cross as an error alone?
pub(super) fn takes_errors(cx: &Ctx, t: TyId, w: Option<Why>) -> bool {
    w.is_some_and(|w| into(cx, t, w).error)
}

impl Propagation {
    /// Has a crossing for `w` anything to add at node `n`: it doesn't cross yet, or as an error alone?
    pub(super) fn may_add(&self, n: usize, w: Option<Why>) -> bool {
        self.flags[n] & CROSSES == 0
            || self.why[n].is_some_and(|old| old.error) && !w.is_some_and(|w| w.error)
    }

    /// The value of node `n` crosses for `w`, as what flows into the crossing node `to`, if one:
    /// an error alone where that is all `to` takes. `whole`: it is the value itself that flows, and
    /// not perhaps a part of it (an object matched by a pattern). False if it doesn't cross.
    pub(super) fn flow(
        &mut self,
        cx: &Ctx,
        g: &Graph,
        n: usize,
        to: Option<usize>,
        w: Why,
        whole: bool,
    ) -> bool {
        let w = to.map_or(w, |to| into(cx, g.tys[to], w));
        let whole = whole || matches!(g.nodes[n], Node::Arg(..) | Node::DArg(..) | Node::Dyn(_));
        let w = match at_type(cx, g.tys[n], w) {
            Some(w) => w,
            None if whole => return false,
            None => Why { error: false, ..w },
        };
        if let Some(to) = to {
            super::labels::link(g, n, to, w.error, if whole { "itself" } else { "edge" });
        }
        self.put(n, CROSSES, Some(w));
        true
    }

    /// [`Self::flow`] of the value of node `n` itself into `to`; whether that changed anything.
    pub(super) fn flow_from(
        &mut self,
        cx: &Ctx,
        g: &Graph,
        n: usize,
        to: usize,
        w: Option<Why>,
    ) -> bool {
        self.flow_into(cx, g, n, g.tys[to], w)
    }

    /// [`Self::flow_from`] into a value of type `to`.
    pub(super) fn flow_into(
        &mut self,
        cx: &Ctx,
        g: &Graph,
        n: usize,
        to: TyId,
        w: Option<Why>,
    ) -> bool {
        let before = self.crossing;
        match w {
            Some(w) => {
                self.flow(cx, g, n, None, into(cx, to, w), true);
            }
            None => self.set(n, CROSSES, None),
        }
        self.crossing != before
    }

    /// What a crossing value of type `t` holds crosses with it, by its type; as an error alone, what
    /// an error among it holds.
    pub(super) fn push_root(&mut self, cx: &Ctx, t: TyId, w: Why) {
        if !w.error {
            return self.roots.push((t, w));
        }
        let mut work = vec![t];
        while let Some(t) = work.pop() {
            let t = cx.ty.opt_payload(t).unwrap_or(t);
            match cx.ty.kind(t) {
                // What a promise rejects with is thrown (`types::throws_dynamic`).
                TyKind::Promise(v, e) => work.extend([*v, *e]),
                _ if no_error(cx, t) => {}
                _ => match members(cx, t) {
                    Some(all) => work.extend(all),
                    None => self.roots.push((t, Why { error: false, ..w })),
                },
            }
        }
    }

    /// A value of a type not known crosses: it may hold any closure, or as an error, be any error.
    pub(super) fn push_wild(&mut self, w: Why) {
        match (w.error, self.error_ty) {
            (true, Some(t)) => self.roots.push((t, Why { error: false, ..w })),
            (true, None) => {}
            (false, _) => self.wild.push(w),
        }
    }
}
