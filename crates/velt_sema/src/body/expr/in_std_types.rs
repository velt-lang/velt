//! `k in o` on std's interfaces whose values only the program makes (#379, sigx
//! `patchProp.ts`: `key in dom` on an `Element`). std/lang/dom is the generated `lib.dom` subset:
//! "Velt has no DOM, so no value of these types is made here". So a value held as one of its
//! interfaces is one of the program's classes or objects, as for an interface the program
//! declares, and `in` is answered the same way (in_keys.rs, in_member_keys.rs): from the
//! interface's declared members, `Object.prototype`'s, and those of the program's types that
//! implement it.
//!
//! That holds only while std makes no such value. Should Velt bind a host DOM one day, its
//! values have members the subset doesn't declare, and the binding's std types implement these
//! interfaces or return them: the tests below see that, and the interface keeps the error
//! (`in` on it then needs a run-time test of the host value).

use crate::body::FnCx;
use crate::hir::{DefId, TyId, TyKind};

/// The std interfaces a body asked about, each with whether only the program makes its values
/// (`FnCx::program_valued_ifaces`).
pub(crate) type ProgramValued = Vec<(DefId, bool)>;

impl FnCx<'_, '_> {
    /// Interface `d` of [`Self::program_valued_iface`] when `t` is such an interface type.
    pub(super) fn program_valued_iface_of(&mut self, t: TyId) -> Option<DefId> {
        let TyKind::Dyn(d, _) = *self.cx.ty.kind(t) else {
            return None;
        };
        let std = self
            .cx
            .iface(d)
            .is_some_and(|i| self.cx.scopes[i.module].is_std);
        (std && self.program_valued_iface(d)).then_some(d)
    }

    /// Does only the program make the values of std interface `d`? It is one of std/lang/dom's,
    /// and no std type can make a value held as it: no std class, object type or anonymous type
    /// implements it or an interface extending it, and no std function or method declares such
    /// a value in its result.
    pub(super) fn program_valued_iface(&mut self, d: DefId) -> bool {
        if let Some(&(_, v)) = self.program_valued_ifaces.iter().find(|(x, _)| *x == d) {
            return v;
        }
        let v = self.no_std_values(d);
        self.program_valued_ifaces.push((d, v));
        v
    }

    fn no_std_values(&mut self, d: DefId) -> bool {
        let Some(i) = self.cx.iface(d) else {
            return false;
        };
        let m = &self.cx.modules[i.module];
        if !(m.is_std && m.path.starts_with("std/lang/dom/")) {
            return false;
        }
        let defs: Vec<DefId> = (0..self.cx.info.len() as u32).map(DefId).collect();
        // The interfaces a value held as `d` may be made as: `d` and those extending it.
        let mut held = vec![d];
        held.extend(
            defs.iter()
                .copied()
                .filter(|&e| self.cx.iface(e).is_some() && self.cx.iface_extends_def(e, d, 0)),
        );
        for &a in &defs {
            if self.cx.adt(a).is_some() {
                if self.std_values(a) && held.iter().any(|&h| self.implements(a, h)) {
                    return false;
                }
                continue;
            }
            let ret = match &self.cx.info[a.0 as usize] {
                crate::defs::DefInfo::Fn(f) if self.cx.scopes[f.module].is_std => f.ret,
                _ => continue,
            };
            if self.mentions_held(ret, &held, 0) {
                return false;
            }
        }
        true
    }

    /// May a value of a type std makes be an `a`: is `a` std's, or a class that extends one of
    /// std's? As [`Self::holds_class`] of each of std's classes says, but told from `a`'s side:
    /// that goes through all definitions for each of them.
    fn std_values(&self, a: DefId) -> bool {
        let std = |d: DefId| {
            let adt = self.cx.adt(d);
            adt.is_some_and(|x| self.cx.scopes[x.module].is_std)
        };
        let mut cur = Some(a);
        for _ in 0..64 {
            let Some(d) = cur else { break };
            if std(d) {
                return true;
            }
            let base = self.cx.adt(d).and_then(|x| x.base);
            cur = base.and_then(|t| self.cx.class_of(t)).map(|(b, _)| b);
        }
        false
    }

    /// Does type `t` hold a value of one of the interfaces `held` (in a union, an array, a
    /// promise, a function's result, …)?
    fn mentions_held(&mut self, t: TyId, held: &[DefId], depth: u32) -> bool {
        if depth > 16 {
            return true;
        }
        if let Some(ms) = self.cx.union_members(t) {
            return ms
                .into_iter()
                .any(|m| self.mentions_held(m, held, depth + 1));
        }
        let inner: Vec<TyId> = match self.cx.ty.kind(t).clone() {
            TyKind::Dyn(i, args) => {
                if held.contains(&i) {
                    return true;
                }
                args
            }
            TyKind::Adt(_, args) | TyKind::Tuple(args) | TyKind::Op(_, args) => args,
            TyKind::Array(x) | TyKind::Shared(x) | TyKind::Ptr(x) | TyKind::Option(x, _) => vec![x],
            TyKind::Map(k, v) | TyKind::Result(k, v) | TyKind::Promise(k, v) => vec![k, v],
            TyKind::FnPtr { ret, .. } => vec![ret],
            _ => vec![],
        };
        inner
            .into_iter()
            .any(|x| self.mentions_held(x, held, depth + 1))
    }
}

#[cfg(test)]
mod in_std_types_tests;
