//! Which closure literals a crossing function type may stand for.

use crate::ctx::Ctx;
use crate::hir::{DefId, TyId};

use super::graph::Graph;
use super::types;

/// May closure literal `l` (its type, or one of its instantiations) be a value of crossing function
/// type `t`? A callback wrapper of an async closure (`body/expr/callback.rs`) is matched by the
/// async closure's type `wrapped`, or by its own only where nothing generic stands for it; a sync
/// closure the same strict way (`resolve`'s `(T) => void` stands for no sync callback the user
/// stores).
pub(super) fn lit_matches(cx: &Ctx, wrapped: Option<TyId>, sync: bool, l: TyId, t: TyId) -> bool {
    match wrapped {
        Some(inner) => {
            types::may_be(cx, inner, t)
                || (!types::mentions_param(cx, t) && types::may_be(cx, l, t))
        }
        None if sync => !types::mentions_param(cx, t) && types::may_be(cx, l, t),
        None => types::may_be(cx, l, t),
    }
}

/// The function that closure `c` is written in, outside every closure (`c` itself if it is no
/// closure).
pub(super) fn outermost(g: &Graph, mut c: DefId) -> DefId {
    let mut hops = 0;
    while let (Some(&p), true) = (g.parent.get(&c), hops < 64) {
        c = p;
        hops += 1;
    }
    c
}
