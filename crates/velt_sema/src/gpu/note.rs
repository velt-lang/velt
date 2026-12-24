//! What the check of types says more in a program with `@gpu` functions.

use velt_common::{Diagnostic, Label, Span};

use crate::body::FnCx;
use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::{self, ExprKind as H, FloatTy, TyId, TyKind};

impl FnCx<'_, '_> {
    /// `d`, the error that `found` is an `f64` where an `f32` is `expected`, in a program with
    /// `@gpu` functions: with the constants in `found` that would be an `f32` if they said so.
    pub(crate) fn gpu_number_note(
        &self,
        expected: TyId,
        found: &hir::Expr,
        mut d: Diagnostic,
    ) -> Diagnostic {
        let float = |t: TyId, f: FloatTy| matches!(self.cx.ty.kind(t), TyKind::Float(x) if *x == f);
        if self.cx.gpu.marked.is_empty()
            || !float(expected, FloatTy::F32)
            || !float(found.ty, FloatTy::F64)
        {
            return d;
        }
        // `i` in `x[i]` is a number whatever the element is.
        let mut indices: Vec<Span> = vec![];
        crate::visit_ref::exprs_in(found, &mut |e| {
            if let H::Index { index, .. } = &e.kind {
                crate::visit_ref::exprs_in(index, &mut |i| indices.push(i.span));
            }
        });
        let mut told: Vec<Span> = vec![];
        crate::visit_ref::exprs_in(found, &mut |e| {
            if indices.contains(&e.span) {
                return;
            }
            let (name, at, changes) = match &e.kind {
                H::Local(l, _) if float(e.ty, FloatTy::F64) => {
                    let local = &self.f.locals[l.0 as usize];
                    (&local.name, local.span, local.mutable)
                }
                H::Global(g) if float(e.ty, FloatTy::F64) => match self.cx.info.get(g.0 as usize) {
                    Some(DefInfo::Global(g)) => (&g.name, g.span, false),
                    _ => return,
                },
                _ => return,
            };
            if !told.contains(&at) && !name.starts_with(['<', '#']) {
                told.push(at);
                // One that counts has to stay a whole number.
                let cast = if changes {
                    format!("`{name} as f32` or ")
                } else {
                    String::new()
                };
                let label = format!(
                    "`{name}` is a `number`, an `f64`: for an `f32` write {cast}`{name}: f32 = …`"
                );
                d.labels.push(Label {
                    span: at,
                    message: label,
                });
            }
        });
        d
    }

    /// `d`, the error that `found` isn't the struct `expected`, in a program with `@gpu` functions:
    /// where `found` is a variable with the struct's fields that doesn't say it is one.
    pub(crate) fn gpu_struct_note(
        &self,
        expected: TyId,
        found: &hir::Expr,
        mut d: Diagnostic,
    ) -> Diagnostic {
        let H::Local(l, _) = &found.kind else {
            return d;
        };
        let names = self.cx.untyped_fields(found.ty);
        if self.cx.gpu.marked.is_empty()
            || !self.cx.declared_struct(expected)
            || names.is_none_or(|n| self.cx.field_names(expected) != Some(n))
        {
            return d;
        }
        let local = &self.f.locals[l.0 as usize];
        if !local.name.starts_with(['<', '#']) {
            let (name, ty) = (&local.name, self.cx.display(expected));
            let message = format!("`{name}` is an object without a type: write `{name}: {ty} = …`");
            let span = local.span;
            d.labels.push(Label { span, message });
        }
        d
    }
}

impl Ctx<'_> {
    /// The names of the fields of `t`, a class, struct or object, in the order of the alphabet.
    fn field_names(&self, t: TyId) -> Option<Vec<&str>> {
        let TyKind::Adt(d, _) = self.ty.kind(t) else {
            return None;
        };
        let mut names: Vec<&str> = (self.adt(*d)?.fields.iter())
            .map(|f| f.name.as_str())
            .collect();
        names.sort_unstable();
        Some(names)
    }

    /// Those of `t` when it is an object's own type, `{ x: f32 }`, that nobody named.
    fn untyped_fields(&self, t: TyId) -> Option<Vec<&str>> {
        self.display(t)
            .starts_with('{')
            .then(|| self.field_names(t))?
    }

    /// The only `struct` of the program with the fields of `t`, an object's own type.
    pub(super) fn struct_like(&self, t: TyId) -> Option<String> {
        let names = self.untyped_fields(t)?;
        let mut like = self.info.iter().filter_map(|i| match i {
            DefInfo::Adt(a) if a.kind == hir::AdtKind::Struct && a.generics.names.is_empty() => {
                let is_std = self.modules.get(a.module).is_some_and(|m| m.is_std);
                let mut own: Vec<&str> = a.fields.iter().map(|f| f.name.as_str()).collect();
                own.sort_unstable();
                (!is_std && own == names && !a.name.starts_with('{')).then(|| a.name.clone())
            }
            _ => None,
        });
        like.next().filter(|_| like.next().is_none())
    }
}
