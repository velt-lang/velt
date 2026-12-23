//! The VIR types of the HIR types with nothing in them: numbers, `boolean`, `string`, `void` and
//! literals. They are most of what lowering asks the type of (`Cx::ty`), and are told from the
//! kind in place, without a copy of it.

use velt_sema::hir::{FloatTy, IntTy, TyKind};

use crate::vir::{Ty, STR_AGG};

/// The VIR type of `k`, `None` when it isn't one of these.
#[inline]
pub(super) fn scalar_ty(k: &TyKind) -> Option<Ty> {
    Some(match k {
        TyKind::Int(i) => int_ty(*i),
        TyKind::Float(FloatTy::F32) => Ty::F32,
        TyKind::Float(FloatTy::F64) => Ty::F64,
        // A storage float is its bit pattern (#2049, `half.rs`).
        TyKind::Float(FloatTy::F16 | FloatTy::BF16) => Ty::U16,
        TyKind::Bool => Ty::Bool,
        TyKind::Str => Ty::Agg(STR_AGG),
        // Literal types are zero-sized: the type is the value.
        TyKind::Unit | TyKind::Never | TyKind::Literal(_) => Ty::Unit,
        _ => return None,
    })
}

pub(super) fn int_ty(i: IntTy) -> Ty {
    match i {
        IntTy::I8 => Ty::I8,
        IntTy::I16 => Ty::I16,
        IntTy::I32 => Ty::I32,
        IntTy::I64 | IntTy::ISize => Ty::I64,
        IntTy::U8 => Ty::U8,
        IntTy::U16 => Ty::U16,
        IntTy::U32 => Ty::U32,
        IntTy::U64 | IntTy::USize => Ty::U64,
    }
}
