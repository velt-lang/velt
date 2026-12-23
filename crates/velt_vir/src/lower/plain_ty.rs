//! The VIR types of the types that need no lookup: most of what `Cx::ty` is asked for, read
//! from the type table in place, without a copy of the kind.

use velt_sema::hir::{FloatTy, IntTy, TyKind};

use crate::vir::{Ty, STR_AGG};

/// The VIR type of a type of kind `k`, when the kind alone says it.
pub(super) fn plain_ty(k: &TyKind) -> Option<Ty> {
    Some(match k {
        TyKind::Int(i) => int_ty(*i),
        TyKind::Float(FloatTy::F32) => Ty::F32,
        TyKind::Float(FloatTy::F64) => Ty::F64,
        // A storage float is its bit pattern (#2049, `half.rs`).
        TyKind::Float(FloatTy::F16 | FloatTy::BF16) => Ty::U16,
        TyKind::Bool => Ty::Bool,
        TyKind::Str => Ty::Agg(STR_AGG),
        // The address of a symbol record (rt_abi.md "Symbols"), never null.
        TyKind::Symbol => Ty::Ptr,
        // A C pointer (#3094), never `NULL`: `Ptr<T> | null` is the same word, 0 for `null`.
        TyKind::Ptr(_) => Ty::Ptr,
        TyKind::Simd(_) => Ty::V128,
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
