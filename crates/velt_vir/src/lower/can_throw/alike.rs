//! May two types be one once their type parameters are filled in?

use velt_sema::hir::{AdtKind, Def, Program, TyId, TyKind, TyTable};

/// How deep the types are compared: what is below may be anything.
const DEPTH: u32 = 6;

/// May a value of function type `a` be one of function type `b`, each in the terms of a generic
/// definition of its own? A "yes" too many costs a test after a call, a "no" too many an error
/// nobody looks for: what isn't known to differ is alike. What the types throw isn't compared.
pub(super) fn alike(p: &Program, types: &TyTable, a: TyId, b: TyId) -> bool {
    Alike { p, types }.ty(a, b, 0)
}

struct Alike<'a> {
    p: &'a Program,
    /// The program's types, or lowering's, which begin with them.
    types: &'a TyTable,
}

impl Alike<'_> {
    fn ty(&self, a: TyId, b: TyId, depth: u32) -> bool {
        if a == b || depth > DEPTH {
            return true;
        }
        let (ka, kb) = (self.types.kind(a), self.types.kind(b));
        if self.open(ka) || self.open(kb) {
            return true;
        }
        let t = |x: &TyId, y: &TyId| self.ty(*x, *y, depth + 1);
        let all = |x: &[TyId], y: &[TyId]| {
            x.len() == y.len() && x.iter().zip(y).all(|(x, y)| self.ty(*x, *y, depth + 1))
        };
        match (ka, kb) {
            (TyKind::Adt(d, xs), TyKind::Adt(e, ys)) => match d == e {
                true => all(xs, ys),
                // Objects of one shape are one type, whichever definition names it.
                false => self.shape(ka) && self.shape(kb),
            },
            (TyKind::Dyn(d, xs), TyKind::Dyn(e, ys)) => d == e && all(xs, ys),
            (TyKind::Array(x), TyKind::Array(y))
            | (TyKind::Option(x, _), TyKind::Option(y, _))
            | (TyKind::Shared(x), TyKind::Shared(y))
            | (TyKind::Ptr(x), TyKind::Ptr(y))
            // What a promise rejects with may be widened by its value's type.
            | (TyKind::Promise(x, _), TyKind::Promise(y, _)) => t(x, y),
            (TyKind::Map(x, v), TyKind::Map(y, w)) => t(x, y) && t(v, w),
            (TyKind::Tuple(xs), TyKind::Tuple(ys)) => all(xs, ys),
            (
                TyKind::FnPtr { params: xs, ret: r, rest: false, .. },
                TyKind::FnPtr { params: ys, ret: s, rest: false, .. },
            ) => all(xs, ys) && t(r, s),
            // A rest parameter that is a tuple becomes parameters of their own.
            (TyKind::FnPtr { ret: r, .. }, TyKind::FnPtr { ret: s, .. }) => t(r, s),
            _ => ka == kb,
        }
    }

    /// May the type be any other once its parameters are known?
    fn open(&self, k: &TyKind) -> bool {
        match k {
            TyKind::Param(_) | TyKind::Op(..) | TyKind::Error => true,
            // A union of parameters may be left with one member.
            TyKind::Adt(d, args) => {
                !args.is_empty() && matches!(self.p.def(*d), Def::Enum(e) if e.is_union)
            }
            TyKind::Option(e, _) => self.open(self.types.kind(*e)),
            _ => false,
        }
    }

    /// Is it an object type or a union that others of its shape are one with?
    fn shape(&self, k: &TyKind) -> bool {
        let TyKind::Adt(d, _) = k else { return false };
        match self.p.def(*d) {
            Def::Adt(a) => a.kind == AdtKind::Anon,
            Def::Enum(e) => e.is_union,
            _ => false,
        }
    }
}
