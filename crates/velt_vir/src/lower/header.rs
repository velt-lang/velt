//! What the code of a function looks like from outside, its parameters and its result, without
//! lowering its body: how a program declares a function an object defines (entries.rs).
//!
//! It says the same as lowering the function does (abi.rs `declare_locals`): a compiler with debug
//! assertions compares the two for each function it lowers ([`Cx::same_header`]).

use velt_sema::hir::Def;

use super::srcloc::ARG_LOC;
use super::{ice, Cx, Work};
use crate::vir::{Function, Ty};

/// The parameters and the result of a function's code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::lower) struct Header {
    pub params: Vec<Ty>,
    pub ret: Ty,
}

impl Cx<'_> {
    /// The header of the function `work` asks for. `None` for one whose parameters depend on more
    /// than its signature: an instance of a generic function, one made for its call sites, an async
    /// function or a generator, and a closure that takes a rest parameter apart.
    pub(in crate::lower) fn header(&mut self, work: &Work) -> Option<Header> {
        let (def, sites) = match work {
            Work::Fn(def, targs) if targs.is_empty() => (*def, false),
            Work::Tracked(def, targs, at) if targs.is_empty() && *at == ARG_LOC => (*def, true),
            _ => return None,
        };
        let hir = self.hir;
        let Def::Fn(f) = hir.def(def) else {
            return None;
        };
        if f.generics != 0 || f.is_async || f.is_generator || self.rest_closure(def) {
            return None;
        }
        let by_ref = self.by_ref_param(def, &[]);
        let mut params = vec![];
        if !f.captures.is_empty() {
            params.push(Ty::Ptr);
        }
        for p in &f.params {
            if f.captures.iter().any(|c| c.inner == p.local) {
                continue;
            }
            let ty = self.subst(p.ty, &[]);
            let reg = match by_ref {
                true => None,
                false => self.reg_param(def, ty, p.mode),
            };
            match (reg, self.ty(ty)) {
                (Some(reg), _) => params.extend(reg.tys()),
                (None, Ty::Unit) => {}
                (None, Ty::Agg(_)) => params.push(Ty::Ptr),
                (None, _) if by_ref => params.push(Ty::Ptr),
                (None, t) => params.push(t),
            }
        }
        if sites {
            params.push(Ty::Ptr);
        }
        let ret = self.subst(f.ret, &[]);
        let throws = self.fn_throws(def, &[]);
        let abi = self.ret_abi(ret, throws);
        if abi.out.is_some() {
            params.push(Ty::Ptr);
        }
        Some(Header {
            params,
            ret: abi.ret,
        })
    }

    /// Stops the compiler where the header of `work` isn't that of `f`, its lowered function.
    pub(in crate::lower) fn same_header(&mut self, work: &Work, f: &Function) {
        // The questions are this check's, not the function's.
        let _pause = super::record::pause();
        let Some(h) = self.header(work) else {
            return;
        };
        if (&h.params, h.ret) != (&f.params, f.ret) {
            ice(format_args!(
                "the header of `{}` is ({:?}) -> {:?}, its code's ({:?}) -> {:?}",
                f.symbol, h.params, h.ret, f.params, f.ret
            ));
        }
    }
}
