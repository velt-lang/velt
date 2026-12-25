//! The entries of std's prebuilt object (velt_common `std_hooks/prebuilt.rs` "Entries").

use rustc_hash::FxHashMap;
use velt_common::hook_sig::{Sig, T};
use velt_common::std_hooks::{prebuilt, HOOKS};
use velt_sema::hir::{DefId, FnDef};

use super::{Cx, Work};
use crate::vir::{
    Callee, Const, ExternFn, ExternId, FuncId, Function, Linkage, Operand, Rvalue, StaticData, Stmt,
    Terminator, Ty,
};

/// What the symbol of an entry starts with, before the function's own.
pub const PREFIX: &str = "velt_obj_";

impl Cx<'_> {
    /// Queues every function that can be an entry (`LowerOptions::entries`).
    pub(super) fn seed_entries(&mut self) {
        let entries: Vec<DefId> = (0..self.hir.all_defs(super::record::between()).len() as u32)
            .map(DefId)
            .filter(|&d| self.hir.is_object_entry(d))
            .collect();
        for d in entries {
            self.func(Work::Fn(d, vec![]));
            if self.tracks_caller(d) {
                self.func(Work::Tracked(d, vec![], super::srcloc::ARG_LOC));
            }
        }
    }

    /// The declaration of entry `f`, which std's prebuilt object defines: of the instance its
    /// callers pass their call site (`sites`) or the plain one.
    pub(super) fn declare_entry(&mut self, def: DefId, f: &FnDef, sites: bool) -> Function {
        let mut params: Vec<Ty> = (f.params.iter())
            .map(|p| match self.ty(p.ty) {
                Ty::Agg(_) => Ty::Ptr,
                t => t,
            })
            .collect();
        if sites {
            params.push(Ty::Ptr);
        }
        let abi = self.ret_abi(f.ret, None);
        if abi.out.is_some() {
            params.push(Ty::Ptr);
        }
        let own = crate::mangle::mangle(&f.name);
        let site = if sites { "_LA" } else { "" };
        let symbol = match self.hir.is_hook_entry(def) {
            true => match HOOKS.iter().find(|h| h.qualified() == f.name) {
                Some(h) => prebuilt::symbol(h),
                None => super::ice(format_args!("`{}` is no hook", f.name)),
            },
            false => format!("{PREFIX}{own}{site}"),
        };
        Function::new(
            symbol,
            params,
            abi.ret,
            Linkage::Import,
        )
    }
}

/// The prebuilt hooks among the declarations of `funcs` ([`Cx::declare_entry`], in a program checked
/// by units) made externs, as a program that has only their declarations calls them: the optimizer
/// and the link find them by an extern's symbol.
pub(super) fn hooks_to_externs(
    funcs: &mut [Function],
    externs: &mut Vec<ExternFn>,
    statics: &mut [StaticData],
) {
    let mut of: FxHashMap<FuncId, ExternId> = FxHashMap::default();
    for (i, f) in funcs.iter().enumerate() {
        let hook = prebuilt::of_symbol(&f.symbol).filter(|_| f.linkage == Linkage::Import);
        let Some(hook) = hook else { continue };
        let known = externs.iter().position(|e| e.symbol == f.symbol);
        let at = known.unwrap_or_else(|| {
            externs.push(ExternFn {
                symbol: f.symbol.clone(),
                params: f.params.clone(),
                ret: f.ret,
                noreturn: matches!(&HOOKS[hook].sig, Sig::Fn(s) if matches!(s.ret, T::Never)),
                host: None,
                c_decl: None,
                variadic: false,
                c_abi: None,
            });
            externs.len() - 1
        });
        of.insert(FuncId(i as u32), ExternId(at as u32));
    }
    if of.is_empty() {
        return;
    }
    let constant = |c: &mut Const| {
        if let Const::Func(f) = c {
            if let Some(&e) = of.get(f) {
                *c = Const::Extern(e);
            }
        }
    };
    let op = |o: &mut Operand| {
        if let Operand::Const(c, _) = o {
            constant(c);
        }
    };
    for s in statics.iter_mut() {
        s.relocs.iter_mut().for_each(|(_, c)| constant(c));
    }
    for b in funcs.iter_mut().flat_map(|f| &mut f.blocks) {
        for s in &mut b.stmts {
            match s {
                Stmt::Assign(_, rv) => match rv {
                    Rvalue::Use(a) | Rvalue::Unary(_, a) | Rvalue::Cast(a, _) => op(a),
                    Rvalue::Binary(_, a, c) => {
                        op(a);
                        op(c);
                    }
                    Rvalue::Aggregate(_, ops) | Rvalue::Intrinsic(_, ops) => {
                        ops.iter_mut().for_each(op)
                    }
                    Rvalue::AddrOf(_) => {}
                },
                Stmt::MemCopy { dst, src, .. } => {
                    op(dst);
                    op(src);
                }
                Stmt::MemCopyDyn { dst, src, len, .. } => {
                    op(dst);
                    op(src);
                    op(len);
                }
                Stmt::MemSet { dst, byte, len } => {
                    op(dst);
                    op(byte);
                    op(len);
                }
                Stmt::Nop => {}
            }
        }
        match &mut b.term {
            Terminator::Call { callee, args, .. } => {
                match callee {
                    Callee::Func(f) => {
                        if let Some(&e) = of.get(f) {
                            *callee = Callee::Extern(e);
                        }
                    }
                    Callee::Ptr { target, .. } => op(target),
                    Callee::Extern(_) => {}
                }
                args.iter_mut().for_each(op);
            }
            Terminator::Branch { cond: a, .. }
            | Terminator::Switch { value: a, .. }
            | Terminator::Return(a) => op(a),
            Terminator::Goto(_) | Terminator::Unreachable => {}
        }
    }
}
