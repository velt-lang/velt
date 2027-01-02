//! Unused function removal: internal functions that are neither reachable (by direct calls or
//! address references) from an exported function nor stored in a static (vtable slots, kept
//! conservatively even if the static is unused) are deleted, and `FuncId`s renumbered.
//! Inlining leaves many of these behind (called-once helpers, fully inlined getters).

use velt_vir::notes::{FnNotes, Noted};
use velt_vir::vir::{Callee, Const, FuncId, Linkage, Operand, Program, Terminator};

use crate::callgraph::static_refs;
use crate::visit::{stmt_operands_mut, term_operands_mut};

/// Remove unreachable internal functions; returns whether any were removed.
pub(crate) fn run(program: &mut Program) -> bool {
    // Every body names functions by numbers, which change.
    program.unpack();
    let live = live_functions(program);
    remove(program, live).is_some()
}

/// [`run`] of a program whose functions' code is gone, by their `notes`. The new number of each
/// function (`None`: removed), if any was removed.
pub(crate) fn run_noted(program: &mut Program, notes: &[FnNotes]) -> Option<Vec<Option<FuncId>>> {
    let live = live_by(program, notes);
    remove(program, live)
}

/// Drop the bodies of the functions that aren't `live` ([`live_by`]), which keep their numbers until
/// [`run`] removes them. Nothing refers to them but each other: a pass can name one again only from a
/// record of its own (`const_fields::Specializations::forget`).
pub(crate) fn drop_bodies(program: &mut Program, live: &[bool]) {
    for (f, _) in (program.funcs.iter_mut().zip(live)).filter(|(_, l)| !**l) {
        f.take_body();
    }
}

/// Remove the functions that aren't `live`; the new numbers if there are any.
fn remove(program: &mut Program, live: Vec<bool>) -> Option<Vec<Option<FuncId>>> {
    // What its body refers to would not be seen, and keep the old numbers.
    let away = (program.funcs.iter().zip(&live)).find(|(f, &l)| l && f.is_packed());
    if let Some((f, _)) = away {
        panic!("ICE: {} is used and put away", f.symbol);
    }
    if live.iter().all(|&l| l) {
        return None;
    }
    let mut remap = vec![None; live.len()];
    let mut next = 0u32;
    for (i, &l) in live.iter().enumerate() {
        if l {
            remap[i] = Some(FuncId(next));
            next += 1;
        }
    }
    let mut index = 0;
    program.funcs.retain(|_| {
        index += 1;
        live[index - 1]
    });
    let new_id =
        |id: FuncId| remap[id.0 as usize].expect("ICE: live function references a dead one");
    for func in &mut program.funcs {
        // A hinted callee no call keeps (all of its calls inlined) goes with its hint.
        let hints = std::mem::take(&mut func.inline_calls);
        func.inline_calls = (hints.into_iter())
            .filter_map(|id| remap[id.0 as usize])
            .collect();
        for block in &mut func.blocks {
            for s in &mut block.stmts {
                stmt_operands_mut(s, &mut |op| renumber_operand(op, &new_id));
            }
            term_operands_mut(&mut block.term, &mut |op| renumber_operand(op, &new_id));
            if let Terminator::Call {
                callee: Callee::Func(id),
                ..
            } = &mut block.term
            {
                *id = new_id(*id);
            }
        }
    }
    for s in &mut program.statics {
        for (_, target) in &mut s.relocs {
            if let Const::Func(id) = target {
                *id = new_id(*id);
            }
        }
    }
    Some(remap)
}

fn renumber_operand(op: &mut Operand, new_id: &impl Fn(FuncId) -> FuncId) {
    if let Operand::Const(Const::Func(id), _) = op {
        *id = new_id(*id);
    }
}

/// Mark functions reachable from exported roots. A function calling a runtime allocator extern
/// reaches std's hook for it too, which takes the call's place at the end (`heap_calls`), and one
/// calling std's `endProcess` reaches `heapExit` where the program has it.
pub(crate) fn live_functions(program: &Program) -> Vec<bool> {
    live_by(program, &program.funcs[..])
}

/// [`live_functions`] by what each function refers to.
pub(crate) fn live_by(program: &Program, notes: &(impl Noted + ?Sized)) -> Vec<bool> {
    let heap = crate::heap_calls::pairs(program);
    let exit = crate::heap_calls::exit_pair(program);
    let n = program.funcs.len();
    let mut live = vec![false; n];
    let mut work: Vec<usize> = (0..n)
        .filter(|&i| program.funcs[i].linkage == Linkage::Export)
        .chain(
            static_refs(program)
                .map(|id| id.0 as usize)
                .filter(|&i| i < n),
        )
        .collect();
    work.sort_unstable();
    work.dedup();
    for &i in &work {
        live[i] = true;
    }
    while let Some(i) = work.pop() {
        let notes = notes.notes(FuncId(i as u32));
        let hooks = heap
            .iter()
            .filter(|(e, _)| notes.extern_calls.contains(e))
            .map(|&(_, h)| h);
        let check = exit
            .filter(|(x, _)| notes.calls.contains(x))
            .map(|(_, c)| c);
        for id in notes.functions().chain(hooks).chain(check) {
            let j = id.0 as usize;
            if j < n && !live[j] {
                live[j] = true;
                work.push(j);
            }
        }
    }
    live
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::builder::*;
    use crate::testkit::validate::assert_valid;
    use velt_vir::vir::{Rvalue, Ty};

    #[test]
    #[should_panic(expected = "ICE: main is used and put away")]
    fn a_used_function_is_not_put_away() {
        let mut pb = ProgramBuilder::new();
        for mut fb in [
            FuncBuilder::internal("dead", &[], Ty::Unit),
            FuncBuilder::export("main", &[], Ty::Unit),
        ] {
            let b = fb.block();
            fb.ret(b, Operand::Const(Const::Unit, Ty::Unit));
            pb.add(fb.finish());
        }
        let mut p = pb.finish();
        p.funcs[1].pack();
        remove(&mut p, vec![false, true]);
    }

    #[test]
    fn removes_unreachable_and_renumbers() {
        let mut pb = ProgramBuilder::new();
        let unit = || Operand::Const(Const::Unit, Ty::Unit);
        // f0: dead. f1: address-taken by main. f2: called by main. f3: main.
        for name in ["dead", "by_addr", "called"] {
            let mut fb = FuncBuilder::internal(name, &[], Ty::Unit);
            let b = fb.block();
            fb.ret(b, unit());
            pb.add(fb.finish());
        }
        let mut fb = FuncBuilder::export("main", &[], Ty::Unit);
        let p = fb.local(Ty::Ptr);
        let b = fb.block();
        fb.assign(
            b,
            p,
            Rvalue::Use(Operand::Const(Const::Func(FuncId(1)), Ty::Ptr)),
        );
        let b = fb.call(b, Callee::Func(FuncId(2)), vec![], None);
        fb.ret(b, unit());
        pb.add(fb.finish());
        let mut p = pb.finish();
        assert!(run(&mut p));
        let names: Vec<_> = p.funcs.iter().map(|f| f.symbol.as_str()).collect();
        assert_eq!(names, ["by_addr", "called", "main"]);
        assert_valid(&p);
        let main = &p.funcs[2];
        assert!(matches!(
            main.blocks[0].stmts[0],
            velt_vir::vir::Stmt::Assign(_, Rvalue::Use(Operand::Const(Const::Func(FuncId(0)), _)))
        ));
        assert!(matches!(
            main.blocks[0].term,
            Terminator::Call {
                callee: Callee::Func(FuncId(1)),
                ..
            }
        ));
        assert!(!run(&mut p));
    }

    #[test]
    fn functions_in_static_relocations_are_live() {
        let unit = || Operand::Const(Const::Unit, Ty::Unit);
        let mut pb = ProgramBuilder::new();
        for name in ["dead", "in_vtable"] {
            let mut fb = FuncBuilder::internal(name, &[], Ty::Unit);
            let b = fb.block();
            fb.ret(b, unit());
            pb.add(fb.finish());
        }
        let mut fb = FuncBuilder::export("main", &[], Ty::Unit);
        let b = fb.block();
        fb.ret(b, unit());
        pb.add(fb.finish());
        pb.stat_with(&[0; 8], 8, vec![(0, Const::Func(FuncId(1)))]);
        let mut p = pb.finish();
        assert!(run(&mut p));
        let names: Vec<_> = p.funcs.iter().map(|f| f.symbol.as_str()).collect();
        assert_eq!(names, ["in_vtable", "main"]);
        assert_eq!(p.statics[0].relocs, [(0, Const::Func(FuncId(0)))]);
        assert_valid(&p);
    }

    /// Call-site hints (`Function::inline_calls`) follow the renumbering, and a hint naming a
    /// removed function goes with it.
    #[test]
    fn hints_are_renumbered_and_dead_ones_dropped() {
        let unit = || Operand::Const(Const::Unit, Ty::Unit);
        let mut pb = ProgramBuilder::new();
        // f0: dead. f1: called by main and hinted. main also hints the dead f0.
        for name in ["dead", "child"] {
            let mut fb = FuncBuilder::internal(name, &[], Ty::Unit);
            let b = fb.block();
            fb.ret(b, unit());
            pb.add(fb.finish());
        }
        let mut fb = FuncBuilder::export("main", &[], Ty::Unit);
        let b = fb.block();
        let b = fb.call(b, Callee::Func(FuncId(1)), vec![], None);
        fb.ret(b, unit());
        let mut main = fb.finish();
        main.inline_calls = vec![FuncId(0), FuncId(1)];
        pb.add(main);
        let mut p = pb.finish();
        assert!(run(&mut p));
        let names: Vec<_> = p.funcs.iter().map(|f| f.symbol.as_str()).collect();
        assert_eq!(names, ["child", "main"]);
        assert_eq!(p.funcs[1].inline_calls, [FuncId(0)]);
        assert_valid(&p);
    }
}
