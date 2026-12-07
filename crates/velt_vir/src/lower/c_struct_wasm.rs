//! A C struct holding a pointer, a `usize` or an `isize`, by value on wasm32 (c_struct_call.rs):
//! Velt holds those 8 bytes wide there (vir.rs: pointer slots are 64-bit on every target), and C
//! 4, so the struct's aggregate isn't C's layout. Such a struct crosses as its twin, an aggregate
//! of C's layout (a pointer and a `usize` as a `u32`, an `isize` as an `i32`, a nested struct as
//! its own twin), copied field by field: narrowed on the way to C, widened on the way back. A
//! pointer has 32 bits there, so narrowing it loses nothing; a `usize` or `isize` keeps its low
//! 32 bits, as a `size_t` or `ssize_t` argument does (c_call.rs).

use velt_sema::hir::{self, IntTy, TyId, TyKind};

use super::FnLower;
use crate::vir::{AggId, Operand, Place, Proj, Rvalue, Ty};

impl FnLower<'_, '_> {
    /// The aggregate C lays C struct `t` out as on wasm32, where it isn't Velt's: `None` when `t`
    /// holds no pointer, `usize` or `isize`.
    pub(super) fn wasm_twin(&mut self, t: TyId) -> Option<AggId> {
        if !self.cx.holds_word(t) {
            return None;
        }
        if let Some(&a) = self.cx.lay.c_twins.get(&t) {
            return Some(a);
        }
        let tys: Vec<Ty> = (self.c_fields(t).into_iter())
            .map(|f| match self.word(f) {
                Some((narrow, _)) => narrow,
                None => match self.wasm_twin(f) {
                    Some(a) => Ty::Agg(a),
                    None => self.cx.ty(f),
                },
            })
            .collect();
        let name = format!("{} as C lays it out", self.cx.type_name(t));
        let a = self.cx.new_agg(name, &tys);
        self.cx.lay.c_twins.insert(t, a);
        Some(a)
    }

    /// Copies C struct `t` at `from` into `to`: Velt's value into its twin (`narrow`), or the twin
    /// back into Velt's value.
    pub(super) fn twin_copy(&mut self, from: &Place, to: &Place, t: TyId, narrow: bool) {
        for (k, f) in self.c_fields(t).into_iter().enumerate() {
            let field = |p: &Place| super::operand::proj(p, Proj::Field(k as u32));
            let (src, dst) = (field(from), field(to));
            match self.word(f) {
                Some((small, wide)) => {
                    // A pointer converts only to and from the 64-bit integer.
                    let steps = match (narrow, wide == Ty::Ptr) {
                        (true, true) => vec![Ty::U64, small],
                        (true, false) => vec![small],
                        (false, true) => vec![Ty::U64, Ty::Ptr],
                        (false, false) => vec![wide],
                    };
                    let mut v = Operand::Copy(src);
                    for &t in &steps[..steps.len() - 1] {
                        v = self.rvalue_temp(t, Rvalue::Cast(v, t));
                    }
                    self.assign(dst, Rvalue::Cast(v, steps[steps.len() - 1]));
                }
                None if self.cx.holds_word(f) => self.twin_copy(&src, &dst, f, narrow),
                None => self.assign(dst, Rvalue::Use(Operand::Copy(src))),
            }
        }
    }

    /// The field types of C struct `t`, in order: the fields of its aggregate.
    fn c_fields(&mut self, t: TyId) -> Vec<TyId> {
        match self.kind(t) {
            TyKind::Adt(d, _) => match self.cx.hir.def(d) {
                hir::Def::Adt(a) => a.fields.iter().map(|f| f.ty).collect(),
                _ => super::ice("a C struct that isn't an ADT"),
            },
            _ => super::ice("a C struct that isn't an ADT"),
        }
    }

    /// A field of type `f` that is a word: its type in C's layout and in Velt's.
    fn word(&mut self, f: TyId) -> Option<(Ty, Ty)> {
        match self.kind(f) {
            TyKind::Ptr(_) | TyKind::Option(..) => Some((Ty::U32, Ty::Ptr)),
            TyKind::Int(IntTy::USize) => Some((Ty::U32, Ty::U64)),
            TyKind::Int(IntTy::ISize) => Some((Ty::I32, Ty::I64)),
            _ => None,
        }
    }
}
