//! The type arguments of a generic object type's implementation of an interface (velt_sema
//! `object_ifaces.rs`: `handler: { ser(v: T): string }` as a `Handler<T>` in a generic function).
//! An instance of such a type is the one type of its shape here (`Cx::canon`), which doesn't say
//! what `T` was: it is read off the fields. Under a `T | null` or in a promise `T` may have been
//! merged with what is around it (`string | null | null`), so what stands anywhere else counts
//! first; where `T` is only there, any `T` that gives this shape gives these slots too.

use velt_sema::hir::{self, AdtKind, DefId, TyId, TyKind, ANON_IMPL_DEPTH};

impl super::Cx<'_> {
    /// The type arguments that make `ty` of the object type `pattern`, a generic one over its own
    /// parameters; `None` for another pattern.
    pub(super) fn anon_impl_args(
        &mut self,
        pattern: TyId,
        generics: u32,
        ty: TyId,
    ) -> Option<Vec<TyId>> {
        let TyKind::Adt(d, _) = *self.raw_kind(pattern) else {
            return None;
        };
        if generics == 0 || !self.is_anon(d) {
            return None;
        }
        let mut binds = vec![None; generics as usize];
        for merged in [false, true] {
            // What stands in the pattern, and there in the instance.
            let mut todo = vec![(pattern, ty, 0)];
            while let Some((pat, ty, depth)) = todo.pop() {
                if let TyKind::Param(n) = *self.raw_kind(pat) {
                    binds[n as usize].get_or_insert(ty);
                } else if depth <= ANON_IMPL_DEPTH && self.mentions_params(pat) {
                    let parts = self.shape_parts(pat, ty, merged);
                    todo.extend(parts.into_iter().rev().map(|(p, t)| (p, t, depth + 1)));
                }
            }
        }
        let args: Vec<TyId> = (binds.into_iter())
            .map(|b| b.unwrap_or_else(|| super::ice("an object type's parameter left unbound")))
            .collect();
        Some(args.into_iter().map(|t| self.canon(t)).collect())
    }

    fn is_anon(&self, d: DefId) -> bool {
        matches!(self.hir.def(d), hir::Def::Adt(a) if a.kind == AdtKind::Anon)
    }

    /// The declared types of the fields of anonymous type `d` with the arguments `args`.
    fn shape_tys(&mut self, d: DefId, args: &[TyId]) -> Vec<TyId> {
        let tys: Vec<TyId> = match self.hir.def(d) {
            hir::Def::Adt(a) => a.fields.iter().map(|f| f.ty).collect(),
            _ => vec![],
        };
        tys.into_iter().map(|t| self.subst(t, args)).collect()
    }

    /// The parts of `pat`, each with what stands there in `ty`, an instance of it; `merged`: also
    /// those that may be merged with what is around them.
    fn shape_parts(&mut self, pat: TyId, ty: TyId, merged: bool) -> Vec<(TyId, TyId)> {
        let pairs = |xs: Vec<TyId>, ys: Vec<TyId>| xs.into_iter().zip(ys).collect();
        match (self.raw_kind(pat).clone(), self.raw_kind(ty).clone()) {
            (TyKind::Option(x, _), TyKind::Option(y, _)) if merged => vec![(x, y)],
            (TyKind::Option(x, _), _) if merged => vec![(x, ty)],
            (TyKind::Promise(a, b), TyKind::Promise(c, d)) if merged => vec![(a, c), (b, d)],
            (TyKind::Adt(a, xs), TyKind::Adt(b, ys)) if self.is_anon(a) && self.is_anon(b) => {
                let own = self.shape_tys(a, &xs);
                pairs(own, self.shape_tys(b, &ys))
            }
            (TyKind::Adt(a, xs), TyKind::Adt(b, ys)) | (TyKind::Dyn(a, xs), TyKind::Dyn(b, ys))
                if a == b =>
            {
                pairs(xs, ys)
            }
            (TyKind::Tuple(xs), TyKind::Tuple(ys)) => pairs(xs, ys),
            (TyKind::Array(x), TyKind::Array(y)) => vec![(x, y)],
            (TyKind::Map(a, b), TyKind::Map(c, d)) => vec![(a, c), (b, d)],
            (
                TyKind::FnPtr {
                    params: mut p,
                    ret: r,
                    ..
                },
                TyKind::FnPtr {
                    params: mut q,
                    ret: s,
                    ..
                },
            ) => {
                p.push(r);
                q.push(s);
                pairs(p, q)
            }
            _ => vec![],
        }
    }
}
