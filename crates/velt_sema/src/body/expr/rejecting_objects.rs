//! `{ p: Promise<string> }` where `{ p: Promise<string, any> }` is expected, in a program that
//! may hold a promise that rejects as `any` (`FnTypeSeeds::any_rejects`): the types an `any` is
//! converted to take `any`'s errors there (`throws/promise_sites.rs`), which the program wrote as
//! the type of the object itself. The value stays that object: the promises' value types are
//! added to `hir::Program::any_rejecting`, for which lowering has one promise type whatever it
//! rejects with. Any other program copies the fields (`object_copy.rs`), or refuses the value.

use crate::hir::{self, AdtKind, TyId, TyKind};

use super::iface_adapt::has_params;
use crate::body::FnCx;

/// How deep the types are compared.
const MAX_DEPTH: u32 = 8;

impl FnCx<'_, '_> {
    /// `h` as the type `exp`, when the two are one type for lowering (module docs).
    pub(super) fn as_rejecting(&mut self, h: hir::Expr, exp: TyId) -> Result<hir::Expr, hir::Expr> {
        // A promise itself is widened (`adapt_promise`), which also starts a call's.
        let object = !matches!(self.cx.ty.kind(exp), TyKind::Promise(..));
        if !object || !self.cx.any_rejects() || self.cx.scopes[self.module].is_std {
            return Err(h);
        }
        let mut values = vec![];
        if !self.differ_in_errors(h.ty, exp, &mut values, 0) || values.is_empty() {
            return Err(h);
        }
        self.cx.add_rejecting(&values);
        let span = h.span;
        Ok(self.mk(hir::ExprKind::Upcast(Box::new(h)), exp, span))
    }

    /// Is `from` the type `to` but for what its promises reject with, which `to`'s may as well?
    /// Adds the value types of those promises to `values`.
    fn differ_in_errors(
        &mut self,
        from: TyId,
        to: TyId,
        values: &mut Vec<TyId>,
        depth: u32,
    ) -> bool {
        if from == to || self.cx.same_layout(from, to) {
            return true;
        }
        if depth > MAX_DEPTH {
            return false;
        }
        let (a, b) = (self.cx.ty.kind(from).clone(), self.cx.ty.kind(to).clone());
        let mut all = |s: &mut Self, xs: &[TyId], ys: &[TyId]| {
            xs.len() == ys.len()
                && (xs.iter().zip(ys)).all(|(&x, &y)| s.differ_in_errors(x, y, values, depth + 1))
        };
        match (a, b) {
            (TyKind::Promise(x, e), TyKind::Promise(y, f)) => {
                let same = x == y
                    && !has_params(self.cx, from)
                    && !self.cx.mentions_err_var(x)
                    && self.cx.error_outside(Some(f), Some(e)).is_none();
                if same {
                    values.push(x);
                }
                same
            }
            (TyKind::Array(x), TyKind::Array(y)) => all(self, &[x], &[y]),
            (TyKind::Option(x, m), TyKind::Option(y, n)) => m == n && all(self, &[x], &[y]),
            (TyKind::Map(k, x), TyKind::Map(l, y)) => k == l && all(self, &[x], &[y]),
            (TyKind::Tuple(xs), TyKind::Tuple(ys)) => all(self, &xs, &ys),
            (
                TyKind::FnPtr {
                    params: p,
                    ret: x,
                    throws: t,
                    rest: r,
                },
                TyKind::FnPtr {
                    params: q,
                    ret: y,
                    throws: u,
                    rest: s,
                },
            ) => p == q && t == u && r == s && all(self, &[x], &[y]),
            (TyKind::Adt(..), TyKind::Adt(..)) => {
                match (self.fields_and_types(from), self.fields_and_types(to)) {
                    (Some(xs), Some(ys)) => {
                        let names = |fs: &[Field]| -> Vec<(String, bool, bool)> {
                            fs.iter().map(|f| f.0.clone()).collect()
                        };
                        let tys = |fs: &[Field]| -> Vec<TyId> { fs.iter().map(|f| f.1).collect() };
                        names(&xs) == names(&ys) && all(self, &tys(&xs), &tys(&ys))
                    }
                    _ => false,
                }
            }
            _ => false,
        }
    }

    /// The fields of an object type (written as a type or a field-only interface).
    fn fields_and_types(&mut self, t: TyId) -> Option<Vec<Field>> {
        let TyKind::Adt(d, args) = self.cx.ty.kind(t).clone() else {
            return None;
        };
        let a = self.cx.adt(d)?;
        if a.kind != AdtKind::Anon && !self.cx.field_only_of.contains_key(&d) {
            return None;
        }
        let fields: Vec<Field> = (a.fields.iter())
            .map(|f| {
                let presence = crate::anon::has_presence(&self.cx.ty, a.kind, f);
                ((f.name.clone(), f.optional, presence), f.ty)
            })
            .collect();
        Some(
            (fields.into_iter())
                .map(|(n, t)| (n, self.cx.subst(t, &args)))
                .collect(),
        )
    }
}

/// A field's name, whether it is optional and keeps a presence flag, and its type.
type Field = ((String, bool, bool), TyId);
