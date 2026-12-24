//! Function types that convert to others (`coerce`): one whose result never comes, and one whose last
//! parameters are `void`.

use crate::body::FnCx;
use crate::hir::{TyId, TyKind};

impl FnCx<'_, '_> {
    /// Is `from` a function type returning `never` with the parameters of function type `to`,
    /// which returns something else? `Some(Some(f))` when `to` returns nothing: `f` is `from`
    /// returning nothing (with the errors of `from`).
    pub(super) fn never_result_converts(&mut self, from: TyId, to: TyId) -> Option<Option<TyId>> {
        let (
            TyKind::FnPtr {
                params: fp,
                ret: fr,
                rest: fx,
                ..
            },
            TyKind::FnPtr {
                params: tp,
                ret: tr,
                rest: tx,
                ..
            },
        ) = (self.cx.ty.kind(from), self.cx.ty.kind(to))
        else {
            return None;
        };
        if fp != tp || fx != tx || *fr != self.cx.ty.never || tr == fr {
            return None;
        }
        let (params, rest, ret) = (fp.clone(), *fx, *tr);
        let TyKind::FnPtr { throws, .. } = *self.cx.ty.kind(from) else {
            return None;
        };
        if ret != self.cx.ty.unit {
            return Some(None);
        }
        let void = self.cx.ty.intern(TyKind::FnPtr {
            params,
            ret,
            throws,
            rest,
        });
        Some(Some(void))
    }

    /// Is function type `from` function type `to` with trailing `void` parameters added?
    pub(super) fn drops_void_params(&self, from: TyId, to: TyId) -> bool {
        let (
            TyKind::FnPtr {
                params: fp,
                ret: fr,
                throws: ft,
                rest: false,
            },
            TyKind::FnPtr {
                params: tp,
                ret: tr,
                throws: tt,
                rest: false,
            },
        ) = (self.cx.ty.kind(from), self.cx.ty.kind(to))
        else {
            return false;
        };
        fp.len() > tp.len()
            && fp[..tp.len()] == tp[..]
            && fp[tp.len()..].iter().all(|&p| p == self.cx.ty.unit)
            && fr == tr
            && (ft == tt || *ft == self.cx.ty.never)
    }
}
