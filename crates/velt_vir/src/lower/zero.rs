//! All-zero values: the "nothing to drop" state of every type. A narrow one is an aggregate of
//! its scalars, which the backends keep in registers; one of more than [`MOST_SCALARS`] is a
//! block of memory filled at once. Nested object types double their scalars at each step
//! (`type L1 = { l: L0; r: L0 }`), so a zero spelled scalar by scalar made a build of 20 of
//! them never end (#5657).

use super::operand::proj;
use super::{cint, unit, Cx, FnLower};
use crate::vir::{AggId, BinOp, Const, Operand, Place, Proj, Rvalue, Ty};

/// The most scalars a zero value is spelled with.
const MOST_SCALARS: u32 = 64;

/// The most bytes [`FnLower::zero_slot`] writes word by word.
const MOST_WORD_BYTES: u32 = 8 * MOST_SCALARS;

impl Cx<'_> {
    /// The scalars in `t`, those of its aggregates included; stays at `u32::MAX` past it. One
    /// walk per aggregate, however often a type is named.
    fn scalars(&mut self, t: Ty) -> u32 {
        let Ty::Agg(a) = t else {
            return 1;
        };
        if let Some(&n) = self.lay.scalars.get(&a) {
            return n;
        }
        let n =
            (self.field_tys(a).into_iter()).fold(0u32, |n, f| n.saturating_add(self.scalars(f)));
        self.lay.scalars.insert(a, n);
        n
    }

    /// Is `t`, or does it hold, an aggregate whose layout doesn't list all its fields (a
    /// union's)?
    fn untold(&mut self, t: Ty) -> bool {
        let Ty::Agg(a) = t else {
            return false;
        };
        if let Some(&u) = self.lay.untold.get(&a) {
            return u;
        }
        let l = &self.aggs[a.0 as usize];
        let sizes = (l.fields.iter()).map(|(f, at)| at + self.size_align(*f).0);
        let end = sizes.max().unwrap_or(0);
        let u = end.next_multiple_of(l.align.max(1)) < l.size
            || self.field_tys(a).into_iter().any(|f| self.untold(f));
        self.lay.untold.insert(a, u);
        u
    }

    fn field_tys(&self, a: AggId) -> Vec<Ty> {
        (self.aggs[a.0 as usize].fields.iter())
            .map(|f| f.0)
            .collect()
    }
}

impl FnLower<'_, '_> {
    /// The uninitialized (or moved-from) place `p` of VIR type `t` set to zero, every byte of
    /// it: a union's layout lists its tag only, so [`zero_value`](Self::zero_value) leaves the
    /// payload of its first member, which a drop reads, unset.
    pub(super) fn zero_slot(&mut self, p: &Place, t: Ty) {
        let (size, align) = self.cx.size_align(t);
        if self.cx.scalars(t) > MOST_SCALARS || size > MOST_WORD_BYTES {
            return self.zero_bytes(p, size);
        }
        if !self.cx.untold(t) {
            let zero = self.zero_value(t);
            return self.assign(p.clone(), Rvalue::Use(zero));
        }
        let word = if align >= 8 { Ty::U64 } else { Ty::U32 };
        let step = if align >= 8 { 8 } else { 4 };
        let base = self.addr(p.clone());
        for at in (0..size).step_by(step) {
            let at = cint(i128::from(at), Ty::I64);
            let w = self.rvalue_temp(Ty::Ptr, Rvalue::Binary(BinOp::PtrAdd, base.clone(), at));
            let w = self.operand_place(w, Ty::Ptr);
            self.assign(proj(&w, Proj::Deref(word)), Rvalue::Use(cint(0, word)));
        }
    }

    /// The `size` bytes of `p` set to zero at once.
    fn zero_bytes(&mut self, p: &Place, size: u32) {
        let at = self.addr(p.clone());
        self.mem_set(at, cint(0, Ty::U8), cint(i128::from(size), Ty::U64));
    }

    /// An all-zero value of any VIR type (a valid "nothing to drop" state for every type).
    pub(super) fn zero_value(&mut self, t: Ty) -> Operand {
        match t {
            Ty::Agg(_) if self.cx.scalars(t) > MOST_SCALARS => {
                let p = Place::local(self.temp(t));
                let (size, _) = self.cx.size_align(t);
                self.zero_bytes(&p, size);
                Operand::Copy(p)
            }
            Ty::Agg(a) => {
                let fields = self.cx.field_tys(a);
                let ops = fields.into_iter().map(|f| self.zero_value(f)).collect();
                self.rvalue_temp(t, Rvalue::Aggregate(a, ops))
            }
            Ty::F32 | Ty::F64 => Operand::Const(Const::Float(0.0), t),
            Ty::Bool => Operand::Const(Const::Bool(false), t),
            Ty::Unit => unit(),
            t => cint(0, t),
        }
    }
}
