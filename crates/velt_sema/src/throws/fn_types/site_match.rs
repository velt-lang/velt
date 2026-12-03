//! Which site types a function type is a value of (`throws::fn_types`): the same shape, and
//! for a closure's earlier sites the types TypeScript lets it be stored into.

use crate::ctx::Ctx;
use crate::hir::{TyId, TyKind};

impl Ctx<'_> {
    /// Can a value of `used` have been typed by site type `g`: equal, with `g`'s type
    /// parameters (and deferred types) matching anything, and error types ignored. A part of
    /// `used` that is a reported type error matches nothing: it would match every site.
    pub(in crate::throws) fn site_matches(&self, g: TyId, used: TyId, depth: u32) -> bool {
        if g == used {
            return true;
        }
        if depth > 32 {
            return false;
        }
        let m = |a: TyId, b: TyId| self.site_matches(a, b, depth + 1);
        let all =
            |a: &[TyId], b: &[TyId]| a.len() == b.len() && a.iter().zip(b).all(|(x, y)| m(*x, *y));
        match (self.ty.kind(g), self.ty.kind(used)) {
            (_, TyKind::Error) => false,
            (TyKind::Param(_) | TyKind::Op(..) | TyKind::Error, _) => true,
            (
                TyKind::FnPtr {
                    params: p,
                    ret: r,
                    rest: pr,
                    ..
                },
                TyKind::FnPtr {
                    params: q,
                    ret: s,
                    rest: qr,
                    ..
                },
            ) => pr == qr && all(p, q) && m(*r, *s),
            (TyKind::Promise(a, _), TyKind::Promise(b, _)) => m(*a, *b),
            (TyKind::Adt(..), TyKind::Adt(..))
                if self.generator_site_matches(g, used, m).is_some() =>
            {
                self.generator_site_matches(g, used, m) == Some(true)
            }
            (TyKind::Adt(d, xs), TyKind::Adt(e, ys)) | (TyKind::Dyn(d, xs), TyKind::Dyn(e, ys)) => {
                d == e && all(xs, ys)
            }
            (TyKind::Array(a), TyKind::Array(b))
            | (TyKind::Shared(a), TyKind::Shared(b))
            | (TyKind::Ptr(a), TyKind::Ptr(b)) => m(*a, *b),
            (TyKind::Option(a, n), TyKind::Option(b, o)) => n == o && m(*a, *b),
            (TyKind::Map(a, x), TyKind::Map(b, y)) => m(*a, *b) && m(*x, *y),
            (TyKind::Tuple(xs), TyKind::Tuple(ys)) => all(xs, ys),
            _ => false,
        }
    }

    /// Can a closure of function type `used` be stored where site type `g` is written, as
    /// TypeScript allows a function of another type there: no more parameters than the site's,
    /// each taking the site's ([`Ctx::site_takes`]: `any`, the site's type with `undefined` or
    /// in a union, any type for a type parameter of the site), and a result the site's takes.
    /// Only for a site an earlier check found the closure stored into (`closure_targets`, #3040):
    /// matching every site this way would relate function types that have nothing to do with
    /// each other.
    pub(in crate::throws) fn site_accepts(&mut self, g: TyId, used: TyId) -> bool {
        let (
            TyKind::FnPtr {
                params: p,
                ret: r,
                rest: pr,
                ..
            },
            TyKind::FnPtr {
                params: q,
                ret: s,
                rest: qr,
                ..
            },
        ) = (self.ty.kind(g).clone(), self.ty.kind(used).clone())
        else {
            return false;
        };
        let count = q.len() == p.len() || (!pr && !qr && q.len() < p.len());
        count && pr == qr && p.iter().zip(&q).all(|(a, b)| self.site_takes(*b, *a, 0)) && {
            self.site_takes(r, s, 0)
        }
    }

    /// Does a place of type `wide` take a value of type `narrow` ([`Ctx::site_accepts`]): the
    /// same type ([`Ctx::site_matches`]), a type parameter of the site's or a type made of
    /// them, `any`, or an option or union with a member that takes it.
    fn site_takes(&mut self, wide: TyId, narrow: TyId, depth: u32) -> bool {
        if self.site_matches(wide, narrow, 0)
            || matches!(self.ty.kind(narrow), TyKind::Param(_) | TyKind::Op(..))
            || self.dynamic(wide) == Some(crate::any::Dynamic::Any)
        {
            return true;
        }
        if depth > 8 {
            return false;
        }
        if let TyKind::Option(x, _) = *self.ty.kind(wide) {
            return self.site_takes(x, narrow, depth + 1);
        }
        let Some(members) = self.union_members(wide) else {
            return false;
        };
        (members.into_iter()).any(|m| self.site_takes(m, narrow, depth + 1))
    }
}
