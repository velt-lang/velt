//! Small arrays a function makes for itself, `const w: f32[] = [a, b, c]`: a variable of WGSL's
//! `array<f32, 3>`. The length is that of the literal, so nothing else gives one: it never grows, and
//! it stays the function's own, as WGSL would pass a copy where Velt passes the array itself.

use velt_common::{Diagnostic, Span};

use super::{Builder, Reported, Slot, R};
use crate::gpu::ir::{Array, Expr, StmtKind, VarId};
use crate::hir::{self, DefId, ExprKind as H, FloatTy, TyKind};

const RULES: &str = "an array made there is a variable: it has the length it is written with and never grows; read and write its elements, ask for its `length`, and nothing else";

impl Builder<'_, '_> {
    /// `const local = [xs]`.
    pub(super) fn declare_array(
        &mut self,
        l: hir::LocalId,
        local: &hir::LocalDef,
        xs: &[hir::Expr],
        span: Span,
    ) -> R<()> {
        let elem = match self.cx.ty.kind(local.ty) {
            TyKind::Array(t) => *t,
            _ => return Err(Reported),
        };
        if matches!(self.cx.ty.kind(elem), TyKind::Float(FloatTy::F64)) {
            let name = &local.name;
            let note = format!("write what its elements are: `{name}: f32[] = …`, or `u32[]`");
            return Err(self.refuse_with(
                "makes an array of `number`s, each an `f64`",
                span,
                |d| d.with_note(note),
            ));
        }
        let ty = self.ty(elem, "makes an array whose element", span)?;
        if xs.is_empty() {
            return Err(
                self.refuse_with("makes an array without elements", span, |d| {
                    d.with_note(RULES)
                }),
            );
        }
        let vals = self.values(xs.iter())?;
        let v = self.var(&local.name, ty, true, None);
        self.f.vars[v.0].len = Some(vals.len() as u32);
        let list = Expr::List(ty, vals.into_iter().map(|v| v.e).collect());
        self.emit(StmtKind::Let(v, Some(list)));
        self.f.slots.insert(l, Slot::Array(Array::Local(v)));
        Ok(())
    }

    /// `e` makes an array that is no variable's own.
    pub(super) fn array_made(&mut self, e: &hir::Expr) -> Reported {
        self.refuse_with("makes an array", e.span, |d| {
            d.with_note(match e.kind {
                H::ConstArray(_) => "write a table of numbers as a `const` of the module",
                _ => "give it a variable of its own, `const xs = [a, b]`, and use its elements: it is neither passed on nor returned there",
            })
        })
    }

    /// The function `uses` the array it made in a way that needs more than its elements.
    pub(super) fn own_array_used(
        &mut self,
        v: VarId,
        uses: &str,
        how: &str,
        span: Span,
    ) -> Reported {
        let does = format!(
            "{uses} `{}`, an array it makes,{how}",
            self.f.vars[v.0].name
        );
        self.refuse_with(&does, span, |d: Diagnostic| d.with_note(RULES))
    }

    /// The array it made goes to `d`, called `name`.
    pub(super) fn passes_array(&mut self, v: VarId, d: DefId, name: &str, span: Span) -> Reported {
        match self.called_std(d) {
            true => self.own_array_used(v, "uses", &format!(" with `{name}`"), span),
            false => self.own_array_used(v, "passes", &format!(" to `{name}`"), span),
        }
    }
}
