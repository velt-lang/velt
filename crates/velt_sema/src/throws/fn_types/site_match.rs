//! Which site types a function type is a value of (`throws::fn_types`): the same shape, and
//! for a closure's earlier sites the types TypeScript lets it be stored into.

use crate::ctx::Ctx;
use crate::hir::{AdtKind, TyId, TyKind};

impl Ctx<'_> {
    /// Can a value of `used` have been typed by site type `g`: equal, with `g`'s type
    /// parameters (and deferred types) matching anything, and error types ignored. A part of
    /// `used` that is a reported type error matches nothing: it would match every site.
    pub(in crate::throws) fn site_matches(&self, g: TyId, used: TyId, depth: u32) -> bool {
        self.matches_site(g, used, false, depth)
    }

    /// [`Self::site_matches`] for the type an argument is checked against while the call's type
    /// arguments are inferred: a part of `used` not known yet matches a type parameter of `g`.
    /// A union of `g` with a type parameter (`T | Promise<T>`) matches its instances.
    pub(in crate::throws) fn site_matches_open(&self, g: TyId, used: TyId) -> bool {
        self.matches_site(g, used, true, 0)
    }

    fn matches_site(&self, g: TyId, used: TyId, open: bool, depth: u32) -> bool {
        if g == used {
            return true;
        }
        if depth > 32 {
            return false;
        }
        let m = |a: TyId, b: TyId| self.matches_site(a, b, open, depth + 1);
        let all =
            |a: &[TyId], b: &[TyId]| a.len() == b.len() && a.iter().zip(b).all(|(x, y)| m(*x, *y));
        match (self.ty.kind(g), self.ty.kind(used)) {
            (TyKind::Param(_), TyKind::Error) => open,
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
            (TyKind::Adt(..), TyKind::Adt(..)) | (TyKind::Dyn(..), TyKind::Dyn(..))
                if self.generator_site_matches(g, used, m).is_some() =>
            {
                self.generator_site_matches(g, used, m) == Some(true)
            }
            (TyKind::Adt(d, _), TyKind::Adt(e, _)) if d != e => {
                self.unions_match(g, used, m) || self.objects_match(g, used, m)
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

    /// Is union `used` an instance of union `g` written with type parameters (`T | Promise<T>`,
    /// also through an alias), which is a type of its own? Each member of `g` but a bare type
    /// parameter is one of `used`'s, and each of `used`'s one of `g`'s.
    fn unions_match(&self, g: TyId, used: TyId, m: impl Fn(TyId, TyId) -> bool) -> bool {
        let (Some(gs), Some(us)) = (self.union_parts(g), self.union_parts(used)) else {
            return false;
        };
        let bare = |t: TyId| matches!(self.ty.kind(t), TyKind::Param(_));
        us.iter().all(|u| gs.iter().any(|g| m(*g, *u)))
            && gs.iter().all(|g| bare(*g) || us.iter().any(|u| m(*g, *u)))
    }

    /// Is object type `used` an instance of object type `g` written with type parameters
    /// (`{ v: T }`), which is a type of its own: the same fields, each of a type `g`'s matches?
    fn objects_match(&self, g: TyId, used: TyId, m: impl Fn(TyId, TyId) -> bool) -> bool {
        let fields = |t: TyId| match self.ty.kind(t) {
            TyKind::Adt(d, _) => self.adt(*d).filter(|a| a.kind == AdtKind::Anon),
            _ => None,
        };
        let (Some(a), Some(b)) = (fields(g), fields(used)) else {
            return false;
        };
        a.fields.len() == b.fields.len()
            && (a.fields.iter().zip(&b.fields)).all(|(x, y)| x.name == y.name && m(x.ty, y.ty))
    }

    /// The members of union `t` as its definition has them: its own type parameters, where its
    /// type arguments are, match as any type does.
    fn union_parts(&self, t: TyId) -> Option<Vec<TyId>> {
        let (d, _) = self.union_def(t)?;
        let variants = &self.enum_info(d)?.variants;
        Some(variants.iter().map(|v| v.payload[0]).collect())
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

    /// Is function type `t` an instance of site type `g`, written in terms of type parameters
    /// whose rest parameter is one (`(...args: TArgs) => R` at `TArgs = [T1]`), there or in a
    /// function type inside it (a method's result `(...args: A) => R` at `A = []`, sigx's
    /// `ServerFnDataRef.with`, #4823)? Only for a site already known to be `t`'s: matching every
    /// site this way would relate any function type to such a site (#3033).
    pub(in crate::throws) fn instance_of_site(&self, g: TyId, t: TyId) -> bool {
        self.instance_at(g, t, 0)
    }

    fn instance_at(&self, g: TyId, t: TyId, depth: u32) -> bool {
        if self.site_matches(g, t, depth) {
            return true;
        }
        if depth > 8 {
            return false;
        }
        let m = |a: TyId, b: TyId| self.instance_at(a, b, depth + 1);
        match (self.ty.kind(g), self.ty.kind(t)) {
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
            ) => {
                let rest_param = p
                    .last()
                    .is_some_and(|l| matches!(self.ty.kind(*l), TyKind::Param(_)));
                if *pr && rest_param {
                    let fixed = &p[..p.len() - 1];
                    return q.len() >= fixed.len()
                        && fixed.iter().zip(q).all(|(a, b)| m(*a, *b))
                        && m(*r, *s);
                }
                pr == qr
                    && p.len() == q.len()
                    && p.iter().zip(q).all(|(a, b)| m(*a, *b))
                    && m(*r, *s)
            }
            (TyKind::Promise(a, _), TyKind::Promise(b, _)) => m(*a, *b),
            (TyKind::Option(a, n), TyKind::Option(b, o)) => n == o && m(*a, *b),
            _ => false,
        }
    }
}
