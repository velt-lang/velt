//! The adapters velt_sema made for a conversion through `any` to an interface whose arguments
//! differ from those of the implementation (any_iface.rs).

use velt_sema::hir::{DefId, TyId, TyKind};

use super::record::never_kept;
use super::Cx;

impl Cx<'_> {
    /// The generic adapter sema made to `iface<to>`: its implementation and its struct. One made in a
    /// generic function has a parameter where its target names the function's (`Ctx<any, S>`), which
    /// stands for any type; one to these very arguments comes first.
    pub(super) fn dynamic_adapter(&self, iface: DefId, to: &[TyId]) -> Option<(u32, DefId)> {
        let o = never_kept("the adapter to an interface");
        let mut open = None;
        for (k, a) in self.hir.all_impls(o).iter().enumerate() {
            if a.iface != iface || a.generics == 0 || !self.is_adapter(a.ty) {
                continue;
            }
            let TyKind::Adt(d, _) = self.kind(a.ty) else {
                continue;
            };
            if a.iface_args == to {
                return Some((k as u32, d));
            }
            let param = |x: &TyId| matches!(self.kind(*x), TyKind::Param(_));
            // All parameters: the adapter of a `never`.
            let fits = a.iface_args.len() == to.len()
                && !a.iface_args.iter().all(param)
                && (a.iface_args.iter().zip(to)).all(|(x, t)| x == t || param(x));
            if fits && open.is_none() {
                open = Some((k as u32, d));
            }
        }
        open
    }

    /// The instance of the adapter `(k, d)` to `iface<target>` for a value of `iface<from>`, and the
    /// interface type it wraps: `from`'s arguments where `target`'s are dynamic, the others equal.
    /// `None` when the arguments differ elsewhere or one is a type the adapter's slots cannot
    /// box (a promise, `void`). No value is a `never`.
    pub(super) fn adapter_instance(
        &mut self,
        (k, d): (u32, DefId),
        from: &[TyId],
        target: &[TyId],
    ) -> Option<(TyId, TyId)> {
        let imp = &self.hir.imp(k);
        let (iface, to) = (imp.iface, imp.iface_args.clone());
        let inner = self.adt_def(d).fields[0].ty;
        let TyKind::Dyn(_, pattern) = self.kind(inner) else {
            return None;
        };
        if pattern.len() != from.len() {
            return None;
        }
        // An adapter with a parameter for each argument has one for errors too, which the
        // interface's type doesn't name where all have one error type.
        let each = self.adt_def(d).generics as usize == from.len();
        let mut args = vec![];
        for (((p, f), t), at) in pattern.iter().zip(from).zip(&to).zip(target) {
            match self.kind(*p) {
                // An argument the function around the conversion names.
                TyKind::Param(_) if p == t => args.push((f == at).then_some(*f)?),
                TyKind::Param(_) if self.is_never(*f) || self.boxable(*f, 0) => args.push(*f),
                _ if p == t && f == t => args.extend(each.then_some(*f)),
                _ => return None,
            }
        }
        let aty = self.intern(TyKind::Adt(d, args));
        let wrapped = self.intern(TyKind::Dyn(iface, from.to_vec()));
        Some((aty, wrapped))
    }

    /// The instance of the adapter sema made for a value of `iface<from>` that has `never` where
    /// `to` has another argument (velt_sema `iface_adapt_dynamic.rs` `never_adapter`), as
    /// [`Self::adapter_instance`] gives one: over all of `to`.
    pub(super) fn never_adapter_instance(
        &mut self,
        iface: DefId,
        from: &[TyId],
        to: &[TyId],
    ) -> Option<(u32, TyId, TyId)> {
        if !from.iter().any(|f| self.is_never(*f)) || from.len() != to.len() {
            return None;
        }
        let imps = (self.hir).all_impls(never_kept("the adapter of a `never`"));
        let (k, d) = (imps.iter().enumerate()).find_map(|(k, a)| {
            let TyKind::Adt(d, _) = self.kind(a.ty) else {
                return None;
            };
            if a.iface != iface || a.generics as usize != to.len() || !self.is_adapter(a.ty) {
                return None;
            }
            let TyKind::Dyn(_, own) = self.kind(self.adt_def(d).fields[0].ty) else {
                return None;
            };
            let param =
                |i: usize, t: TyId| matches!(self.kind(t), TyKind::Param(p) if p as usize == i);
            let fits = (own.iter().enumerate()).all(|(i, &o)| match self.is_never(o) {
                true => self.is_never(from[i]) && !self.is_never(to[i]),
                false => param(i, o) && from[i] == to[i],
            });
            let over = (a.iface_args.iter().enumerate()).all(|(i, &t)| param(i, t));
            (fits && over).then_some((k as u32, d))
        })?;
        let aty = self.intern(TyKind::Adt(d, to.to_vec()));
        let wrapped = self.intern(TyKind::Dyn(iface, from.to_vec()));
        Some((k, aty, wrapped))
    }

    /// Can a value of the concrete type `t` go into an `any` and come back (what a generic
    /// adapter's slots do with its type arguments)?
    fn boxable(&self, t: TyId, depth: u32) -> bool {
        let all = |ts: &[TyId]| ts.iter().all(|x| self.boxable(*x, depth + 1));
        if depth > 32 {
            return false;
        }
        match self.raw_kind(t) {
            TyKind::Param(_) | TyKind::Error | TyKind::Op(..) => false,
            TyKind::Promise(..) | TyKind::Unit | TyKind::Never => false,
            TyKind::Adt(_, xs) | TyKind::Dyn(_, xs) | TyKind::Tuple(xs) => all(xs),
            TyKind::Array(x) | TyKind::Option(x, _) | TyKind::Shared(x) => all(&[*x]),
            TyKind::Map(a, b) | TyKind::Result(a, b) => all(&[*a, *b]),
            TyKind::FnPtr {
                params,
                ret,
                throws,
                ..
            } => all(params) && all(&[*ret]) && self.closed(*throws, depth + 1),
            _ => true,
        }
    }
}
