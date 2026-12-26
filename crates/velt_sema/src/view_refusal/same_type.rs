//! Whether two types are one once lowered, so that a view of a value of one is the value itself.

use crate::ctx::Ctx;
use crate::hir::{TyId, TyKind};

impl Ctx<'_> {
    /// Are `a` and `b` one type once lowered, so that a value of one is a value of the other?
    pub(crate) fn one_type(&mut self, a: TyId, b: TyId) -> bool {
        if self.same_plain(a, b) {
            return true;
        }
        let (a, b) = (self.without_readonly(a), self.without_readonly(b));
        // Most of those asked are of two kinds, which none of the rules below takes for one.
        let kind = |t: TyId| std::mem::discriminant(self.ty.kind(t));
        if kind(a) != kind(b) {
            return false;
        }
        self.one_shape(a, b, &mut vec![])
    }

    /// Are erased types `a` and `b` one, anonymous object types by their fields? Not by their
    /// canonical types: making one of a shape the program has none of changes how the types
    /// made before it are lowered. `seen`: the pairs being compared (recursive types).
    fn one_shape(&mut self, a: TyId, b: TyId, seen: &mut Vec<(TyId, TyId)>) -> bool {
        if a == b || seen.contains(&(a, b)) {
            return true;
        }
        let (ka, kb) = (self.ty.kind(a).clone(), self.ty.kind(b).clone());
        seen.push((a, b));
        let never = self.ty.never;
        let children = |k: &TyKind| {
            let mut out = vec![];
            let k = crate::types::map_children(k, &mut |x| {
                out.push(x);
                never
            });
            (k, out)
        };
        let ((sa, ca), (sb, cb)) = (children(&ka), children(&kb));
        let same = match (&ka, &kb) {
            // Whatever they reject with (`hir::Program::any_rejecting`).
            (TyKind::Promise(x, _), TyKind::Promise(y, _)) if self.one_promise(*x) => {
                self.one_shape(*x, *y, seen)
            }
            _ if sa == sb => ca
                .into_iter()
                .zip(cb)
                .all(|(x, y)| self.one_shape(x, y, seen)),
            (TyKind::Adt(d, x), TyKind::Adt(e, y)) => {
                match (self.shape_fields(*d, x), self.shape_fields(*e, y)) {
                    (Some(x), Some(y)) if x.len() == y.len() => x
                        .into_iter()
                        .zip(y)
                        .all(|(x, y)| (x.0, x.2) == (y.0, y.2) && self.one_shape(x.1, y.1, seen)),
                    _ => false,
                }
            }
            _ => false,
        };
        seen.pop();
        same
    }

    /// Are `a` and `b` one type, error-set variables aside?
    pub(super) fn same_plain(&mut self, a: TyId, b: TyId) -> bool {
        a == b || self.plain_type(a) == self.plain_type(b)
    }
}
