//! Which types hold a dynamic value (`Intrinsic::HoldsDynamic`, `HoldsDynamicOrClass`), whose
//! JavaScript text is the value's.

use velt_sema::hir::{self, TyId, TyKind};

use super::cx::Cx;

impl Cx<'_> {
    /// Is `t` `any`, `unknown` or `object`, or an array, tuple, union or nullable type holding
    /// one (`Intrinsic::HoldsDynamic`): a type whose JavaScript text is the value's, not its
    /// static `ToString` (a `Function` is not written as a dynamic value's text)?
    pub(super) fn holds_dynamic(&mut self, t: TyId) -> bool {
        self.holds_dynamic_besides(t, &mut vec![])
    }

    /// [`Self::holds_dynamic`], `seen` being the unions looked at already: one may hold itself
    /// (`type Child = string | Child[]`).
    fn holds_dynamic_besides(&mut self, t: TyId, seen: &mut Vec<TyId>) -> bool {
        match self.raw_kind(t).clone() {
            TyKind::Dyn(d, _) if self.hir.function() == Some(d) => false,
            TyKind::Array(e) | TyKind::Option(e, _) => self.holds_dynamic_besides(e, seen),
            TyKind::Tuple(es) => es.iter().any(|e| self.holds_dynamic_besides(*e, seen)),
            TyKind::Adt(d, _) if matches!(self.hir.def(d), hir::Def::Enum(e) if e.is_union) => {
                if seen.contains(&t) {
                    return false;
                }
                seen.push(t);
                let n = self.enum_def(d).variants.len() as u32;
                (0..n).any(|v| {
                    let member = self.variant_tys(t, v);
                    (member.iter()).any(|m| self.holds_dynamic_besides(*m, seen))
                })
            }
            _ => self.is_dynamic(t),
        }
    }

    /// [`Self::holds_dynamic`], or a class instance (`Intrinsic::HoldsDynamicOrClass`). A union
    /// (`"x" | "y"`, an `Adt` of an enum definition) is neither. A class instance inside `null` /
    /// `undefined` (`C | null`) is one too: as an `any`, the nothing is written as such (#5385).
    pub(super) fn holds_dynamic_or_class(&mut self, t: TyId) -> bool {
        let class = |d: &hir::Def| matches!(d, hir::Def::Adt(a) if a.kind == hir::AdtKind::Class);
        let mut core = t;
        while let TyKind::Option(e, _) = self.raw_kind(core) {
            core = *e;
        }
        self.holds_dynamic(t)
            || matches!(self.raw_kind(core), TyKind::Adt(d, _) if class(self.hir.def(*d)))
    }
}
