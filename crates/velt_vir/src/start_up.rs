//! The code that runs before std's start-up check of the CPU knows what the CPU has (rt_abi.md
//! "CPU check"): the check itself, std/lang/hooks/cpu.velt `cpuStart`, which `velt_main` calls
//! first, and every function it reaches by a call or takes the address of. [`mark_baseline`] sets
//! their `Function::baseline`, and backends compile them for the baseline CPU of the architecture
//! whatever `--cpu` says: on a CPU without the build's features the check must still get to print
//! its message, not die of an illegal instruction in its own code.
//!
//! The closure is over the VIR as it is when it runs: the driver marks after lowering, so the std
//! cache serves none of these functions compiled for `--cpu`, and again right before code
//! generation, after `velt_opt` has inlined into them. A function also called after the check
//! (none in std today) is compiled for the baseline too, which costs it only speed.
//!
//! The check's work (std/lang/hooks/cpu_found.velt) is reached through hooks a build may link
//! prebuilt. The prebuilt object is compiled in a world of its own, a program whose root calls
//! each hook, and [`mark_prebuilt_baseline`] marks what the entry points of the work reach there:
//! not what the world's own `cpuStart` reaches, which every other module's world has too.

use crate::vir::{Callee, Const, Operand, Program, Rvalue, Stmt, Terminator};
use velt_common::std_hooks::prebuilt;

/// The start-up check's entry, by its demangled name (`crate::mangle::demangle`).
pub const ENTRY: &str = velt_common::std_item!(lang_hooks_cpu, "cpuStart");

/// The hooks of the check's work, by their table names (`std_hooks` `cpu_found`, …).
const WORK: [&str; 3] = ["cpu_found", "cpu_word_of", "cpu_refuse"];

/// Mark every function the start-up check reaches as `baseline`. Idempotent; a program without
/// the check (a test's, or one lowered without the hook) is left as it is.
pub fn mark_baseline(program: &mut Program) {
    // (Every reload of `velt dev` asks every symbol: the name is looked for before it is demangled.)
    mark_from(program, &|symbol| {
        symbol.contains("cpuStart") && crate::mangle::demangle(symbol) == ENTRY
    });
}

/// In the world of a prebuilt hook module's object, mark every function the entry points of the
/// start-up check's work reach (`prebuilt::symbol`, after the world's `entry_points`) as
/// `baseline`: the object of std/lang/hooks/cpu_found.velt. Every other world is left as it is.
pub fn mark_prebuilt_baseline(program: &mut Program) {
    mark_from(program, &|symbol| {
        (symbol.strip_prefix(prebuilt::PREFIX)).is_some_and(|name| WORK.contains(&name))
    });
}

/// Mark every function reached from those whose symbol `root` accepts as `baseline`.
fn mark_from(program: &mut Program, root: &dyn Fn(&str) -> bool) {
    let mut todo: Vec<usize> = (0..program.funcs.len())
        .filter(|&i| root(&program.funcs[i].symbol))
        .collect();
    let mut seen = vec![false; program.funcs.len()];
    while let Some(i) = todo.pop() {
        if std::mem::replace(&mut seen[i], true) {
            continue;
        }
        program.funcs[i].baseline = true;
        each_callee(program, i, &mut |j| {
            if !seen[j] {
                todo.push(j);
            }
        });
    }
}

/// Each function `program.funcs[i]` calls directly or takes the address of.
pub fn each_callee(program: &Program, i: usize, each: &mut dyn FnMut(usize)) {
    let operand = |op: &Operand, each: &mut dyn FnMut(usize)| {
        if let Operand::Const(Const::Func(f), _) = op {
            each(f.0 as usize);
        }
    };
    for b in &program.funcs[i].blocks {
        for s in &b.stmts {
            match s {
                Stmt::Assign(_, rv) => match rv {
                    Rvalue::Use(a) | Rvalue::Unary(_, a) | Rvalue::Cast(a, _) => operand(a, each),
                    Rvalue::Binary(_, a, c) => {
                        operand(a, each);
                        operand(c, each);
                    }
                    Rvalue::Aggregate(_, ops) | Rvalue::Intrinsic(_, ops) => {
                        ops.iter().for_each(|o| operand(o, each))
                    }
                    Rvalue::AddrOf(_) => {}
                },
                Stmt::MemCopy { dst, src, .. } => {
                    operand(dst, each);
                    operand(src, each);
                }
                Stmt::MemCopyDyn { dst, src, len, .. } => {
                    for o in [dst, src, len] {
                        operand(o, each);
                    }
                }
                Stmt::MemSet { dst, byte, len } => {
                    for o in [dst, byte, len] {
                        operand(o, each);
                    }
                }
                Stmt::Nop => {}
            }
        }
        match &b.term {
            Terminator::Branch { cond: o, .. }
            | Terminator::Switch { value: o, .. }
            | Terminator::Return(o) => operand(o, each),
            Terminator::Call { callee, args, .. } => {
                match callee {
                    Callee::Func(f) => each(f.0 as usize),
                    Callee::Ptr { target, .. } => operand(target, each),
                    Callee::Extern(_) => {}
                }
                args.iter().for_each(|o| operand(o, each));
            }
            Terminator::Goto(_) | Terminator::Unreachable => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vir::{BasicBlock, BlockId, FuncId, Function, Linkage, Ty};

    fn func(name: &str, calls: &[u32], address_of: Option<u32>) -> Function {
        let mut f = Function::new(
            crate::mangle::mangle(name),
            vec![],
            Ty::Unit,
            Linkage::Internal,
        );
        let mut blocks: Vec<BasicBlock> = (calls.iter().enumerate())
            .map(|(i, &c)| BasicBlock {
                stmts: vec![],
                term: Terminator::Call {
                    callee: Callee::Func(FuncId(c)),
                    args: vec![],
                    dest: None,
                    next: BlockId(i as u32 + 1),
                    unwind: None,
                },
            })
            .collect();
        let ret = match address_of {
            Some(g) => Operand::Const(Const::Func(FuncId(g)), Ty::Ptr),
            None => Operand::Const(Const::Unit, Ty::Unit),
        };
        blocks.push(BasicBlock {
            stmts: vec![],
            term: Terminator::Return(ret),
        });
        f.blocks = blocks;
        f
    }

    /// The check, what it calls (directly or through what it calls) and what it takes the address
    /// of are start-up code; `velt_main`, which calls the check, and code only it reaches are not.
    #[test]
    fn the_check_and_what_it_reaches_are_marked() {
        let mut p = Program {
            aggs: vec![],
            funcs: vec![
                func("velt_main", &[1, 4], None),
                func(ENTRY, &[2], Some(3)),
                func("std/lang/cpu/start::checkCpu", &[1], None),
                func("std/lang/cpu/check::nameOf", &[], None),
                func("user", &[2], None),
            ],
            externs: vec![],
            statics: vec![],
            files: vec![],
            debug_types: vec![],
        };
        mark_baseline(&mut p);
        let marked: Vec<bool> = p.funcs.iter().map(|f| f.baseline).collect();
        assert_eq!(marked, [false, true, true, true, false]);
        // A program without the check has none.
        let mut q = Program {
            funcs: vec![func("main", &[1], None), func("helper", &[], None)],
            ..p
        };
        q.funcs.iter_mut().for_each(|f| f.baseline = false);
        mark_baseline(&mut q);
        assert!(q.funcs.iter().all(|f| !f.baseline));
    }

    /// In the world of a prebuilt object, the entry points of the check's work (by their object
    /// symbols) and what they reach are start-up code; the world's own `cpuStart`, which every
    /// world has, and what only it reaches are not, nor another module's entry point.
    #[test]
    fn the_checks_work_is_marked_in_its_prebuilt_world() {
        let mut world = Program {
            aggs: vec![],
            funcs: vec![
                func("velt_main", &[1, 2, 3, 6], None),
                func("cpu_found", &[4], None),
                func("cpu_word_of", &[], None),
                func("cpu_refuse", &[], None),
                func("std/lang/cpu/check::listed", &[], None),
                func("number_to_fixed", &[], None),
                func(ENTRY, &[7], None),
                func("std/lang/hooks/str_core::strDrop", &[], None),
            ],
            externs: vec![],
            statics: vec![],
            files: vec![],
            debug_types: vec![],
        };
        let entry = |name: &str| format!("{}{name}", prebuilt::PREFIX);
        world.funcs[1].symbol = entry("cpu_found");
        world.funcs[2].symbol = entry("cpu_word_of");
        world.funcs[3].symbol = entry("cpu_refuse");
        world.funcs[5].symbol = entry("number_to_fixed");
        mark_prebuilt_baseline(&mut world);
        let marked: Vec<bool> = world.funcs.iter().map(|f| f.baseline).collect();
        assert_eq!(marked, [false, true, true, true, true, false, false, false]);
        // Another module's world: nothing.
        let mut other = Program {
            funcs: vec![func("velt_main", &[1, 2], None), func("x", &[], None)],
            ..world
        };
        other.funcs[1].symbol = entry("number_to_fixed");
        other.funcs.push(func(ENTRY, &[], None));
        mark_prebuilt_baseline(&mut other);
        assert!(other.funcs.iter().all(|f| !f.baseline));
    }
}
