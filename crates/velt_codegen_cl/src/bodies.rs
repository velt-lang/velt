//! The lowered code of a program's functions while they are compiled: a caller that is done with
//! the program lets each function's go as soon as its machine code is there, so the one gives way
//! to the other instead of standing beside it.

use std::sync::{Mutex, PoisonError};

use cranelift_module::FuncId;
use velt_vir::vir;

/// The program a module is built from, and whether its functions' code may be freed on the way.
pub(crate) enum Program<'a> {
    Borrowed(&'a vir::Program),
    /// Its statics are freed once the module has them (not with kept code, which goes by them), and
    /// each function's code once it is
    /// compiled, by the worker that compiled it: what is left is what others read of the function
    /// ([`take_body`]).
    Freeing(&'a mut vir::Program),
}

impl<'a> Program<'a> {
    pub(crate) fn get(&self) -> &vir::Program {
        match self {
            Program::Borrowed(p) => p,
            Program::Freeing(p) => p,
        }
    }

    /// The program and, taken out of it, the functions whose code is freed on the way: those that
    /// `defined` says the module defines. The statics, defined with the declarations, are freed
    /// here unless something reads them yet (`statics`).
    pub(crate) fn split(
        self,
        defined: &[Option<FuncId>],
        statics: bool,
    ) -> (&'a vir::Program, Bodies) {
        let p = match self {
            Program::Borrowed(p) => return (p, Bodies(vec![])),
            Program::Freeing(p) => p,
        };
        let taken = p.funcs.iter_mut().zip(defined).filter(|(_, d)| d.is_some());
        let bodies = taken.map(|(f, _)| Mutex::new(Some(take_body(f)))).collect();
        if !statics {
            p.statics = vec![];
        }
        (p, Bodies(bodies))
    }

    pub(crate) fn reborrow(&mut self) -> Program<'_> {
        match self {
            Program::Borrowed(p) => Program::Borrowed(p),
            Program::Freeing(p) => Program::Freeing(p),
        }
    }
}

/// The functions of a [`Program::Freeing`] that are not compiled yet, by their index in the
/// module's work; empty for a borrowed program.
pub(crate) struct Bodies(Vec<Mutex<Option<vir::Function>>>);

impl Bodies {
    /// Function `i`, for the one that compiles it; `None` where the program keeps it.
    pub(crate) fn take(&self, i: usize) -> Option<vir::Function> {
        let slot = self.0.get(i)?;
        slot.lock().unwrap_or_else(PoisonError::into_inner).take()
    }

    /// Give back the body of function `i`, which has to be compiled again.
    pub(crate) fn put_back(&self, i: usize, body: Option<vir::Function>) {
        if let Some(slot) = self.0.get(i) {
            *slot.lock().unwrap_or_else(PoisonError::into_inner) = body;
        }
    }
}

/// Take `func` out of its program, leaving what the compilation of other functions and the
/// object's debug information read of it: its symbol, signature, attributes and parameters.
fn take_body(func: &mut vir::Function) -> vir::Function {
    let params = func.params.len().min(func.locals.len());
    let left = vir::Function {
        symbol: func.symbol.clone(),
        params: func.params.clone(),
        locals: func.locals[..params].to_vec(),
        blocks: vec![],
        locs: vec![],
        param_attrs: func.param_attrs.clone(),
        inline_calls: vec![],
        c_abi: func.c_abi.clone(),
        ..*func
    };
    std::mem::replace(func, left)
}
