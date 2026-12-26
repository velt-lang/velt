//! Functions of std that an object the build links defines ([`KeptVersion::linked`]). In the
//! lowering and the optimizer such a function is a kept one, with a stand-in that names what its code
//! calls; before code generation it becomes a declaration ([`declare_linked`]), and what the object
//! calls in the program is given out to it.

use rustc_hash::FxHashSet;

use crate::lower::header::Header;
use crate::lower::{Cx, Work};
use crate::notes::FnNotes;
use crate::vir::{FuncId, Function, Linkage, Program};

/// Does the program `cx` call the function of `work` as the object defines it, whose symbol and
/// signature are `head`? What differs, if not.
pub(super) fn callable(cx: &mut Cx, work: &Work, head: &Function) -> Result<(), String> {
    let Some(Header { params, ret }) = cx.header(work) else {
        return Err("a function of its own kind".into());
    };
    if (&params, ret) != (&head.params, head.ret) {
        return Err("another signature".into());
    }
    if head.linkage != Linkage::Internal || head.is_poll {
        return Err("a function that something else finds by its symbol".into());
    }
    Ok(())
}

/// Makes the stand-ins of the functions `linked`, by their symbols, declarations of the object's
/// functions, and gives the functions they call that the program defines out to the object. `Err`:
/// one of them has code.
pub fn declare_linked(program: &mut Program, linked: &[String]) -> Result<(), String> {
    let linked: FxHashSet<&str> = linked.iter().map(String::as_str).collect();
    let is_linked = |f: &Function| linked.contains(f.symbol.as_str());
    let mut called: Vec<FuncId> = vec![];
    for f in program.funcs.iter().filter(|f| is_linked(f)) {
        if !is_stand_in(f) {
            return Err(format!("`{}` is the object's and has code", f.symbol));
        }
        called.extend(FnNotes::of(f).functions());
    }
    for f in called {
        let f = &mut program.funcs[f.0 as usize];
        if f.linkage == Linkage::Internal && !linked.contains(f.symbol.as_str()) {
            f.linkage = Linkage::Export;
        }
    }
    for f in &mut program.funcs {
        if !linked.contains(f.symbol.as_str()) {
            continue;
        }
        let (symbol, params) = (std::mem::take(&mut f.symbol), std::mem::take(&mut f.params));
        let mut declared = Function::new(symbol, params, f.ret, Linkage::Import);
        (declared.cold, declared.rare) = (f.cold, f.rare);
        *f = declared;
    }
    Ok(())
}

/// Is `f` one block that names things and is never run (`versions::stand_in`)?
fn is_stand_in(f: &Function) -> bool {
    matches!(f.blocks.as_slice(), [b] if matches!(b.term, crate::vir::Terminator::Unreachable))
}
