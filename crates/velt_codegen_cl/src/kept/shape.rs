//! How a function is called, as kept code remembers it of its callees: a caller compiled for
//! another signature would leave the stack or the registers wrong.

use std::hash::{Hash, Hasher};

use rustc_hash::FxHasher;
use velt_vir::vir::{Function, Program, Ty};

use super::{Code, Extent};

/// A number for `f`'s parameters and result, the same in every program where they are laid out
/// the same, and never 0. Of one compiler: another may number them otherwise. All a caller's code
/// depends on is in it, so a function without blocks keeps the name of its out-pointer.
pub fn call_shape(program: &Program, f: &Function) -> u32 {
    let mut h = FxHasher::default();
    for &ty in f.params.iter().chain([&f.ret]) {
        hash_ty(program, ty, &mut h);
    }
    if let Some(abi) = &f.c_abi {
        format!("{abi:?}").hash(&mut h);
    }
    has_out_pointer(f).hash(&mut h);
    let h = h.finish();
    ((h >> 32) as u32 ^ h as u32).max(1)
}

/// Whether `f`'s last parameter is its out-pointer, which lowering names `ret.out` and `f` writes
/// before it reads it (vir.rs invariant 2): a caller may lend it a slot something else used
/// (`function/slots`).
pub(crate) fn has_out_pointer(f: &Function) -> bool {
    let last = f.params.len().wrapping_sub(1);
    f.ret == Ty::Unit
        && f.params.last() == Some(&Ty::Ptr)
        && f.locals.get(last).and_then(|l| l.name.as_deref()) == Some("ret.out")
}

fn hash_ty(program: &Program, ty: Ty, h: &mut FxHasher) {
    let layout = match ty {
        Ty::Agg(id) => program.aggs.get(id.0 as usize),
        _ => None,
    };
    let Some(layout) = layout else {
        return ty.hash(h);
    };
    (layout.size, layout.align, layout.fields.len()).hash(h);
    for &(ty, at) in &layout.fields {
        at.hash(h);
        hash_ty(program, ty, h);
    }
}

impl Code {
    /// Whether this can be `func` in `program`: called the same way, and compiled for the CPU
    /// `func` is for. A reader asks before it leaves out the function's VIR; it also compares
    /// [`Code::callees`] with the program's functions, and looks that the program describes every
    /// type its variables name (`CodeLines::types`).
    pub fn fits(&self, program: &Program, func: &Function) -> Result<(), String> {
        if self.shape != call_shape(program, func) {
            return Err("compiled with another signature".into());
        }
        if self.baseline != func.baseline {
            return Err(match self.baseline {
                true => "compiled as start-up code",
                false => "not compiled as start-up code",
            }
            .into());
        }
        Ok(())
    }

    /// Whether its lines are right for a definition at `extent` ([`super::KeptCode::extent`]). One
    /// that doesn't move holds only where it was made; whether all it was made from is where it
    /// was too, the reader knows.
    pub fn is_in_place(&self, extent: Option<Extent>) -> bool {
        match extent {
            Some(e) => self.moves || e.start.line == self.line,
            None => !self.moves,
        }
    }

    /// The functions of the program it calls or takes the address of: symbol and [`call_shape`].
    pub fn callees(&self) -> impl Iterator<Item = (&str, u32)> {
        let names = self.symbols.iter().map(String::as_str);
        names
            .zip(self.shapes.iter().copied())
            .filter(|&(_, s)| s != 0)
    }
}
