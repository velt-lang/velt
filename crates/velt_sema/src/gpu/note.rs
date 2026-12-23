//! What the check of types says more in a program with `@gpu` functions.

use velt_common::{Diagnostic, Label, Span};

use crate::body::FnCx;
use crate::defs::DefInfo;
use crate::hir::{self, DefId, ExprKind as H, FloatTy, TyId, TyKind};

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
        let mut told: Vec<Span> = vec![];
        crate::visit_ref::exprs_in(found, &mut |e| {
            let (name, at) = match &e.kind {
                H::Local(l, _) if float(e.ty, FloatTy::F64) => {
                    let local = &self.f.locals[l.0 as usize];
                    (&local.name, local.span)
                }
                H::Global(g) if float(e.ty, FloatTy::F64) => match self.cx.info.get(g.0 as usize) {
                    Some(DefInfo::Global(g)) => (&g.name, g.span),
                    _ => return,
                },
                _ => return,
            };
            if !told.contains(&at) && !name.starts_with(['<', '#']) {
                told.push(at);
                let label = format!(
                    "`{name}` is a `number`, an `f64`: for an `f32` write `{name}: f32 = …`"
                );
                d.labels.push(Label {
                    span: at,
                    message: label,
                });
            }
        });
        d
    }

    /// Is `d` velt/gpu's `GpuCode`, of one function type (`from`) and of another (`to`)? No field
    /// says so, which would make the two alike, as in TypeScript, and the type is there to be told
    /// apart by.
    pub(crate) fn other_gpu_code(&mut self, d: DefId, from: &[TyId], to: &[TyId]) -> bool {
        let code = self.cx.gpu.code.map(|c| self.cx.fn_info(c).ret);
        let is_code =
            code.is_some_and(|t| matches!(self.cx.ty.kind(t), TyKind::Adt(c, _) if *c == d));
        let ([from], [to], true) = (from, to, is_code) else {
            return false;
        };
        self.cx.dynamic(*to).is_none() && !self.converts_to(*from, *to)
    }
}
