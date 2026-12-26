//! Interface values at `never` (#6287): `const IDLE: State<never> = …`, one object for every
//! `State<T>`, is an interface value at any other arguments, also through an `any` (`IDLE as any as
//! State<string>`). TypeScript takes it, since no value is a `never`: nothing the object gives is of
//! another type. The adapter (`iface_adapt`) is one per interface and place of the `never`s, over
//! the other arguments ([`FnCx::never_adapter`]); a call that passes the object a value where it
//! takes a `never` is a `TypeError`.
//!
//! An object whose functions take the argument (`match(arms: { ready: (v: T) => R })`) is seen as
//! one whose functions take `never` as it is ([`Ctx::seen_at_never`]): the same object, whose
//! functions can't be called there (an `Upcast`, velt_vir `never_seen.rs`).
//!
//! An interface with a method that gives a promise of the argument, or one that rejects with it, is
//! refused.

use velt_common::Span;

use super::iface_adapt::{adaptable, is_dynamic_arg, value_ok, Adapter, Mode, SlotSig};
use crate::body::FnCx;
use crate::ctx::Ctx;
use crate::hir::{self, AdtKind, DefId, ExprKind as H, TyId, TyKind};

/// Do type arguments `from` and `to` of an interface differ in a `never`? A promise that a slot
/// gives isn't converted then yet (`Mode::at_never`): what it rejects with is part of its layout.
pub(super) fn at_never(cx: &Ctx, from: &[TyId], to: &[TyId]) -> bool {
    let never = cx.ty.never;
    (from.iter().zip(to))
        .any(|(a, b)| a != b && [*a, *b].contains(&never) && !is_dynamic_arg(cx, *b))
}

/// Does slot `s`, whose result is `ret`, give a promise that rejects with another type at
/// arguments `from` than at `to` (`next()` of an `AsyncIterator<T, E>`)?
pub(super) fn rejects_otherwise(
    cx: &mut Ctx,
    s: &SlotSig,
    ret: TyId,
    from: &[TyId],
    to: &[TyId],
) -> bool {
    let Some(e) = s.throws else {
        return false;
    };
    matches!(cx.ty.kind(ret), TyKind::Promise(..)) && cx.subst(e, from) != cx.subst(e, to)
}

/// Can an adapter between type arguments `from` and `to`, one of them at `never`, pass a call of the
/// generic method's slot `s` on, whatever its own type arguments are? Asked before there is an
/// adapter: one that can't is an error at each conversion (`Ctx::adapter_uses`), in a program that
/// compiles without it.
pub(super) fn passes_on(
    cx: &mut Ctx,
    s: &SlotSig,
    from: &[TyId],
    to: &[TyId],
    m: &mut Mode,
) -> bool {
    // The method's own type parameters, apart from those the adapter may be over.
    let mine: Vec<TyId> = (0..s.own).map(|k| cx.ty.param(OWN + k)).collect();
    let with = |args: &[TyId]| -> Vec<TyId> { args.iter().chain(&mine).copied().collect() };
    let (from, to) = (with(from), with(to));
    let own = std::mem::replace(&mut m.own_params, true);
    let (rf, rt) = (cx.subst(s.ret, &from), cx.subst(s.ret, &to));
    let ok = !rejects_otherwise(cx, s, rt, &from, &to)
        && value_ok(cx, rf, rt, false, m)
        && s.params.iter().all(|q| {
            let (pf, pt) = (cx.subst(q.ty, &from), cx.subst(q.ty, &to));
            value_ok(cx, pt, pf, true, m)
        });
    m.own_params = own;
    ok
}

/// The first type parameter of a method's own in [`passes_on`].
const OWN: u32 = 1 << 16;

/// Is class `d` an adapter between type arguments one of which is at `never`?
pub(crate) fn is_never_adapter(cx: &Ctx, d: DefId) -> bool {
    (cx.iface_adapters.iter()).any(|((_, from, to), a)| a.def == d && at_never(cx, from, to))
}

impl Ctx<'_> {
    /// Are `from` and `to` one object type (no class) at type arguments that differ only in what
    /// its function fields take, which is `never` in `to`?
    pub(crate) fn seen_at_never(&mut self, from: TyId, to: TyId) -> bool {
        let (TyKind::Adt(a, xs), TyKind::Adt(b, ys)) =
            (self.ty.kind(from).clone(), self.ty.kind(to).clone())
        else {
            return false;
        };
        let never = self.ty.never;
        let at_never = (xs.iter().zip(&ys)).all(|(x, y)| x == y || *y == never);
        if a != b || xs == ys || !at_never || self.union_def(from).is_some() {
            return false;
        }
        let Some(adt) = self.adt(a).filter(|a| a.kind != AdtKind::Class) else {
            return false;
        };
        let fields: Vec<TyId> = adt.fields.iter().map(|f| f.ty).collect();
        let seen = fields.into_iter().all(|f| {
            let (x, y) = (self.subst(f, &xs), self.subst(f, &ys));
            self.takes_never(x, y)
        });
        if seen {
            self.never_seen.insert(a);
        }
        seen
    }

    /// Is `y` the type `x`, or a function type (or an optional one) that differs only in what it
    /// takes: a `never`, or a type at `never` (`Ctx<T>` in `error: (e: Error, c: Ctx<T>) => R`)?
    fn takes_never(&self, x: TyId, y: TyId) -> bool {
        if x == y {
            return true;
        }
        match (self.ty.kind(x), self.ty.kind(y)) {
            (TyKind::Option(x, n), TyKind::Option(y, m)) => n == m && self.takes_never(*x, *y),
            (
                TyKind::FnPtr {
                    params: p,
                    ret: r,
                    throws: t,
                    rest: false,
                },
                TyKind::FnPtr {
                    params: q,
                    ret: s,
                    throws: u,
                    rest: false,
                },
            ) => (r, t) == (s, u) && p.len() == q.len(),
            _ => false,
        }
    }

    /// The program's interface, object and class types with a `never` among their type arguments.
    pub(super) fn types_at_never(&self) -> Vec<TyId> {
        let never = self.ty.never;
        let at_never = |t: &TyId| match self.ty.kind(*t) {
            TyKind::Dyn(_, args) | TyKind::Adt(_, args) => args.contains(&never),
            _ => false,
        };
        self.ty.all().filter(at_never).collect()
    }

    /// The type arguments with a `never` among them that a value of one of `types` has `iface` at.
    fn never_args(&mut self, iface: DefId, types: &[TyId]) -> Vec<Vec<TyId>> {
        let never = self.ty.never;
        let mut out: Vec<Vec<TyId>> = vec![];
        for &t in types {
            let args = match self.ty.kind(t) {
                TyKind::Dyn(i, args) if *i == iface => args.clone(),
                TyKind::Dyn(..) => continue,
                _ => match self.own_impl(t, iface) {
                    Some((_, args, _)) => args,
                    None => continue,
                },
            };
            if args.contains(&never) && !out.contains(&args) {
                out.push(args);
            }
        }
        out
    }
}

impl FnCx<'_, '_> {
    /// Would the program give an interface value at arguments `from` to `never` (`Cell<number>` as a
    /// `Cell<never>`)? TypeScript refuses it. Only an adapter does, for what a function it passes
    /// on takes.
    pub(super) fn gives_to_never(&self, from: &[TyId], to: &[TyId]) -> bool {
        let never = self.cx.ty.never;
        !self.adapting && (from.iter().zip(to)).any(|(x, y)| *y == never && *x != never)
    }

    /// `h` as `exp` inside an adapter, where one of them is at `never` (module docs).
    pub(super) fn adapt_never(&mut self, h: hir::Expr, exp: TyId) -> Result<hir::Expr, hir::Expr> {
        if !self.adapting {
            return Err(h);
        }
        if exp == self.cx.ty.never {
            return Ok(self.adapt_value(h, exp));
        }
        if !self.cx.seen_at_never(h.ty, exp) {
            return Err(h);
        }
        let span = h.span;
        Ok(self.mk(H::Upcast(Box::new(h)), exp, span))
    }

    /// The adapter from `iface<from>` to `iface<to>`, where the two differ only in one having
    /// `never`, and its type arguments. `None` when they differ elsewhere or a slot does not
    /// convert.
    pub(super) fn never_adapter(
        &mut self,
        iface: DefId,
        from: &[TyId],
        to: &[TyId],
        span: Span,
    ) -> Option<(Adapter, Vec<TyId>)> {
        let never = self.cx.ty.never;
        if from == to || from.len() != to.len() {
            return None;
        }
        let only = |xs: &[TyId], ys: &[TyId]| xs.iter().zip(ys).all(|(x, y)| x == y || *x == never);
        // The arguments of the one that isn't at `never`, which the adapter is over.
        let args = match (only(from, to), only(to, from)) {
            (true, _) => to,
            (_, true) => from,
            _ => return None,
        };
        let over = |cx: &mut Ctx, xs: &[TyId]| -> Vec<TyId> {
            let param = |(i, (x, a)): (usize, (&TyId, &TyId))| match x == a {
                true => cx.ty.param(i as u32),
                false => *x,
            };
            xs.iter().zip(args).enumerate().map(param).collect()
        };
        let (own, other) = (over(self.cx, from), over(self.cx, to));
        if !adaptable(self.cx, iface, &own, &other, &mut Mode::generic()) {
            return None;
        }
        let a = self.iface_adapter(iface, &own, &other, args.len() as u32, span);
        Some((a, args.to_vec()))
    }

    /// The adapters to `iface` at any arguments of the values of `types`
    /// ([`Ctx::types_at_never`]), for a conversion of a dynamic value to it (velt_vir
    /// any_iface.rs). The value may be no such object, so a generic method whose call an adapter
    /// can't pass on is no error here (`Ctx::adapter_uses`): a call that reaches it stops.
    pub(super) fn never_adapters(&mut self, iface: DefId, types: &[TyId], span: Span) {
        let never = self.cx.ty.never;
        for from in self.cx.never_args(iface, types) {
            let other = |(i, t): (usize, &TyId)| match *t == never {
                true => self.cx.ty.param(i as u32),
                false => *t,
            };
            let to: Vec<TyId> = from.iter().enumerate().map(other).collect();
            let noted = self.cx.adapter_uses.len();
            self.never_adapter(iface, &from, &to, span);
            self.cx.adapter_uses.truncate(noted);
        }
    }
}
