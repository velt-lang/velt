//! Functions whose result never arrives (`never`, or an `async` one's `Promise<never>`: `async
//! function stop(s: string): Promise<never> { …; process.exit(5); }`) joined with other
//! functions, as TypeScript joins them: such a function converts to the same function giving
//! any result, so the join is the other function's type (#4357). Used by `return` joins
//! (`returns::converts`), array literals (`array_elems`) and type parameters fixed by several
//! arguments; `?:` joins by converting one arm to the other (`ternary::unify_branches`).

use crate::body::FnCx;
use crate::hir::{self, TyId, TyKind};

/// How deep in an argument's type a promise that never settles is looked for.
const NEVER_PROMISE_DEPTH: usize = 8;

impl FnCx<'_, '_> {
    /// Is `t` a function type whose result never arrives: `never`, or a promise that never
    /// gives a value (`Promise<never>`)?
    pub(in crate::body) fn never_result_fn(&self, t: TyId) -> bool {
        let TyKind::FnPtr { ret, .. } = self.cx.ty.kind(t) else {
            return false;
        };
        let ret = *ret;
        self.cx.ty.is_bottom(ret)
            || matches!(self.cx.ty.kind(ret), &TyKind::Promise(v, _) if self.cx.ty.is_bottom(v))
    }

    /// Is `t` function type `to` but for a result that never arrives, where `to` gives one
    /// (`never`, or a `Promise<never>` where `to` gives another promise its errors fit)? Such a
    /// function converts as `coerce` converts it in a `?:` (`if (c) return grow; return stop;`
    /// is a function giving `grow`'s promise, not a union of the two).
    pub(in crate::body) fn never_fn_converts(&mut self, t: TyId, to: TyId) -> bool {
        let (
            TyKind::FnPtr {
                params: tp,
                ret: tr,
                throws: tt,
                rest: tx,
            },
            TyKind::FnPtr {
                params: op,
                ret: or,
                throws: ot,
                rest: ox,
            },
        ) = (self.cx.ty.kind(t), self.cx.ty.kind(to))
        else {
            return false;
        };
        if tp != op || tx != ox || !(tt == ot || *tt == self.cx.ty.never) {
            return false;
        }
        let (tr, or) = (*tr, *or);
        if self.cx.ty.is_bottom(tr) {
            return true;
        }
        match (self.cx.ty.kind(tr), self.cx.ty.kind(or)) {
            (&TyKind::Promise(v, e), &TyKind::Promise(_, f)) => {
                self.cx.ty.is_bottom(v)
                    && (e == f || self.cx.error_outside(Some(f), Some(e)).is_none())
            }
            _ => false,
        }
    }

    /// The join of two promises of one value, or where one never settles (`c ? stop(x) :
    /// grow(x)`, a `Promise<never, Error>` and a `Promise<string>`): a promise of that value
    /// rejecting with both's errors, as TS has no error types to tell them apart (#4382).
    /// `None` for anything else.
    pub(crate) fn promise_join(&mut self, a: TyId, b: TyId) -> Option<TyId> {
        let (&TyKind::Promise(v, e), &TyKind::Promise(w, f)) =
            (self.cx.ty.kind(a), self.cx.ty.kind(b))
        else {
            return None;
        };
        let value = match (self.cx.ty.is_bottom(v), self.cx.ty.is_bottom(w)) {
            (true, _) => w,
            (_, true) => v,
            _ if v == w => v,
            _ => return None,
        };
        let never = self.cx.ty.never;
        let errors: Vec<TyId> = [e, f].into_iter().filter(|x| *x != never).collect();
        let err = self.cx.error_union(&errors)?;
        Some(self.cx.ty.promise_rejecting(value, err))
    }

    /// A slot an earlier argument fixed to a function whose result never arrives (`stop`) takes
    /// the type of a later argument that function converts to: `either(ok, stop, async (s:
    /// string) => { … })` is a `(s: string) => Promise<void>`. The arguments are converted to
    /// the slot's final type (`check_call`).
    pub(super) fn never_fn_slot(&mut self, pat: TyId, actual: TyId, slots: &mut [Option<TyId>]) {
        let TyKind::Param(k) = *self.cx.ty.kind(pat) else {
            return;
        };
        let Some(Some(fixed)) = slots.get(k as usize).copied() else {
            return;
        };
        if fixed != actual && self.never_fn_converts(fixed, actual) {
            slots[k as usize] = Some(actual);
        }
    }

    /// `t`, a function whose promise never settles (`Promise<never, E>`, an `async` arrow that
    /// always throws), used as `to`, the same function type giving a promise of another value
    /// (`Promise<T, F>`): `to` giving `Promise<T, E>`, which `t` converts to by its value alone
    /// (`adapt_fn`, the promise's value converted where it settles). `None` for anything else, also
    /// where the other value isn't known yet: the wrapper would have `t`'s type again.
    pub(super) fn never_promise_fn(&mut self, t: TyId, to: TyId) -> Option<TyId> {
        let (
            TyKind::FnPtr {
                params: tp,
                ret: tr,
                rest: tx,
                ..
            },
            TyKind::FnPtr {
                params: op,
                ret: or,
                throws,
                rest: ox,
            },
        ) = (self.cx.ty.kind(t).clone(), self.cx.ty.kind(to).clone())
        else {
            return None;
        };
        let never = self.cx.ty.never;
        let (&TyKind::Promise(v, e), &TyKind::Promise(w, _)) =
            (self.cx.ty.kind(tr), self.cx.ty.kind(or))
        else {
            return None;
        };
        if tp != op || tx != ox || v != never || w == never || self.cx.ty.has_error(w) {
            return None;
        }
        let ret = self.cx.ty.promise_rejecting(w, e);
        Some(self.cx.ty.intern(TyKind::FnPtr {
            params: op,
            ret,
            throws,
            rest: ox,
        }))
    }

    /// A slot that, once every argument is checked, only the value of a promise that never
    /// settles reached (`Promise.all([stopA("x")])`: `Promise<T>[]` against `Promise<never,
    /// Error>[]`) is `never`, as TypeScript infers it; `match_ty` takes nothing from `never`.
    /// The promise may be an array's element, a tuple's, a function's result or an object
    /// type's field (`{ f: () => Promise<T> }` given a `{ f: () => Promise<never, E> }`, #4941).
    pub(super) fn never_promise_slot(
        &mut self,
        pat: TyId,
        actual: TyId,
        slots: &mut [Option<TyId>],
    ) {
        // Each pair once, the shallowest first: types with many fields of one type reach it by more
        // ways than there are types (#7095).
        let mut seen = rustc_hash::FxHashSet::default();
        let mut level = vec![(pat, actual)];
        for _ in 0..=NEVER_PROMISE_DEPTH {
            let mut next = vec![];
            for (p, a) in level {
                // A part without a type parameter of the callee's decides no slot.
                if self.cx.ty.mentions_param(p) && seen.insert((p, a)) {
                    crate::check_work::add_slot_pair();
                    self.never_promise_parts((p, a), slots, &mut next);
                }
            }
            level = next;
        }
    }

    /// The slot that `pat`, a promise, takes from `actual` ([`Self::never_promise_slot`]), or on
    /// `parts` the parts of them that go together.
    fn never_promise_parts(
        &mut self,
        (pat, actual): (TyId, TyId),
        slots: &mut [Option<TyId>],
        parts: &mut Vec<(TyId, TyId)>,
    ) {
        let never = self.cx.ty.never;
        match (
            self.cx.ty.kind(pat).clone(),
            self.cx.ty.kind(actual).clone(),
        ) {
            (TyKind::Promise(v, _), TyKind::Promise(w, _)) => {
                if let (TyKind::Param(k), true) = (self.cx.ty.kind(v).clone(), w == never) {
                    if let Some(slot @ None) = slots.get_mut(k as usize) {
                        *slot = Some(never);
                    }
                }
            }
            (TyKind::FnPtr { ret: p, .. }, TyKind::FnPtr { ret: a, .. }) => parts.push((p, a)),
            (TyKind::Tuple(ps), TyKind::Tuple(xs)) if ps.len() == xs.len() => {
                parts.extend(ps.into_iter().zip(xs));
            }
            (TyKind::Adt(d, pargs), TyKind::Adt(e, aargs)) if self.anon_pair(d, e) => {
                let field_tys = |s: &mut Self, d, args: &[TyId]| {
                    let fields = s.cx.adt(d).map(|a| a.fields.clone()).unwrap_or_default();
                    (fields.into_iter())
                        .map(|f| (f.name, s.cx.subst(f.declared, args)))
                        .collect::<Vec<_>>()
                };
                let (ps, xs) = (field_tys(self, d, &pargs), field_tys(self, e, &aargs));
                for (name, p) in ps {
                    if let Some((_, a)) = xs.iter().find(|(n, _)| *n == name) {
                        parts.push((p, *a));
                    }
                }
            }
            _ => parts.extend((self.cx.ty.array_elem(pat)).zip(self.cx.ty.array_elem(actual))),
        }
    }

    /// Are `d` and `e` anonymous object types (whose fields a pattern matches by name)?
    fn anon_pair(&self, d: hir::DefId, e: hir::DefId) -> bool {
        let anon = |x| self.cx.adt(x).is_some_and(|a| a.kind == hir::AdtKind::Anon);
        anon(d) && anon(e)
    }

    /// A `never` expression statement `e` (checked as `h`) that TypeScript doesn't take as ending
    /// its path: one that isn't a direct, unparenthesized call of a declared function or method
    /// (`returns::common_ret`, `Frame::loose_never_call`).
    pub(crate) fn loose_never_stmt(&self, e: &velt_syntax::ast::Expr, h: &hir::Expr) -> bool {
        let declared_call = matches!(e.kind, velt_syntax::ast::ExprKind::Call { .. })
            && matches!(
                &h.kind,
                hir::ExprKind::Call {
                    callee: hir::Callee::Def(..)
                        | hir::Callee::Virtual { .. }
                        | hir::Callee::Dyn { .. },
                    ..
                }
            );
        h.ty == self.cx.ty.never && !declared_call
    }
}
