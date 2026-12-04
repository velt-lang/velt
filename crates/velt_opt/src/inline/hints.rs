//! The call-site hints of `vir::Function::inline_calls` (#4304), checked once inlining is done.
//!
//! Lowering hints the child polls of an inline `Promise.all`: the parent's poll calls each one
//! twice, at its element and at the join, where it called it once before the element started
//! it, and one call site of an internal function is inlined (here up to `ONCE_COST`, by LLVM
//! almost whatever its size). A hint stands for that one site, so it is kept only where the
//! callee is what one site was:
//! - every direct call of it is in a function that hints it, and those hints are one join's:
//!   the function lowering hinted, and the functions inlining put copies of it into, which take
//!   the inlined body's hints with its calls (`inline_into`; the calls are still that join's,
//!   only in another function). [`settle`] drops the hints of a callee that two joins hint
//!   (two functions that each `Promise.all` it, or copies of both in one function): one site
//!   each was never what their calls were. Where no inlining ran (no [`settle`]), the function
//!   lowering hinted must be the only caller;
//! - nothing takes its address (a vtable entry, a function value) and it is internal, so the
//!   calls here are all of its uses;
//! - it may be inlined (not `@noInline`) and is within `ONCE_COST`, the size a single call site
//!   is inlined at;
//! - it is not the caller itself.
//!
//! Otherwise the hint goes, and the calls are left to the backend's own choice as before. Backends
//! read what is left: LLVM's `alwaysinline` call-site attribute (velt_codegen_llvm), which its
//! always-inliner takes where the callee isn't recursive.

use rustc_hash::FxHashMap;
use velt_vir::vir::{FuncId, Inline, Linkage, Program};

use crate::callgraph::{address_refs, direct_calls, static_refs};

/// Once inlining is done: drop every hint of a callee that functions standing for more than one
/// join hint (module docs). `origins` is the inliner's record of the joins each carried hint
/// stands for (`Budget::hint_origins`); a hint without one is its own function's.
pub(crate) fn settle(program: &mut Program, origins: &FxHashMap<(FuncId, FuncId), Vec<FuncId>>) {
    let mut joins: FxHashMap<FuncId, Vec<FuncId>> = FxHashMap::default();
    for (i, f) in program.funcs.iter().enumerate() {
        let me = FuncId(i as u32);
        for &g in &f.inline_calls {
            let of = joins.entry(g).or_default();
            let own = [me];
            for &o in origins.get(&(me, g)).map_or(&own[..], Vec::as_slice) {
                if !of.contains(&o) {
                    of.push(o);
                }
            }
        }
    }
    for f in &mut program.funcs {
        f.inline_calls
            .retain(|g| joins.get(g).is_some_and(|j| j.len() == 1));
    }
}

impl super::Budget {
    /// [`settle`] the program's hints with the origins this budget recorded.
    pub(crate) fn settle_hints(&self, program: &mut Program) {
        settle(program, &self.hint_origins);
    }

    /// `from`'s hint for callee `g` comes into `caller` with `from`'s body (`had`: `caller`
    /// hinted `g` already): what `caller`'s hint stands for grows by what `from`'s did.
    pub(super) fn carry_hint(&mut self, caller: FuncId, from: FuncId, g: FuncId, had: bool) {
        let brought = (self.hint_origins.get(&(from, g)).cloned()).unwrap_or_else(|| vec![from]);
        let mine = (self.hint_origins.entry((caller, g))).or_insert_with(|| {
            if had {
                vec![caller]
            } else {
                vec![]
            }
        });
        for o in brought {
            if !mine.contains(&o) {
                mine.push(o);
            }
        }
    }
}

/// Drop the hints whose callee is not what a single call site was (module docs). `settled`:
/// [`settle`] ran, so the functions hinting a callee stand for one join.
pub(crate) fn check(program: &mut Program, settled: bool) {
    let n = program.funcs.len();
    if program.funcs.iter().all(|f| f.inline_calls.is_empty()) {
        return;
    }
    // Per function: the functions calling it directly, and whether its address is taken.
    let mut callers: Vec<Vec<usize>> = vec![vec![]; n];
    let mut taken = vec![false; n];
    for (i, f) in program.funcs.iter().enumerate() {
        for id in direct_calls(f) {
            if let Some(c) = callers.get_mut(id.0 as usize) {
                if !c.contains(&i) {
                    c.push(i);
                }
            }
        }
        for id in address_refs(f) {
            if let Some(t) = taken.get_mut(id.0 as usize) {
                *t = true;
            }
        }
    }
    for id in static_refs(program) {
        if let Some(t) = taken.get_mut(id.0 as usize) {
            *t = true;
        }
    }
    let keep = |caller: usize, callee: FuncId| {
        let g = callee.0 as usize;
        let Some(f) = program.funcs.get(g) else {
            return false;
        };
        // Every function calling it hints it, for one join (`settle`), and none is the callee
        // itself; without `settle`, only the function lowering hinted calls it.
        let hints = |c: usize| c != g && program.funcs[c].inline_calls.contains(&callee);
        let one_join = match settled {
            true => callers[g].contains(&caller) && callers[g].iter().all(|&c| hints(c)),
            false => callers[g] == [caller],
        };
        g != caller
            && one_join
            && !taken[g]
            && f.linkage == Linkage::Internal
            && f.inline != Inline::Never
            && super::cost(f) <= super::ONCE_COST
    };
    let kept: Vec<Vec<FuncId>> = (program.funcs.iter().enumerate())
        .map(|(i, f)| {
            f.inline_calls
                .iter()
                .copied()
                .filter(|&g| keep(i, g))
                .collect()
        })
        .collect();
    for (f, k) in program.funcs.iter_mut().zip(kept) {
        f.inline_calls = k;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::builder::*;
    use velt_vir::vir::{BinOp, Callee, Const, Function, Operand, Rvalue, Ty};

    /// `name(x) = x + 1 + 1 + …` with `adds` statements.
    fn adder(name: &str, adds: usize) -> Function {
        let mut fb = FuncBuilder::new(name, &[Ty::I64], Ty::I64, Linkage::Internal);
        let x = fb.param(0);
        let b = fb.block();
        for _ in 0..adds {
            fb.assign(b, x, bin(BinOp::Add, copy_local(x), int(1, Ty::I64)));
        }
        fb.ret(b, copy_local(x));
        fb.finish()
    }

    /// Exported `name` calling `callee` twice (an element's first poll and the join's), hinting
    /// it when `hint`.
    fn caller(name: &str, callee: FuncId, hint: bool) -> Function {
        let mut fb = FuncBuilder::export(name, &[], Ty::I64);
        let acc = fb.local(Ty::I64);
        let mut b = fb.block();
        fb.assign(b, acc, Rvalue::Use(int(0, Ty::I64)));
        for _ in 0..2 {
            b = fb.call(b, Callee::Func(callee), vec![copy_local(acc)], Some(acc));
        }
        fb.ret(b, copy_local(acc));
        let mut f = fb.finish();
        if hint {
            f.inline_calls = vec![callee];
        }
        f
    }

    /// The hints left after `settle` (with the inliner's `origins` of carried hints) and `check`,
    /// as the `Speed` pipeline runs them.
    fn hints_settled(
        p: &mut Program,
        origins: &FxHashMap<(FuncId, FuncId), Vec<FuncId>>,
    ) -> Vec<Vec<FuncId>> {
        settle(p, origins);
        check(p, true);
        p.funcs.iter().map(|f| f.inline_calls.clone()).collect()
    }

    fn hints_after_check(p: &mut Program) -> Vec<Vec<FuncId>> {
        hints_settled(p, &FxHashMap::default())
    }

    /// The child poll of an inline join: two calls from its parent, nothing else: kept.
    #[test]
    fn a_callee_only_its_hinting_caller_calls_keeps_the_hint() {
        let mut pb = ProgramBuilder::new();
        let child = pb.add(adder("child", 500));
        let parent = pb.add(caller("parent", child, true));
        let mut p = pb.finish();
        assert_eq!(hints_after_check(&mut p)[parent.0 as usize], [child]);
    }

    /// A second caller, a taken address, `@noInline` or a size past `ONCE_COST`: what one call
    /// site of it would not have been inlined at, so the hint goes.
    #[test]
    fn a_callee_one_site_would_not_take_loses_the_hint() {
        // Called from another function too.
        let mut pb = ProgramBuilder::new();
        let child = pb.add(adder("child", 500));
        let parent = pb.add(caller("parent", child, true));
        pb.add(caller("other", child, false));
        let mut p = pb.finish();
        assert!(hints_after_check(&mut p)[parent.0 as usize].is_empty());

        // Its address taken (a heap future's vtable, a function value).
        let mut pb = ProgramBuilder::new();
        let child = pb.add(adder("child", 500));
        let parent = pb.add(caller("parent", child, true));
        let mut fb = FuncBuilder::export("taker", &[], Ty::Ptr);
        let b = fb.block();
        fb.ret(b, Operand::Const(Const::Func(child), Ty::Ptr));
        pb.add(fb.finish());
        let mut p = pb.finish();
        assert!(hints_after_check(&mut p)[parent.0 as usize].is_empty());

        // `@noInline`.
        let mut pb = ProgramBuilder::new();
        let mut f = adder("child", 500);
        f.inline = Inline::Never;
        let child = pb.add(f);
        let parent = pb.add(caller("parent", child, true));
        let mut p = pb.finish();
        assert!(hints_after_check(&mut p)[parent.0 as usize].is_empty());

        // Larger than a single call site is inlined at.
        let mut pb = ProgramBuilder::new();
        let child = pb.add(adder("child", super::super::ONCE_COST as usize + 1));
        let parent = pb.add(caller("parent", child, true));
        let mut p = pb.finish();
        assert!(hints_after_check(&mut p)[parent.0 as usize].is_empty());
    }

    /// The hinting poll and a copy of it inlining put into its caller (#4381): both call the
    /// child and both hint it for one join (`outer`'s hint came from `parent`), so both keep
    /// it. A third caller that doesn't hint it drops it for all.
    #[test]
    fn a_join_and_its_inlined_copies_keep_the_hint() {
        let mut pb = ProgramBuilder::new();
        let child = pb.add(adder("child", 500));
        let parent = pb.add(caller("parent", child, true));
        let outer = pb.add(caller("outer", child, true));
        let mut p = pb.finish();
        let origins = FxHashMap::from_iter([((outer, child), vec![parent])]);
        let hints = hints_settled(&mut p, &origins);
        assert_eq!(hints[parent.0 as usize], [child]);
        assert_eq!(hints[outer.0 as usize], [child]);

        let mut pb = ProgramBuilder::new();
        let child = pb.add(adder("child", 500));
        let parent = pb.add(caller("parent", child, true));
        let outer = pb.add(caller("outer", child, true));
        pb.add(caller("other", child, false));
        let mut p = pb.finish();
        let origins = FxHashMap::from_iter([((outer, child), vec![parent])]);
        let hints = hints_settled(&mut p, &origins);
        assert!(hints[parent.0 as usize].is_empty());
        assert!(hints[outer.0 as usize].is_empty());
    }

    /// Two joins of one child in two functions (each `Promise.all`s it, #4381's review): every
    /// caller hints it, but no single site was ever what its calls are, so both drop the hint.
    /// So does one function holding copies of both joins.
    #[test]
    fn independent_joins_drop_the_hint() {
        let mut pb = ProgramBuilder::new();
        let child = pb.add(adder("child", 500));
        let a = pb.add(caller("a", child, true));
        let b = pb.add(caller("b", child, true));
        let mut p = pb.finish();
        let hints = hints_after_check(&mut p);
        assert!(hints[a.0 as usize].is_empty());
        assert!(hints[b.0 as usize].is_empty());

        // `a` and `b`, inlined into `main` and gone from its calls: only `main` calls the child.
        let mut pb = ProgramBuilder::new();
        let child = pb.add(adder("child", 500));
        let a = pb.add(adder("a", 1));
        let b = pb.add(adder("b", 1));
        let main = pb.add(caller("main", child, true));
        let mut p = pb.finish();
        let one = FxHashMap::from_iter([((main, child), vec![a])]);
        assert_eq!(
            hints_settled(&mut p.clone(), &one)[main.0 as usize],
            [child]
        );
        let two = FxHashMap::from_iter([((main, child), vec![a, b])]);
        assert!(hints_settled(&mut p, &two)[main.0 as usize].is_empty());
    }

    /// A function hinting itself (a recursive poll) loses the hint.
    #[test]
    fn a_self_hint_goes() {
        let mut pb = ProgramBuilder::new();
        let me = pb.reserve();
        let mut f = caller("me", me, true);
        f.linkage = Linkage::Internal;
        pb.set(me, f);
        let mut fb = FuncBuilder::export("main", &[], Ty::I64);
        let r = fb.local(Ty::I64);
        let b = fb.block();
        let b = fb.call(b, Callee::Func(me), vec![], Some(r));
        fb.ret(b, copy_local(r));
        pb.add(fb.finish());
        let mut p = pb.finish();
        assert!(hints_after_check(&mut p)[me.0 as usize].is_empty());
    }
}
