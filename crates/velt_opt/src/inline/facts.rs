//! What the inliner asks of a callee's body, noted once: a call is decided by its callee's size and
//! shape, and a function with a thousand callers was measured from end to end for each of them. It is
//! also all that is asked of a body that is put away (`crate::away`).

use velt_vir::vir::{Callee, FuncId, Function, Intrinsic, Program, Rvalue, Stmt, Terminator};

use super::error_exits::{cost_without_errors, only_throws};
use super::{cost, hot_cost, is_append, never_returns, LEAF_COST, SMALL_COST};

/// The facts of a function as its body is now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Facts {
    /// It has code here.
    pub(super) body: bool,
    /// Its [`never_returns`].
    pub(super) ends: bool,
    pub(super) cost: u64,
    /// Its [`cost_without_errors`].
    pub(super) size: u64,
    pub(super) hot_cost: u64,
    pub(super) only_throws: bool,
    /// Its [`is_leaf`], for the sizes at which that is asked.
    pub(super) leaf: bool,
}

/// The facts of a program's functions, noted when they are first asked for. They hold while the body
/// doesn't change, nor whether its callees return: in the inliner, once its visit is over and those of
/// its callees, which come before it.
#[derive(Default)]
pub(super) struct Noted(Vec<Option<Facts>>);

impl Noted {
    pub(super) fn of(&mut self, program: &Program, f: FuncId) -> Option<Facts> {
        let i = f.0 as usize;
        if let Some(Some(facts)) = self.0.get(i) {
            return Some(*facts);
        }
        let func = program.funcs.get(i)?;
        let ends = |g: FuncId| match self.0.get(g.0 as usize) {
            Some(Some(facts)) => facts.ends,
            _ => (program.funcs.get(g.0 as usize)).is_some_and(never_returns),
        };
        let size = cost_without_errors(program, func);
        let facts = Facts {
            body: !func.blocks.is_empty(),
            ends: never_returns(func),
            cost: cost(func),
            size,
            hot_cost: hot_cost(func),
            only_throws: only_throws(program, func),
            leaf: size > SMALL_COST && size <= LEAF_COST && is_leaf(program, func, &ends),
        };
        if self.0.len() <= i {
            self.0.resize(program.funcs.len(), None);
        }
        self.0[i] = Some(facts);
        Some(facts)
    }
}

/// Whether `func` calls nothing but functions that never return (`ends`: its checks' reports).
///
/// A math operation (`Intrinsic::Math`) counts as the call of its runtime function it was
/// lowered from before #1981, so this decides as it did then: taken as a leaf, a function like
/// `energy` in `bench/nbody.velt`, which divides by a `Math.sqrt`, is inlined into the caller
/// that holds the hot loop, which then runs 1% more instructions. Whether functions doing math
/// should be leaves is a decision of its own, to measure separately.
pub(super) fn is_leaf(program: &Program, func: &Function, ends: &dyn Fn(FuncId) -> bool) -> bool {
    leaf_unless(program, func, ends, |_| false)
}

/// [`is_leaf`], where a call of a function that returns is no obstacle when `goes(block)`: in
/// `wants`, a call its visit inlines, of a callee that is a leaf by then.
pub(super) fn leaf_unless(
    program: &Program,
    func: &Function,
    ends: &dyn Fn(FuncId) -> bool,
    goes: impl Fn(usize) -> bool,
) -> bool {
    let math = (func.blocks.iter().flat_map(|b| &b.stmts))
        .any(|s| matches!(s, Stmt::Assign(_, Rvalue::Intrinsic(Intrinsic::Math(_), _))));
    !math
        && func.blocks.iter().enumerate().all(|(bi, b)| match &b.term {
            Terminator::Call { callee, .. } => match callee {
                // An append at an array's length is the store's rare path: the function stays
                // a leaf, as it was when that store panicked (#4037).
                Callee::Func(f) => {
                    let g = program.funcs.get(f.0 as usize);
                    g.is_some_and(|g| ends(*f) || is_append(g)) || goes(bi)
                }
                Callee::Extern(e) => program
                    .externs
                    .get(e.0 as usize)
                    .is_some_and(|e| e.noreturn),
                Callee::Ptr(_) => false,
            },
            _ => true,
        })
}
