//! Anonymous object types that reach themselves (`Cx::canon`): `interface List<T> { v: T; next:
//! List<T> | null }` at `number`. Such an instance stays as it is, a type of its own behind a
//! pointer, as its fields name it. The same fields written out (`{ v: number; next: List<number> |
//! null }`) don't reach themselves, but a value of one is a value of the other, the same object:
//! that shape is the instance.

use velt_sema::hir::{self, AdtKind, DefId, TyId};

use super::types::ShapeField;
use super::Cx;

impl Cx<'_> {
    /// The recursive generic instance that `t`, def `d` at canonical `args`, is or has the shape
    /// of, if there is one (module docs). The fields of a written-out shape name the instance, so
    /// it is known by the time they are canonical.
    pub(super) fn recursive_shape(&mut self, d: DefId, args: &[TyId], t: TyId) -> Option<TyId> {
        let hir = self.hir;
        let hir::Def::Adt(a) = hir.def(d) else {
            return None;
        };
        if a.kind != AdtKind::Anon {
            return None;
        }
        let recursive = self.reaches_itself(d);
        if recursive {
            if args.is_empty() {
                return None;
            }
            // Itself while its fields are made canonical.
            self.anon.memo.insert_new(t, t);
        }
        let mark = self.unreduced.len();
        let fields = a.fields.iter();
        let key: Vec<ShapeField> = fields
            .map(|f| {
                let ty = self.subst_raw(f.ty, args);
                (f.name.clone(), self.canon(ty), f.optional, f.presence)
            })
            .collect();
        if self.unreduced.len() > mark {
            // Nothing is kept of a type that can't be reduced (`Cx::canon`).
            if recursive {
                self.anon.memo.forget(t);
            }
            return recursive.then_some(t);
        }
        match recursive {
            true => Some(*self.anon.recursive_shapes.entry(key).or_insert(t)),
            false => self.anon.recursive_shapes.get(&key).copied(),
        }
    }
}
