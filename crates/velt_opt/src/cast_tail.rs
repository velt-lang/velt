//! Measurement only. Outline the complete failed assertion up to the return.
//! A trial requires exactly one shape. Keep the existing calls, stores and drops in order.
use crate::{
    dce, simplify_cfg,
    visit::{self, PlaceUse},
};
use velt_vir::vir::*;

pub(super) fn run(p: &mut Program) {
    if std::env::var_os("VELT_TRIAL_CAST_TAIL").is_none() {
        return;
    }
    let hook = velt_vir::mangle::mangle(velt_common::std_hook!(assertion_failed));
    let Some(i) = p.funcs.iter().position(|f| f.symbol == hook) else {
        return;
    };
    let id = FuncId(p.funcs.len() as u32);
    let mut helper: Option<Function> = None;
    for f in &mut p.funcs {
        if f.ret != Ty::Unit {
            continue;
        }
        let Some(at) = f.blocks.iter().position(|b| {
            matches!(b.term, Terminator::Call {
            callee: Callee::Func(FuncId(n)), unwind: None, ..
        } if n == i as u32)
        }) else {
            continue;
        };
        if at == 0 {
            continue;
        }
        let Some((g, args)) = extract(f, at, &p.aggs) else {
            continue;
        };
        if let Some(first) = &helper {
            assert_eq!(first.params, g.params);
            assert!(first
                .locals
                .iter()
                .map(|l| l.ty)
                .eq(g.locals.iter().map(|l| l.ty)));
            assert_eq!(first.blocks.len(), g.blocks.len());
            for (a, b) in first.blocks.iter().zip(&g.blocks) {
                assert_eq!(a.stmts, b.stmts);
                assert_eq!(a.term, b.term);
            }
        } else {
            helper = Some(g);
        }
        let ret = BlockId(f.blocks.len() as u32);
        let loc = f.term_loc(at);
        f.blocks[at] = BasicBlock {
            stmts: vec![],
            term: Terminator::Call {
                callee: Callee::Func(id),
                args,
                dest: None,
                next: ret,
                unwind: None,
            },
        };
        f.blocks.push(BasicBlock {
            stmts: vec![],
            term: Terminator::Return(Operand::Const(Const::Unit, Ty::Unit)),
        });
        if !f.locs.is_empty() {
            f.locs[at] = vec![loc];
            f.locs.push(vec![loc]);
        }
        simplify_cfg::run(f);
        dce::run(&p.aggs, f);
        eprintln!("cast tail in {}", f.symbol);
    }
    if let Some(g) = helper {
        p.funcs.push(g);
    }
}

fn extract(f: &Function, at: usize, aggs: &[AggLayout]) -> Option<(Function, Vec<Operand>)> {
    let mut g = f.clone();
    g.locs.clear();
    g.inline_calls.clear();
    g.blocks[0] = BasicBlock {
        stmts: vec![],
        term: Terminator::Goto(BlockId(at as u32)),
    };
    simplify_cfg::run(&mut g);
    // The error constructor and location, then a conditional indirect drop.
    if g.blocks.len() != 7 {
        return None;
    }
    let mut calls = Vec::new();
    let mut defined = vec![false; f.locals.len()];
    let mut used = defined.clone();
    for b in &g.blocks {
        let mut see = |p: &Place, u| {
            let i = p.local.0 as usize;
            if u != PlaceUse::Read && p.proj.is_empty() {
                defined[i] = true;
            } else {
                used[i] = true;
            }
        };
        for s in &b.stmts {
            visit::stmt_places(s, &mut see);
        }
        visit::term_places(&b.term, &mut see);
        if let Terminator::Call { callee, .. } = &b.term {
            calls.push(callee);
        }
    }
    if !matches!(
        calls.as_slice(),
        [Callee::Func(_), Callee::Func(_), Callee::Ptr(_)]
    ) {
        return None;
    }
    let inputs: Vec<_> = (0..defined.len())
        .filter(|&i| used[i] && !defined[i])
        .collect();
    if inputs.len() != 3 || inputs.iter().any(|&i| f.locals[i].ty != Ty::Ptr) {
        return None;
    }
    let mut args: Vec<_> = inputs.iter().map(|&i| read(i as u32)).collect();
    visit::places_mut(&mut g, &mut |p| {
        p.local = Local(
            inputs
                .iter()
                .position(|&i| i == p.local.0 as usize)
                .map_or(p.local.0 + 6, |i| i as u32),
        );
    });
    // Pass the message pointer and packed length, then the source location.
    let mut types = vec![Ty::Ptr; 3];
    for b in &mut g.blocks {
        for s in &mut b.stmts {
            visit::stmt_operands_mut(s, &mut |op| {
                if matches!(op, Operand::Const(Const::Static(_), Ty::Ptr)) {
                    types.push(Ty::Ptr);
                    args.push(std::mem::replace(op, read(args.len() as u32)));
                }
            });
            if let Stmt::Assign(_, Rvalue::Aggregate(_, fields)) = s {
                if fields.len() != 3 || !matches!(fields[1], Operand::Const(Const::Int(_), Ty::U64))
                {
                    return None;
                }
                types.push(Ty::U64);
                args.push(std::mem::replace(&mut fields[1], read(args.len() as u32)));
            }
        }
        visit::term_operands_mut(&mut b.term, &mut |op| {
            if matches!(op, Operand::Const(Const::Static(_), Ty::Ptr)) {
                types.push(Ty::Ptr);
                args.push(std::mem::replace(op, read(args.len() as u32)));
            }
        });
    }
    if types != [Ty::Ptr, Ty::Ptr, Ty::Ptr, Ty::Ptr, Ty::U64, Ty::Ptr] {
        return None;
    }
    let mut out = Function::new("_Gcast_tail".into(), types, Ty::Unit, Linkage::Internal);
    out.rare = true;
    out.inline = Inline::Never;
    out.blocks = g.blocks;
    out.locals.extend(g.locals);
    dce::run(aggs, &mut out);
    Some((out, args))
}

fn read(i: u32) -> Operand {
    Operand::Copy(Place::local(Local(i)))
}
