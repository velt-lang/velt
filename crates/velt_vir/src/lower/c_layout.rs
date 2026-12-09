//! A C struct's aggregate is C's layout (#3094 "the layout guarantee"): velt/ffi's `Ptr.read` and
//! `Ptr.write` move its bytes to and from C memory (ptr_memory.rs). Fields in declaration
//! order at natural alignment, as `new_agg` lays out every aggregate, is C's rule on the 64-bit
//! targets; this checks it independently, from the C types of the fields, and that no field is
//! boxed or counted (a pointer to Velt's heap where C has the value). On wasm32, where C's
//! pointers, `size_t` and `ssize_t` are 4 bytes, sema refuses `Ptr.read` and `Ptr.write` of a
//! struct holding one (`c_memory.rs`), and by value it crosses as a twin in C's layout
//! (c_struct_wasm.rs).

use velt_sema::hir::{self, FloatTy, IntTy, TyId, TyKind};

use super::{ice, Cx};
use crate::vir::{AggId, Ty};

impl Cx<'_> {
    /// Checks that `agg`, the aggregate of C struct `t`, is C's layout: an `ICE:` otherwise.
    pub(super) fn assert_c_layout(&self, t: TyId, agg: AggId) {
        let fields = self.c_struct_fields(t);
        let l = &self.aggs[agg.0 as usize];
        let (size, align, offsets) = self.c_layout(t);
        let at: Vec<u32> = l.fields.iter().map(|&(_, off)| off).collect();
        let held = fields
            .iter()
            .zip(&l.fields)
            .all(|(&f, &(vt, _))| self.c_held(f, vt));
        if (l.size, l.align) != (size, align) || at != offsets || !held {
            ice(format_args!(
                "C struct `{}` isn't C's layout: {:?}, where C has size {size}, align {align}, offsets {offsets:?}",
                self.type_name(t),
                l
            ));
        }
    }

    /// The field types of C struct `t`.
    fn c_struct_fields(&self, t: TyId) -> Vec<TyId> {
        match self.kind(t) {
            TyKind::Adt(d, _) => match self.hir.def(d) {
                hir::Def::Adt(a) if a.c_struct => a.fields.iter().map(|f| f.ty).collect(),
                _ => ice("C layout of a type that isn't a C struct"),
            },
            _ => ice("C layout of a type that isn't a C struct"),
        }
    }

    /// C's size, alignment and field offsets of C struct `t` on a 64-bit target.
    fn c_layout(&self, t: TyId) -> (u32, u32, Vec<u32>) {
        let (mut off, mut align, mut offsets) = (0u32, 1u32, vec![]);
        for f in self.c_struct_fields(t) {
            let (s, a) = self.c_size_align(f);
            off = off.next_multiple_of(a);
            offsets.push(off);
            off += s;
            align = align.max(a);
        }
        (off.next_multiple_of(align), align, offsets)
    }

    /// C's size and alignment of field type `t` on a 64-bit target.
    fn c_size_align(&self, t: TyId) -> (u32, u32) {
        let n = match self.kind(t) {
            TyKind::Bool | TyKind::Int(IntTy::I8 | IntTy::U8) => 1,
            TyKind::Int(IntTy::I16 | IntTy::U16) => 2,
            TyKind::Int(IntTy::I32 | IntTy::U32) | TyKind::Float(FloatTy::F32) => 4,
            TyKind::Int(_) | TyKind::Float(FloatTy::F64) | TyKind::Ptr(_) | TyKind::Option(..) => 8,
            TyKind::Adt(..) if self.c_struct(t) => {
                let (size, align, _) = self.c_layout(t);
                return (size, align);
            }
            k => ice(format_args!("C struct field of type {k:?}")),
        };
        (n, n)
    }

    /// Is a field of type `t` held as C holds it in VIR type `vt`: a scalar of its own width, a
    /// pointer as the word (`Ptr<T> | null` too, the null niche), a C struct as its aggregate?
    fn c_held(&self, t: TyId, vt: Ty) -> bool {
        match (self.kind(t), vt) {
            (TyKind::Ptr(_), Ty::Ptr) => true,
            (TyKind::Option(inner, _), Ty::Ptr) => matches!(self.kind(inner), TyKind::Ptr(_)),
            (TyKind::Adt(..), Ty::Agg(_)) => self.c_struct(t),
            (TyKind::Bool | TyKind::Int(_) | TyKind::Float(_), v) => v.is_scalar() && v != Ty::Ptr,
            _ => false,
        }
    }
}

/// The alignment an `Out` object gives the value it holds: a heap block's, 8.
const OUT_ALIGN: u32 = 8;

/// Why an `Out<S>` of C struct `name`, aligned to `align`, can't be passed to C, if it can't: its
/// value is held in the `Out` object, which gives it [`OUT_ALIGN`] bytes, and C may assume more
/// at the address it gets. No C struct is aligned above 8 now (its fields are C's scalars and C
/// structs; `@align` doesn't apply to a `declare c struct`): the rule is for when one can be.
fn out_alignment_refusal(name: &str, align: u32) -> Option<String> {
    (align > OUT_ALIGN).then(|| {
        format!("an `Out<{name}>` can't be passed to C: `{name}` is aligned to {align} bytes, and an `Out` holds its value aligned to {OUT_ALIGN}")
    })
}

impl Cx<'_> {
    /// Reports an `Out` of type `out` passed to C at `at` whose C struct is aligned above what
    /// the `Out` object gives it (`out_alignment_refusal`).
    pub(super) fn check_out_alignment(&mut self, out: TyId, at: velt_common::Span) {
        let TyKind::Adt(_, args) = self.kind(out) else {
            return;
        };
        let Some(&value) = args.first() else { return };
        if !self.c_struct(value) {
            return;
        }
        let (_, align, _) = self.c_layout(value);
        if let Some(message) = out_alignment_refusal(&self.type_name(value), align) {
            if !(self.c_clashes.iter()).any(|d| d.message == message) {
                self.c_clashes
                    .push(velt_common::Diagnostic::error(message, at));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A C struct aligned above 8 can't be written today, so the rule is tested on its alignment:
    /// 16 is refused, naming the struct; 8 and below pass.
    #[test]
    fn an_out_of_a_struct_aligned_above_8_is_refused() {
        let m = out_alignment_refusal("wide", 16).expect("refused");
        assert!(
            m.contains("`Out<wide>`") && m.contains("aligned to 16 bytes"),
            "{m}"
        );
        assert_eq!(out_alignment_refusal("point", 8), None);
        assert_eq!(out_alignment_refusal("byte", 1), None);
    }
}
