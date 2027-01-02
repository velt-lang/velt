//! The entries of std's prebuilt object (velt_common `std_hooks/prebuilt.rs` "Entries").

use rustc_hash::FxHashMap;
use velt_common::hook_sig::{Sig, T};
use velt_common::std_hooks::{prebuilt, HOOKS};
use velt_sema::hir::{DefId, FnDef};

use super::{Cx, Work};
use crate::vir::{
    BasicBlock, Callee, Const, ExternFn, ExternId, FuncId, Function, Linkage, Operand, Rvalue,
    StaticData, Stmt, Terminator, Ty,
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
            // The item first: a hook's whole name is made for the comparison.
            true => {
                match (HOOKS.iter()).find(|h| f.name.ends_with(h.item) && h.qualified() == f.name) {
                    Some(h) => prebuilt::symbol(h),
                    None => super::ice(format_args!("`{}` is no hook", f.name)),
                }
            }
            false => format!("{PREFIX}{own}{site}"),
        };
        Function::new(symbol, params, abi.ret, Linkage::Import)
    }
}

/// The prebuilt hooks among the declarations of `funcs` ([`Cx::declare_entry`], in a program checked
/// by units) made externs, as a program that has only their declarations calls them: the optimizer
/// and the link find them by an extern's symbol. The other functions are numbered again.
pub(super) fn hooks_to_externs(
    funcs: &mut Vec<Function>,
    externs: &mut Vec<ExternFn>,
    statics: &mut [StaticData],
) {
    let mut of: FxHashMap<FuncId, ExternId> = FxHashMap::default();
    // Per function: its number without the hooks before it.
    let mut number = Vec::with_capacity(funcs.len());
    for (i, f) in funcs.iter().enumerate() {
        number.push(FuncId((i - of.len()) as u32));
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
            match of.get(f) {
                Some(&e) => *c = Const::Extern(e),
                None => *f = number[f.0 as usize],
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
    for f in funcs.iter_mut() {
        f.inline_calls.retain(|c| !of.contains_key(c));
        for c in &mut f.inline_calls {
            *c = number[c.0 as usize];
        }
    }
    let mut block = |b: &mut BasicBlock| {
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
                    Callee::Func(f) => match of.get(f) {
                        Some(&e) => *callee = Callee::Extern(e),
                        None => *f = number[f.0 as usize],
                    },
                    Callee::Ptr(through) => op(&mut through.target),
                    Callee::Extern(_) => {}
                }
                args.iter_mut().for_each(op);
            }
            Terminator::Branch { cond: a, .. }
            | Terminator::Switch { value: a, .. }
            | Terminator::Return(a) => op(a),
            Terminator::Goto(_) | Terminator::Unreachable => {}
        }
    };
    for f in funcs.iter_mut() {
        // What was noted of a body put away has the old numbers, as the body.
        let packed = f.is_packed();
        f.unpack();
        f.blocks.iter_mut().for_each(&mut block);
        if packed {
            f.pack_noting();
        }
    }
    let mut i = 0;
    funcs.retain(|_| {
        i += 1;
        !of.contains_key(&FuncId(i - 1))
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notes::{FnNotes, Noted};
    use crate::vir::BlockId;

    fn calls(symbol: &str, callee: u32, arg: u32) -> Function {
        let mut f = Function::new(symbol.to_string(), vec![], Ty::Unit, Linkage::Internal);
        f.blocks = vec![
            BasicBlock {
                stmts: vec![],
                term: Terminator::Call {
                    callee: Callee::Func(FuncId(callee)),
                    args: vec![Operand::Const(Const::Func(FuncId(arg)), Ty::Ptr)],
                    dest: None,
                    next: BlockId(1),
                    unwind: None,
                },
            },
            BasicBlock {
                stmts: vec![],
                term: Terminator::Unreachable,
            },
        ];
        f.inline_calls = vec![FuncId(callee)];
        f
    }

    /// A declared hook goes from the functions to the externs, once, and each call, address and
    /// hint of the functions after it follows; a declared plain function stays.
    #[test]
    fn a_declared_hook_is_an_extern_and_no_function() {
        declared_hook(false);
    }

    /// In a body put away too, and in what is noted beside it.
    #[test]
    fn a_body_put_away_calls_by_the_new_numbers() {
        declared_hook(true);
    }

    fn declared_hook(put_away: bool) {
        let hook = HOOKS
            .iter()
            .find(|h| h.prebuilt && matches!(h.sig, Sig::Fn(_)));
        let symbol = prebuilt::symbol(hook.unwrap());
        let import = |s: &str| Function::new(s.to_string(), vec![], Ty::Unit, Linkage::Import);
        let mut funcs = vec![
            calls("a", 1, 3),
            import(&symbol),
            import("velt_obj_plain"),
            calls("b", 2, 1),
        ];
        if put_away {
            for f in &mut funcs {
                let refers = FnNotes::of(f);
                f.pack_noting();
                f.note_refers(refers);
            }
        }
        let mut externs = vec![];
        let mut statics = vec![StaticData {
            relocs: vec![(0, Const::Func(FuncId(1))), (8, Const::Func(FuncId(3)))],
            ..StaticData::default()
        }];
        hooks_to_externs(&mut funcs, &mut externs, &mut statics);
        for (i, f) in funcs.iter_mut().enumerate() {
            assert_eq!(f.is_packed(), put_away && f.linkage != Linkage::Import);
            let noted = std::slice::from_ref(f).notes(FuncId(0)).into_owned();
            f.unpack();
            assert_eq!(noted, FnNotes::of(f), "{i}");
        }
        let names: Vec<&str> = funcs.iter().map(|f| f.symbol.as_str()).collect();
        assert_eq!(names, ["a", "velt_obj_plain", "b"]);
        assert_eq!(externs.len(), 1);
        assert_eq!(externs[0].symbol, symbol);
        let call = |f: &Function| match &f.blocks[0].term {
            Terminator::Call { callee, args, .. } => format!("{callee:?} {:?}", args[0]),
            t => panic!("{t:?}"),
        };
        assert!(
            call(&funcs[0]).starts_with("Extern(ExternId(0))"),
            "{}",
            call(&funcs[0])
        );
        assert!(
            call(&funcs[0]).contains("Func(FuncId(2))"),
            "{}",
            call(&funcs[0])
        );
        assert!(
            call(&funcs[2]).starts_with("Func(FuncId(1))"),
            "{}",
            call(&funcs[2])
        );
        assert!(
            call(&funcs[2]).contains("Extern(ExternId(0))"),
            "{}",
            call(&funcs[2])
        );
        assert!(funcs[0].inline_calls.is_empty());
        assert_eq!(funcs[2].inline_calls, [FuncId(1)]);
        let to = &statics[0].relocs;
        assert_eq!(to[0].1, Const::Extern(ExternId(0)));
        assert_eq!(to[1].1, Const::Func(FuncId(2)));
    }
}
