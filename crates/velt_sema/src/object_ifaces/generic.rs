//! The implementation of an interface for an object type in a generic function (`handler: { ser(v:
//! T): string }` as a `Handler<T>`): one for all instantiations, over the object type's own type
//! parameters. Lowering reads what they are at an instantiation off the fields of the type the
//! function has there (velt_vir `anon_impl.rs`).

use crate::ctx::Ctx;
use crate::hir::{DefId, TyId, TyKind, ANON_IMPL_DEPTH};

impl Ctx<'_> {
    /// The object type `d<targs>`, whose arguments are type parameters of the function it is in, and
    /// `args`, both with the type parameters of `d`; `None` where another one is mentioned.
    pub(super) fn in_own_params(
        &mut self,
        d: DefId,
        targs: &[TyId],
        args: &[TyId],
    ) -> Option<(TyId, Vec<TyId>)> {
        let mut own: Vec<Option<TyId>> = vec![];
        let mut params = vec![];
        for (i, t) in targs.iter().enumerate() {
            let TyKind::Param(n) = *self.ty.kind(*t) else {
                return None;
            };
            let p = self.ty.param(i as u32);
            params.push(p);
            let n = n as usize;
            own.resize(own.len().max(n + 1), None);
            own[n].get_or_insert(p);
        }
        let args: Vec<TyId> = (args.iter())
            .map(|a| self.ty.subst_known(*a, &own))
            .collect();
        let known =
            self.params_shown(d, targs.len()) && !args.iter().any(|a| self.ty.has_error(*a));
        known.then(|| (self.ty.intern(TyKind::Adt(d, params)), args))
    }

    /// Do the fields of object type `d` show what each of its `n` parameters is at an instantiation?
    /// Not one that is only in a union, which may be another type there (`T | number` at `number`).
    fn params_shown(&mut self, d: DefId, n: usize) -> bool {
        let fields = |cx: &Self, d: DefId| -> Vec<TyId> {
            let fields = cx.adt(d).into_iter().flat_map(|a| &a.fields);
            fields.map(|f| f.ty).collect()
        };
        let mut shown = vec![false; n];
        let mut todo: Vec<(TyId, u32)> = fields(self, d).into_iter().map(|t| (t, 0)).collect();
        while let Some((t, depth)) = todo.pop() {
            if self.union_members(t).is_some() {
                continue;
            }
            if !self.ty.mentions_param(t) || depth == ANON_IMPL_DEPTH {
                continue;
            }
            let parts = match self.ty.kind(t).clone() {
                TyKind::Param(i) => {
                    shown[i as usize] = true;
                    continue;
                }
                TyKind::FnPtr {
                    mut params, ret, ..
                } => {
                    params.push(ret);
                    params
                }
                TyKind::Adt(d, args) if self.is_object_type(t) => {
                    let inner = fields(self, d);
                    inner.iter().map(|f| self.ty.subst(*f, &args)).collect()
                }
                TyKind::Adt(_, a) | TyKind::Dyn(_, a) | TyKind::Tuple(a) => a,
                TyKind::Array(a) | TyKind::Option(a, _) => vec![a],
                TyKind::Map(a, b) | TyKind::Promise(a, b) => vec![a, b],
                _ => continue,
            };
            todo.extend(parts.into_iter().map(|p| (p, depth + 1)));
        }
        shown.into_iter().all(|s| s)
    }
}
