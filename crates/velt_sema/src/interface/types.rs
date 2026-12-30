//! The hash of a type by its structure and the names in it, over a finished program ([`super::Summary`]) and
//! over the context of a check (`crate::facts`) alike.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use crate::hir::{DefId, TyId, TyKind};

/// Where types and the names of definitions are read from.
pub(crate) trait Named<'p> {
    fn kind(&self, t: TyId) -> &'p TyKind;
    /// Hashes what stands for definition `d`.
    fn def_into(&mut self, d: DefId, s: &mut DefaultHasher);
    /// The hash of `t`, where it was made before.
    fn known(&self, t: TyId) -> Option<u64>;
    /// Keeps what was made of `t`, and gives the number that stands for it from now on.
    fn keep(&mut self, t: TyId, hash: u64) -> u64;

    fn ty(&mut self, t: TyId) -> u64 {
        if let Some(h) = self.known(t) {
            return h;
        }
        let mut s = DefaultHasher::new();
        let kind = self.kind(t);
        std::mem::discriminant(kind).hash(&mut s);
        match kind {
            TyKind::Int(i) => i.hash(&mut s),
            TyKind::Float(f) => f.hash(&mut s),
            TyKind::Bool
            | TyKind::Str
            | TyKind::Unit
            | TyKind::Never
            | TyKind::Error
            | TyKind::Symbol => {}
            TyKind::Adt(d, args) | TyKind::Dyn(d, args) => {
                self.def_into(*d, &mut s);
                self.tys_into(args, &mut s);
            }
            TyKind::Array(x) | TyKind::Shared(x) | TyKind::Ptr(x) => self.ty(*x).hash(&mut s),
            TyKind::Map(a, b) | TyKind::Result(a, b) | TyKind::Promise(a, b) => {
                (self.ty(*a), self.ty(*b)).hash(&mut s)
            }
            TyKind::Tuple(xs) => self.tys_into(xs, &mut s),
            TyKind::Option(x, n) => (self.ty(*x), n).hash(&mut s),
            TyKind::FnPtr {
                params,
                ret,
                throws,
                rest,
            } => {
                self.tys_into(params, &mut s);
                (self.ty(*ret), self.ty(*throws), rest).hash(&mut s);
            }
            TyKind::Closure(d) => self.def_into(*d, &mut s),
            TyKind::Param(n) => n.hash(&mut s),
            TyKind::Literal(v) => v.hash(&mut s),
            TyKind::Simd(v) => v.hash(&mut s),
            TyKind::Op(op, args) => {
                op.hash(&mut s);
                self.tys_into(args, &mut s);
            }
        }
        self.keep(t, s.finish())
    }

    fn tys_into(&mut self, ts: &[TyId], s: &mut DefaultHasher) {
        ts.len().hash(s);
        for &t in ts {
            self.ty(t).hash(s);
        }
    }
}
