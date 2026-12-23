//! What several intrinsics' lowerings share: texts built in a string builder, comparison
//! operands, the dynamic `undefined`.

use velt_sema::hir::{self, TyId};

use super::FnLower;
use crate::vir::{Operand, Place, Ty, STR_AGG};

impl FnLower<'_, '_> {
    /// Evaluate two operands to places (the first held if the second may change it).
    /// `Intrinsic::ErrorText` or `Intrinsic::Inspect` of `a`: what `push` appends for it to a
    /// new builder, as an owned string (of type `ty`).
    pub(super) fn text_of(
        &mut self,
        a: &hir::Expr,
        ty: TyId,
        push: fn(&mut Self, &Operand, &Place, TyId),
    ) -> Operand {
        let t = self.sub(a.ty);
        let v = match self.formatted_input(a) {
            Some(copy) => copy,
            None => self.expr(a),
        };
        let p = self.place_of(v, t);
        let (_, buf) = self.new_strbuf(0);
        push(self, &buf, &p, t);
        self.finish_text(buf, ty)
    }

    /// The string (of type `ty`) the builder `buf` holds; the builder is consumed. The scope
    /// owns it, as it owns `stringify`'s: whoever keeps the string takes it from there, and a
    /// user that only reads it (or copies it) leaves it to be dropped.
    pub(super) fn finish_text(&mut self, buf: Operand, ty: TyId) -> Operand {
        let text = self.temp(Ty::Agg(STR_AGG));
        let tp = self.addr(Place::local(text));
        self.strbuf_finish_at(buf, tp);
        self.own_temp(text, ty);
        Operand::Copy(Place::local(text))
    }

    /// The operands of a comparison (`===`, `includes`, a key's, `Object.is`) as places, `a`
    /// held against `b` (`expr_held_compared`: an object held keeps its identity).
    pub(super) fn two_places(&mut self, a: &hir::Expr, b: &hir::Expr) -> (Place, Place) {
        let (ta, tb) = (self.sub(a.ty), self.sub(b.ty));
        let later = self.later_of(b);
        let va = self.expr_held_compared(a, later);
        let vb = self.expr(b);
        (self.place_of(va, ta), self.place_of(vb, tb))
    }

    /// The dynamic `undefined` as a value of the `any` type `t`: a `boolean | undefined`
    /// holding nothing, boxed by implementation `any` (as sema boxes `undefined`).
    pub(super) fn dynamic_undefined(&mut self, any: u32, t: TyId) -> Operand {
        let b = self.cx.intern(hir::TyKind::Bool);
        let opt = self
            .cx
            .intern(hir::TyKind::Option(b, hir::Nothing::Undefined));
        let e = hir::Expr {
            kind: hir::ExprKind::Lit(hir::Lit::Null),
            ty: opt,
            span: velt_common::Span::default(),
        };
        self.make_dyn(&e, any, t)
    }

    /// [`dynamic_undefined`](Self::dynamic_undefined) for a caller that moves it into a place
    /// of its own, usually on one path of a branch: the scope around must not drop it, as it
    /// would on every path (where the temporary was never written) and again through that place.
    pub(super) fn dynamic_undefined_moved(&mut self, any: u32, t: TyId) -> Operand {
        let u = self.dynamic_undefined(any, t);
        self.take_owned(u)
    }
}
