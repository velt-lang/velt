//! Which types' values can be printed ([`FnCx::printable`]).

use rustc_hash::{FxHashMap, FxHashSet};

use crate::body::FnCx;
use crate::ctx::Ctx;
use crate::hir::{TyId, TyKind};

impl FnCx<'_, '_> {
    /// Can values of this type be printed / formatted (`console.log`, `${}`)? Everything but
    /// function values, interface values and shared values — also nested — and a bare `void`
    /// (one an option, an array or a tuple holds prints as the `undefined` it is).
    pub(crate) fn printable(&mut self, t: TyId) -> bool {
        self.printable_parts(t, &Default::default()).is_some()
    }

    /// `None` when [`Self::printable`] is no for `t`; else the types it was found to be yes for.
    /// `known` has its answers so far.
    ///
    /// Each type is looked at once, nearest first, down to 16 levels: classes that name each
    /// other have far more paths through their fields than types.
    pub(crate) fn printable_parts(
        &mut self,
        t: TyId,
        known: &FxHashMap<TyId, bool>,
    ) -> Option<Vec<TyId>> {
        const LEVELS: u32 = 16;
        // Most types have no parts.
        let mut level = self.print_parts(t)?;
        if level.is_empty() {
            return Some(vec![t]);
        }
        let mut seen: FxHashSet<TyId> = [t].into_iter().collect();
        level.retain(|p| known.get(p) != Some(&true) && seen.insert(*p));
        for _ in 0..LEVELS {
            let mut next = vec![];
            for t in level {
                for p in self.print_parts(t)? {
                    if known.get(&p) != Some(&true) && seen.insert(p) {
                        next.push(p);
                    }
                }
            }
            if next.is_empty() {
                // What each of them reaches was looked at too.
                return Some(seen.into_iter().collect());
            }
            level = next;
        }
        Some(vec![t])
    }

    /// The types of the values that printing a `t` prints; `None` when it can't be printed itself.
    fn print_parts(&mut self, t: TyId) -> Option<Vec<TyId>> {
        if self.cx.dynamic(t).is_some() {
            // Printed by the glue of the type it holds (hir_encodings.md "any and unknown").
            return Some(vec![]);
        }
        let mut parts = match self.cx.ty.kind(t).clone() {
            TyKind::FnPtr { .. }
            | TyKind::Closure(_)
            | TyKind::Dyn(..)
            | TyKind::Unit
            | TyKind::Simd(_)
            | TyKind::Shared(_) => return None,
            // A promise prints its state and, once settled, its value.
            TyKind::Promise(v, e) => vec![v, e],
            TyKind::Adt(d, args) => {
                // A class printed through its `[INSPECT]()` shows what that returns.
                if let Some((_, ret)) = crate::hooks::hook(self.cx, d, &args, crate::hooks::INSPECT)
                {
                    return Some(vec![ret]);
                }
                // A record prints its entries (its accessors are not enumerable).
                if Some(d) == self.cx.prelude_adt("Record") {
                    return Some(args);
                }
                let tys: Vec<TyId> = match &self.cx.info[d.0 as usize] {
                    crate::defs::DefInfo::Adt(a) => a.fields.iter().map(|f| f.ty).collect(),
                    crate::defs::DefInfo::Enum(e) => {
                        e.variants.iter().flat_map(|v| v.payload.clone()).collect()
                    }
                    _ => vec![],
                };
                // A `void` field of an object literal keeps no value to print.
                return Some(tys.into_iter().map(|f| self.cx.subst(f, &args)).collect());
            }
            k => crate::types::contents(&k),
        };
        parts.retain(|&p| p != self.cx.ty.unit);
        Some(parts)
    }
}

/// [`FnCx::printable`] for type after type: adds its answer for `t` to `known`, which has those so
/// far, with the types found printable on the way.
pub(crate) fn note_printable(cx: &mut Ctx, t: TyId, known: &mut FxHashMap<TyId, bool>) {
    match crate::body::driver::detached(cx, 0, &[]).printable_parts(t, known) {
        Some(parts) => known.extend(parts.into_iter().map(|p| (p, true))),
        None => {
            known.insert(t, false);
        }
    }
}
