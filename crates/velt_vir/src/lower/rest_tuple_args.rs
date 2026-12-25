//! A call `f(x, ...args)` of a function value `f: (x: X, ...args: A) => R` in a generic body,
//! with `args: A` (#943). Sema passes `args` as one argument of type `A` (hir_encodings.md
//! "Spreads and conversions in generic bodies"). At an instantiation where `A` is an array it is
//! the function's rest array, passed as it is. Where `A` is a tuple the function type has the
//! tuple's elements as fixed parameters (`fn_rest_tuple.rs`), so each element is passed as such a
//! parameter is: a Copy value by value, any other by pointer, borrowed from the tuple.

use velt_sema::hir::{self, TyId, TyKind};

use super::FnLower;
use crate::vir::{Operand, Ty};

impl FnLower<'_, '_> {
    /// Is the last of `args`, the arguments of a call of function value `f`, the value of `f`'s
    /// generic rest parameter, and a tuple here?
    pub(super) fn rest_tuple_arg(&mut self, f: &hir::Expr, args: &[hir::Expr]) -> bool {
        let TyKind::FnPtr {
            params, rest: true, ..
        } = self.cx.raw_kind(f.ty)
        else {
            return false;
        };
        let (Some(&p), Some(a)) = (params.last(), args.last()) else {
            return false;
        };
        let generic = matches!(self.cx.raw_kind(p), TyKind::Param(_));
        if !generic || params.len() != args.len() || a.ty != p {
            return false;
        }
        let t = self.sub(p);
        matches!(self.cx.kind(t), TyKind::Tuple(_))
    }

    /// The elements of the borrowed tuple `v` of (generic) type `ty`, as arguments.
    pub(super) fn push_rest_tuple(
        &mut self,
        v: Operand,
        ty: TyId,
        argv: &mut Vec<Operand>,
        params: &mut Vec<Ty>,
    ) {
        let t = self.sub(ty);
        let TyKind::Tuple(ts) = self.cx.kind(t) else {
            super::ice("a rest tuple of another type");
        };
        let vt = self.cx.ty(t);
        if vt == Ty::Unit {
            return;
        }
        let at = self.operand_place(v, vt);
        for (i, et) in ts.into_iter().enumerate() {
            let evt = self.cx.ty(et);
            // A `void` element is passed as nothing and has no field.
            if evt == Ty::Unit {
                continue;
            }
            let from = self.field_place(&at, t, i as u32);
            match evt {
                Ty::Agg(_) => {
                    argv.push(self.operand_addr(Operand::Copy(from), evt));
                    params.push(Ty::Ptr);
                }
                _ => {
                    argv.push(Operand::Copy(from));
                    params.push(evt);
                }
            }
        }
    }
}
