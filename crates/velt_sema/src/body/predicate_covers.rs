//! The members a type predicate's `false` branch leaves out when its type is no member of the
//! tested union (https://veltlang.com/docs/reference/types/ "Type predicates";
//! `predicate_unrelated`). TypeScript removes every member assignable to the predicate's type:
//! `isRef(x)` with `isRef(v: unknown): v is Ref` (that is `Ref<KeyTuple, unknown>`) takes a
//! `Ref<[], unknown>` out of `x` where it is `false`. Every value of such a member is a value of
//! the predicate's type, so a predicate that answers correctly is never `false` for one; the
//! run-time check of the call's result (`predicates`) makes a wrong answer a `TypeError`.
//!
//! [`FnCx::predicate_covers`] is that assignability for the types a predicate is written with:
//! the same type, `unknown` and `any`, unions, `T | null`, literals, arrays and tuples, promises,
//! functions (results covariant, parameters contravariant, a source that takes fewer
//! parameters fits) and object types (each field of the target, with a field of the member of a
//! type that fits it). Anything else (class instances, interface values, type parameters) is
//! not covered, and the member stays, as before.

use super::FnCx;
use crate::any::Dynamic;
use crate::hir::{AdtKind, TyId, TyKind};

/// How deep the relation looks into nested types before it answers "not covered".
const DEPTH: u32 = 8;

impl FnCx<'_, '_> {
    /// Is every value of member type `m` a value of predicate type `target` (module docs)?
    pub(in crate::body) fn predicate_covers(&mut self, m: TyId, target: TyId) -> bool {
        self.assignable(m, target, 0)
    }

    fn assignable(&mut self, a: TyId, b: TyId, depth: u32) -> bool {
        if a == b || self.cx.ty.is_bottom(a) {
            return true;
        }
        if depth > DEPTH {
            return false;
        }
        let d = depth + 1;
        if matches!(self.cx.dynamic(b), Some(Dynamic::Any | Dynamic::Unknown)) {
            return true;
        }
        if let Some(ms) = self.cx.union_members(a) {
            return ms.iter().all(|&m| self.assignable(m, b, d));
        }
        match (self.cx.ty.kind(a).clone(), self.cx.ty.kind(b).clone()) {
            (TyKind::Option(x, nx), TyKind::Option(y, ny)) => {
                return (nx == ny || ny == crate::hir::Nothing::Both) && self.assignable(x, y, d);
            }
            (TyKind::Option(..), _) => return false,
            (_, TyKind::Option(y, _)) => return self.assignable(a, y, d),
            _ => {}
        }
        if let Some(ms) = self.cx.union_members(b) {
            return ms.iter().any(|&m| self.assignable(a, m, d));
        }
        if self.cx.lit_value(a).is_some() {
            let base = self.cx.widened(a);
            return base != a && self.assignable(base, b, d);
        }
        let (a, b) = (self.cx.ty.mutable_twin(a), self.cx.ty.mutable_twin(b));
        match (self.cx.ty.kind(a).clone(), self.cx.ty.kind(b).clone()) {
            (TyKind::Array(x), TyKind::Array(y)) => self.assignable(x, y, d),
            (TyKind::Tuple(xs), TyKind::Array(y)) => xs.iter().all(|&x| self.assignable(x, y, d)),
            (TyKind::Tuple(xs), TyKind::Tuple(ys)) => {
                xs.len() == ys.len() && xs.iter().zip(&ys).all(|(&x, &y)| self.assignable(x, y, d))
            }
            (TyKind::Promise(x, _), TyKind::Promise(y, _)) => self.assignable(x, y, d),
            (TyKind::FnPtr { .. }, TyKind::FnPtr { .. }) => self.fn_assignable(a, b, d),
            (TyKind::Adt(..), TyKind::Adt(..)) => self.object_assignable(a, b, d),
            _ => false,
        }
    }

    /// Function type `a` where function type `b` is expected: `b`'s result takes `a`'s, and
    /// each argument a caller of `b` passes is one `a`'s parameter takes.
    fn fn_assignable(&mut self, a: TyId, b: TyId, d: u32) -> bool {
        let (
            TyKind::FnPtr {
                params: pa,
                ret: ra,
                rest: rest_a,
                ..
            },
            TyKind::FnPtr {
                params: pb,
                ret: rb,
                rest: rest_b,
                ..
            },
        ) = (self.cx.ty.kind(a).clone(), self.cx.ty.kind(b).clone())
        else {
            return false;
        };
        if rb != self.cx.ty.unit && !self.assignable(ra, rb, d) {
            return false;
        }
        let fixed_a = pa.len() - usize::from(rest_a);
        let fixed_b = pb.len() - usize::from(rest_b);
        let elem = |s: &mut Self, rest: bool, ps: &[TyId]| -> Option<TyId> {
            let last = *ps.last().filter(|_| rest)?;
            let last = s.cx.ty.mutable_twin(last);
            match s.cx.ty.kind(last) {
                TyKind::Array(e) => Some(*e),
                _ => None,
            }
        };
        let rest_elem_a = elem(self, rest_a, &pa);
        let rest_elem_b = elem(self, rest_b, &pb);
        if (rest_a && rest_elem_a.is_none()) || (rest_b && rest_elem_b.is_none()) {
            return false;
        }
        // What a caller of `b` passes at position `i`: a fixed parameter, an element of its
        // rest parameter, or nothing.
        let passed = |i: usize| match i < fixed_b {
            true => Some(pb[i]),
            false => rest_elem_b,
        };
        for (i, &p) in pa[..fixed_a].iter().enumerate() {
            match passed(i) {
                Some(arg) if self.assignable(arg, p, d) => {}
                // An argument left out is `undefined`, which a `T | undefined` parameter takes.
                None if self.cx.ty.opt_payload(p).is_some() => {}
                _ => return false,
            }
        }
        if let Some(e) = rest_elem_a {
            let passed_rest: Vec<TyId> = pb.iter().take(fixed_b).skip(fixed_a).copied().collect();
            if !passed_rest.iter().all(|&p| self.assignable(p, e, d)) {
                return false;
            }
            if let Some(eb) = rest_elem_b {
                return self.assignable(eb, e, d);
            }
        }
        true
    }

    /// Object type `a` where object type `b` is expected: each field of `b` is one of `a` of a
    /// type that fits it (a missing field only where `b`'s is optional).
    fn object_assignable(&mut self, a: TyId, b: TyId, d: u32) -> bool {
        // An object type (an anonymous one, or a field-only interface's), as
        // `predicate_unrelated` reads a predicate's type: its fields are all its members.
        let anon = |s: &Self, t: TyId| match s.cx.ty.kind(t) {
            TyKind::Adt(def, _) => {
                s.cx.adt(*def).is_some_and(|x| x.kind == AdtKind::Anon)
                    || s.cx.field_only_of.contains_key(def)
            }
            _ => false,
        };
        if !anon(self, a) || !anon(self, b) || self.cx.union_def(b).is_some() {
            return false;
        }
        let TyKind::Adt(def, _) = self.cx.ty.kind(b).clone() else {
            return false;
        };
        let fields: Vec<(String, bool)> = match self.cx.adt(def) {
            Some(x) => (x.fields.iter())
                .map(|f| (f.name.clone(), f.optional))
                .collect(),
            None => return false,
        };
        for (name, optional) in fields {
            let Some((_, want)) = self.cx.field_of(b, &name) else {
                return false;
            };
            match self.cx.field_of(a, &name) {
                Some((_, have)) if self.assignable(have, want, d) => {}
                None if optional => {}
                _ => return false,
            }
        }
        true
    }
}
