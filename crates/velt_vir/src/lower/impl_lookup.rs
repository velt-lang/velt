//! The impl of an interface for a concrete type (`Program::impls`), as sema's `Ctx::find_impl`
//! picks it: the type's own impl or that of its nearest base class implementing the interface,
//! the first in `impls` order; else the most specific `extend … implements` block's impl that
//! fits the type (its bounds holding, `Program::extension_impls`), or else a base class.
//!
//! A block's bounds hold when the type meets them at all (ext_exists.rs, the same answer as
//! sema's), so a lookup's answer does not depend on which lookups are running and is
//! remembered (`Cx::ext_memo`).

use velt_sema::hir::{self, DefId, TyId, TyKind};

use super::ice;

/// An `extend` lookup: the interface, its arguments (`None`: any) and the type.
pub(super) type MemoKey = (DefId, Option<Vec<TyId>>, TyId);

/// An impl that fits a type: its index, the type it is for (the type or a base class) and the
/// bindings of its type parameters.
#[derive(Clone)]
pub(super) struct Fit {
    pub index: u32,
    pub ty: TyId,
    pub binds: Vec<Option<TyId>>,
}

impl super::Cx<'_> {
    /// The impl of `iface<iargs>` for concrete `ty` (or a base class of it): its index.
    pub(super) fn find_impl(&mut self, iface: DefId, iargs: &[TyId], ty: TyId) -> u32 {
        let found = self.impl_for(iface, Some(iargs), ty);
        match found
            .map(|f| f.index)
            .or_else(|| self.impl_by_fields(iface, iargs, ty))
        {
            Some(index) => index,
            None => ice(format_args!(
                "no impl of interface for type `{}`",
                self.type_name(ty)
            )),
        }
    }

    /// The impl of `iface` for `ty` at arguments that differ from `iargs` only where no field
    /// mentions them (`X` of `interface Tag<X> { n: number }`): it reads and writes the same
    /// fields, and sema makes only one (synth_ifaces/implied.rs).
    fn impl_by_fields(&mut self, iface: DefId, iargs: &[TyId], ty: TyId) -> Option<u32> {
        let hir::Def::Interface(def) = self.hir.def(iface) else {
            return None;
        };
        // Methods come before the fields' getters and setters (`<n>`, `<set n>`).
        if (def.methods.first()).is_some_and(|m| !m.name.starts_with('<')) {
            return None;
        }
        let used: Vec<usize> = (0..iargs.len())
            .filter(|&k| (def.fields.iter()).any(|f| self.mentions_param(f.ty, k as u32)))
            .collect();
        let impls = self.impls_of(iface);
        for cand in self.self_and_bases(ty) {
            for &i in impls.iter() {
                let Some(mut binds) = self.impl_shape(i, None, cand) else {
                    continue;
                };
                let imp = self.hir.imp(i);
                let mut fits = |k: usize, binds: &mut _| {
                    (imp.iface_args.get(k)).is_some_and(|&h| {
                        self.match_ty(h, iargs[k], binds)
                            || imp.generics == 0 && self.canon(h) == iargs[k]
                    })
                };
                if used.iter().all(|&k| fits(k, &mut binds))
                    && !self.hir.extension_impls().contains_key(&i)
                {
                    return Some(i);
                }
            }
        }
        None
    }

    /// Does interface value type `ty` have an impl of `iface<iargs>` of its own: one that
    /// converts what the value's own table gives (velt_sema `part_access`)?
    pub(super) fn dyn_own_impl(&mut self, iface: DefId, iargs: &[TyId], ty: TyId) -> bool {
        if !matches!(self.kind(ty), TyKind::Dyn(..)) {
            return false;
        }
        let impls = self.impls_of(iface);
        (impls.iter()).any(|&i| {
            let imp = self.hir.imp(i);
            imp.generics == 0
                && self.canon(imp.ty) == ty
                && self.impl_shape(i, Some(iargs), ty).is_some()
        })
    }

    /// The impl of `iface` (with arguments `iargs`, or any) for `ty` (module docs).
    fn impl_for(&mut self, iface: DefId, iargs: Option<&[TyId]>, ty: TyId) -> Option<Fit> {
        let impls = self.impls_of(iface);
        let ext = !self.hir.extension_impls().is_empty();
        for cand in self.self_and_bases(ty) {
            for &i in impls.iter() {
                if ext && self.hir.extension_impls().contains_key(&i) {
                    continue;
                }
                if let Some(binds) = self.impl_fits(i, iargs, cand) {
                    return Some(Fit {
                        index: i,
                        ty: cand,
                        binds,
                    });
                }
            }
        }
        if ext {
            return self.ext_impl_for(iface, iargs, ty);
        }
        None
    }

    /// The most specific `extend … implements iface` impl that fits `ty`, or else its nearest
    /// base class.
    pub(super) fn ext_impl_for(
        &mut self,
        iface: DefId,
        iargs: Option<&[TyId]>,
        ty: TyId,
    ) -> Option<Fit> {
        crate::lower::record::answer("ext_impl", (iface, iargs, ty), |_| {
            self.find_ext_impl_for(iface, iargs, ty)
        })
    }

    fn find_ext_impl_for(&mut self, iface: DefId, iargs: Option<&[TyId]>, ty: TyId) -> Option<Fit> {
        let key: MemoKey = (iface, iargs.map(<[TyId]>::to_vec), ty);
        if let Some(found) = self.ext_memo.get(&key) {
            return found.clone();
        }
        let impls = self.impls_of(iface);
        let mut best: Option<Fit> = None;
        for cand in self.self_and_bases(ty) {
            for &i in impls.iter() {
                if !self.hir.extension_impls().contains_key(&i) {
                    continue;
                }
                // Two blocks that both fit are ordered (sema refuses others), so one that is
                // not more specific than the best so far is not the most specific.
                if best
                    .as_ref()
                    .is_some_and(|b| !self.ext_more_specific(i, b.index))
                {
                    continue;
                }
                if let Some(binds) = self.impl_fits(i, iargs, cand) {
                    best = Some(Fit {
                        index: i,
                        ty: cand,
                        binds,
                    });
                }
            }
            if best.is_some() {
                break;
            }
        }
        self.ext_memo.insert(key, best.clone());
        best
    }

    /// The bindings with which impl `i` implements `<iargs>` (or any arguments) for `ty`, its
    /// bounds (an `extend` block's) holding.
    fn impl_fits(&mut self, i: u32, iargs: Option<&[TyId]>, ty: TyId) -> Option<Vec<Option<TyId>>> {
        let binds = self.impl_shape(i, iargs, ty)?;
        if !self.hir.extension_impls().contains_key(&i) {
            return Some(binds);
        }
        let obligations = self.ext_obligations(i, &binds);
        let holds =
            (obligations.into_iter()).all(|(iface, args, t)| self.bound_holds(iface, args, t));
        holds.then_some(binds)
    }

    /// The type arguments of an impl from what its type bound. Where types say nothing of errors
    /// (`TyTable::one_error`), its parameter for them is in no type: it is that one.
    pub(super) fn impl_binds(&self, binds: &[Option<TyId>]) -> Vec<TyId> {
        (binds.iter())
            .map(|b| {
                b.or(self.hir.types().one_error)
                    .unwrap_or_else(|| ice("impl type parameter left unbound"))
            })
            .collect()
    }

    /// `ty` or its nearest base class that impl `i` is for, and the impl's type arguments there.
    pub(super) fn implementor(&mut self, i: u32, ty: TyId) -> Option<(TyId, Vec<TyId>)> {
        (self.self_and_bases(ty).into_iter()).find_map(|c| {
            let binds = self.impl_shape(i, None, c)?;
            Some((c, self.impl_binds(&binds)))
        })
    }

    /// Does impl `i` fit `ty` with interface arguments `iargs` (or any), its bounds aside? The one
    /// place that says so. A value's type is canonical: without type parameters, what an impl is
    /// written for may name another definition of the same shape, or say that a function throws
    /// (can_throw/), so it fits as the canonical type too.
    pub(super) fn impl_shape(
        &mut self,
        i: u32,
        iargs: Option<&[TyId]>,
        ty: TyId,
    ) -> Option<Vec<Option<TyId>>> {
        let imp = self.hir.imp(i);
        let mut binds = vec![None; imp.generics as usize];
        let one = imp.generics == 0;
        let fits = (self.match_ty(imp.ty, ty, &mut binds) || one && self.canon(imp.ty) == ty)
            && iargs.is_none_or(|a| {
                imp.iface_args.len() == a.len()
                    && (imp.iface_args.iter().zip(a)).all(|(&x, &y)| {
                        self.match_ty(x, y, &mut binds) || one && self.canon(x) == y
                    })
            });
        fits.then_some(binds)
    }

    /// The bounds of `extend` impl `i` with its type parameters bound to `binds`: per bound,
    /// the interface, its arguments and the type that must implement it.
    pub(super) fn ext_obligations(
        &mut self,
        i: u32,
        binds: &[Option<TyId>],
    ) -> Vec<(DefId, Vec<TyId>, TyId)> {
        let bounds = self
            .hir
            .extension_impls()
            .get(&i)
            .cloned()
            .unwrap_or_default();
        let args = self.impl_binds(binds);
        (bounds.iter())
            .map(|b| {
                let bargs = b.args.iter().map(|&a| self.subst(a, &args)).collect();
                (b.iface, bargs, args[b.param as usize])
            })
            .collect()
    }

    /// The first impl of `iface` (any arguments) of `ty` or its nearest base class implementing
    /// it, not an `extend` block's: sema's `Ctx::own_impl`.
    pub(super) fn own_impl(&mut self, iface: DefId, ty: TyId) -> Option<(u32, TyId)> {
        let impls = self.impls_of(iface);
        for cand in self.self_and_bases(ty) {
            for &i in impls.iter() {
                if self.hir.extension_impls().contains_key(&i) {
                    continue;
                }
                if self.impl_shape(i, None, cand).is_some() {
                    return Some((i, cand));
                }
            }
        }
        None
    }

    /// Is `extend` impl `a` strictly more specific than impl `b`: its target an instance of
    /// `b`'s and not the reverse, or the same pattern where only `a` has bounds (sema's
    /// `Ctx::ext_more_specific`)?
    pub(super) fn ext_more_specific(&self, a: u32, b: u32) -> bool {
        let (pa, pb) = (self.hir.imp(a), self.hir.imp(b));
        let instance = |t: TyId, pat: TyId, n: u32| {
            let mut binds = vec![None; n as usize];
            self.match_ty(pat, t, &mut binds)
        };
        if !instance(pa.ty, pb.ty, pb.generics) {
            return false;
        }
        if !instance(pb.ty, pa.ty, pa.generics) {
            return true;
        }
        let bounded = |i: u32| {
            self.hir
                .extension_impls()
                .get(&i)
                .is_some_and(|bs| !bs.is_empty())
        };
        bounded(a) && !bounded(b)
    }
}
