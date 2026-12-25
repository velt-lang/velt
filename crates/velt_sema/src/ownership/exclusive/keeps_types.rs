//! The types of a body `keeps.rs` follows, in the terms of the call it started from: the `T` of
//! std's `slice` is the element type of the array it was called on, so an element it shares is
//! not taken for the array.

use std::rc::Rc;

use crate::ctx::Ctx;
use crate::hir::{TyId, TyKind};

/// What each type parameter of a followed body stands for: `None` where that is not known. The
/// body the walk starts in has its own ([`Args::OWN`]).
#[derive(Clone, Default, PartialEq, Eq, Hash)]
pub(super) struct Args(Option<Rc<[Option<TyId>]>>);

impl Args {
    /// The parameters of the body the walk starts in.
    pub const OWN: Args = Args(None);

    /// Of a body whose parameters nothing says.
    pub fn unknown() -> Args {
        Args(Some(Rc::new([])))
    }

    /// Of a function called with the type arguments `args` from a body with these.
    pub fn of_call(&self, cx: &Ctx, args: &[TyId]) -> Args {
        Args(Some(args.iter().map(|t| self.known(cx, *t)).collect()))
    }

    /// The type `t` of this body stands for, if it is no more than a parameter or has none.
    fn known(&self, cx: &Ctx, t: TyId) -> Option<TyId> {
        match (&self.0, cx.ty.kind(t)) {
            (None, _) => Some(t),
            (Some(a), TyKind::Param(p)) => a.get(*p as usize).copied().flatten(),
            _ => params(cx, t).is_empty().then_some(t),
        }
    }

    /// May a value of type `t` of this body be one of type `w` of the body the walk started in?
    pub fn may_be(&self, cx: &Ctx, t: TyId, w: TyId) -> bool {
        let all = |ts: &[TyId], ws: &[TyId]| {
            ts.len() == ws.len() && ts.iter().zip(ws).all(|(t, w)| self.may_be(cx, *t, *w))
        };
        match (cx.ty.kind(t), cx.ty.kind(w)) {
            _ if t == w && (self.0.is_none() || params(cx, t).is_empty()) => true,
            (TyKind::Param(p), _) => match &self.0 {
                // Any type but one made of it (`T` is no `T[]`).
                None => !params(cx, w).contains(p),
                Some(_) => self.known(cx, t).is_none_or(|t| Args::OWN.may_be(cx, t, w)),
            },
            (_, TyKind::Param(q)) => self.0.is_some() || !params(cx, t).contains(q),
            (TyKind::Array(t), TyKind::Array(w))
            | (TyKind::Shared(t), TyKind::Shared(w))
            | (TyKind::Ptr(t), TyKind::Ptr(w))
            | (TyKind::Option(t, _), TyKind::Option(w, _)) => self.may_be(cx, *t, *w),
            (TyKind::Map(a, b), TyKind::Map(c, d))
            | (TyKind::Result(a, b), TyKind::Result(c, d))
            | (TyKind::Promise(a, b), TyKind::Promise(c, d)) => all(&[*a, *b], &[*c, *d]),
            (TyKind::Tuple(ts), TyKind::Tuple(ws)) => all(ts, ws),
            (TyKind::Adt(d, ts), TyKind::Adt(e, ws)) | (TyKind::Dyn(d, ts), TyKind::Dyn(e, ws)) => {
                d == e && all(ts, ws)
            }
            (TyKind::Op(..), _) | (_, TyKind::Op(..)) => true,
            _ => false,
        }
    }
}

fn params(cx: &Ctx, t: TyId) -> Vec<u32> {
    let mut out = vec![];
    crate::types::collect_params(&cx.ty, t, &mut out);
    out
}
