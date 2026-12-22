//! Anonymous object types that reach themselves (`Cx::canon`): `interface List<T> { v: T; next:
//! List<T> | null }` at `number`. Such an instance stays as it is, a type of its own behind a
//! pointer, as its fields name it. The same fields written out (`{ v: number; next: List<number> |
//! null }`) don't reach themselves, but a value of one is a value of the other, the same object:
//! that shape is the instance.

use rustc_hash::FxHashSet;
use velt_sema::hir::{self, AdtKind, DefId, TyId, TyKind};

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
            self.anon.memo.entry(t).or_insert(t);
        }
        let fields = a.fields.iter();
        let key: Vec<ShapeField> = fields
            .map(|f| {
                let ty = self.subst_raw(f.ty, args);
                (f.name.clone(), self.canon(ty), f.optional, f.presence)
            })
            .collect();
        match recursive {
            true => Some(*self.anon.recursive_shapes.entry(key).or_insert(t)),
            false => self.anon.recursive_shapes.get(&key).copied(),
        }
    }

    /// Does anonymous def `d` reach itself through the fields of object types
    /// (`interface List<T> { tail?: List<T> }`, #376)? Its instances stay as they are, as in
    /// sema (velt_sema `anon.rs`): canonicalizing one would canonicalize its own fields without
    /// end.
    pub(super) fn reaches_itself(&mut self, d: DefId) -> bool {
        if let Some(&r) = self.anon.recursive.get(&d) {
            return r;
        }
        let hir = self.hir;
        let fields = |x: DefId| match hir.def(x) {
            hir::Def::Adt(a) if a.kind == AdtKind::Anon => a.fields.iter().map(|f| f.ty).collect(),
            hir::Def::Enum(e) if e.is_union => e.variants.iter().map(|v| v.payload[0]).collect(),
            _ => vec![],
        };
        let mut seen = FxHashSet::default();
        let mut stack: Vec<TyId> = fields(d);
        let mut found = false;
        while let Some(t) = stack.pop() {
            if !seen.insert(t) {
                continue;
            }
            match self.kind(t) {
                TyKind::Adt(x, _) if x == d => {
                    found = true;
                    break;
                }
                TyKind::Adt(x, args) | TyKind::Dyn(x, args) => {
                    stack.extend(fields(x));
                    stack.extend(args);
                }
                TyKind::Tuple(es) | TyKind::Op(_, es) => stack.extend(es),
                TyKind::Array(e) | TyKind::Option(e, _) | TyKind::Shared(e) => stack.push(e),
                TyKind::Map(a, b) | TyKind::Result(a, b) | TyKind::Promise(a, b) => {
                    stack.extend([a, b]);
                }
                TyKind::FnPtr {
                    params,
                    ret,
                    throws,
                    ..
                } => {
                    stack.extend(params);
                    stack.extend([ret, throws]);
                }
                _ => {}
            }
        }
        self.anon.recursive.insert(d, found);
        found
    }
}
