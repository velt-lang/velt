//! An `any` in an array literal that has the type of its other elements (`["a", x]` is a
//! `string[]`, an `any[]` in TypeScript): the `any` is converted, and when it holds another kind
//! of value the `TypeError` says where the type comes from and what to write instead.

use crate::body::FnCx;
use crate::hir::{self, ExprKind as H, Intrinsic, Lit, TyId};

const WHY: &str = "an array literal has the type of its other elements (write `const xs: any[] = [...]` for one that holds any value)";

impl FnCx<'_, '_> {
    /// The element `h` of an array literal as the type `elem` of its elements.
    pub(super) fn elem_from_any(&mut self, h: hir::Expr, elem: TyId) -> hir::Expr {
        let any = self.is_any(h.ty) && !self.is_any(elem);
        let mut h = self.coerce(h, elem);
        if any {
            self.name_failure(&mut h);
        }
        h
    }

    /// Puts [`WHY`] before the message of each conversion that `h`, made by `coerce`, ends in: an
    /// `AnyTo`, or the tests of a union's members (`dynamic_to_members`).
    fn name_failure(&mut self, h: &mut hir::Expr) {
        let span = h.span;
        match &mut h.kind {
            H::Call {
                callee: hir::Callee::Intrinsic(op),
                args,
                ..
            } => match (op, args.as_mut_slice()) {
                (Intrinsic::AnyTo, [_]) => args.push(self.str_lit(WHY, span)),
                (Intrinsic::Panic, [msg]) => {
                    if let H::Lit(Lit::Str(s)) = &mut msg.kind {
                        if let Some(failed) = hir::failed_conversion(s) {
                            *s = format!("TypeError: {WHY}: {failed}");
                        }
                    }
                }
                _ => {}
            },
            H::Block(b) => {
                if let Some(v) = &mut b.value {
                    self.name_failure(v);
                }
            }
            H::If { then, els, .. } => {
                self.name_failure(then);
                self.name_failure(els);
            }
            H::WrapSome(x) => self.name_failure(x),
            H::Variant { args, .. } => args.iter_mut().for_each(|a| self.name_failure(a)),
            _ => {}
        }
    }
}
