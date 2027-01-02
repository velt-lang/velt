//! The frozen test of an array (or object) written in a loop is made once, in front of the loop
//! (#3513).
//!
//! In a program that freezes values of a type, sema tests the value's frozen mark before each
//! write of that type (`bitand (*(p - 8) as u64), RC_FROZEN`, velt_vir `frozen_mark.rs`). In a
//! loop of element stores that test reads the count word on every iteration; LLVM can't keep it
//! out of the loop when the loop also calls something (an array's growth on `xs[xs.length] = v`
//! or `push`), so the loop is neither unswitched nor vectorized.
//!
//! The mark is bit 60 of the count word, and only a store that sets it changes it:
//! `Object.freeze`'s `bitor` with `RC_FROZEN` (and the transfer glue's copy of the bit). A
//! retain or release adds or subtracts 1 and keeps the bit (a count never reaches 2^60), and the
//! runtime never touches it (rt_abi.md "Counted objects"). So in a loop that calls no function
//! of the program (only the runtime's externs) and has no `bitor` with `RC_FROZEN`, a test of
//! `p`'s mark where the loop doesn't assign `p` reads the same bit on every iteration: it is
//! read once in front of the loop (after a null test of `p`, for a loop entered where `p` was
//! not yet set) and the loop tests the local.
//!
//! `p` must hold the object on every way into the loop: it is a parameter, or assigned only
//! outside the loop, at one place that dominates the loop's head. A local holds an owned,
//! counted or borrowed reference, which sema keeps alive while any later use of it may run, so
//! the object's count word can be read in front of the loop (as for `invariant_reads`).

use velt_vir::vir::{
    BinOp, BlockId, Callee, Const, Function, Local, LocalDecl, Operand, Place, Proj, Rvalue, Stmt,
    Terminator, Ty,
};

use crate::invariant_reads::natural_loops;
use crate::map_probe::region::{predecessors, Dominators};
use crate::noalias::add_block;
use crate::visit::successors_mut;

/// The frozen mark (velt_vir `frozen_mark.rs`).
pub(crate) const RC_FROZEN: i128 = 1 << 60;

/// The start of the symbols of std/lang/hooks/frozen.velt's functions (velt_vir mangling).
const FROZEN_HOOKS: &str = "_V3stdP4langP5hooksP6frozenN";

/// velt_vir's array glue that keeps every mark (lower/array/builtins.rs): an array's growth
/// (reallocates its buffer, writes its header) and the length panic; with the bounds panics
/// (`_Goob*`), which never return.
const MARK_KEEPING_GLUE: [&str; 2] = ["_Garray_grow", "_Garray_too_long"];

/// A frozen test in `func`: block, statement, the pointer `p` whose count word it reads.
pub(crate) struct Test {
    pub(crate) block: usize,
    pub(crate) stmt: usize,
    pub(crate) object: Local,
}

/// The functions a loop may call and still keep every frozen mark: the heap wrappers
/// (`velt_vir::heap`), which an array's growth calls (they allocate and move element buffers and
/// never touch a count word), and the errors of a write to a frozen value
/// (std/lang/hooks/frozen.velt), which make a `TypeError` and freeze nothing, the array glue of
/// [`MARK_KEEPING_GLUE`], and the appends at an array's length (`append_versions`), a store's
/// rare path: they write the header they are given and the array's elements, never a count word.
pub(crate) fn mark_keeping(program: &velt_vir::vir::Program) -> Vec<bool> {
    program
        .funcs
        .iter()
        .map(|f| {
            f.symbol == velt_vir::heap::ALLOC_WRAPPER
                || f.symbol == velt_vir::heap::REALLOC_WRAPPER
                || f.symbol.starts_with(FROZEN_HOOKS)
                || MARK_KEEPING_GLUE.contains(&f.symbol.as_str())
                || f.symbol.starts_with("_Goob")
                || crate::inline::is_append(f)
        })
        .collect()
}

/// Hoist the frozen tests of `func`'s loops; returns whether anything changed. `keeps`: per
/// function of the program, whether a call of it keeps every mark ([`mark_keeping`]).
pub(crate) fn run(keeps: &[bool], func: &mut Function) -> bool {
    let tests = find_tests(func);
    if tests.is_empty() {
        return false;
    }
    let preds = predecessors(func);
    let doms = Dominators::new(func, &preds);
    let Some(mut loops) = natural_loops(func, &preds, &doms) else {
        return false;
    };
    // Outermost first: a test leaves the largest loop it can.
    loops.sort_by_key(|lp| std::cmp::Reverse(lp.size));
    let defs = assignments(func);
    let mut done = vec![false; tests.len()];
    let mut changed = false;
    for lp in &loops {
        if !quiet(keeps, func, &lp.body) {
            continue;
        }
        let mine: Vec<usize> = (0..tests.len())
            .filter(|&i| !done[i] && lp.body[tests[i].block])
            .filter(|&i| {
                let p = tests[i].object;
                let params = func.params.len() as u32;
                let defs = &defs[p.0 as usize];
                // Assigned only outside the loop, and on every way into it (module docs).
                !defs.iter().any(|&b| b == usize::MAX || lp.body[b])
                    && (p.0 < params || defs.iter().any(|&b| doms.dominates(b, lp.head)))
            })
            .collect();
        if mine.is_empty() {
            continue;
        }
        hoist(func, lp.head, &lp.body, &tests, &mine);
        for i in mine {
            done[i] = true;
        }
        changed = true;
    }
    // Then a test another test of the same object dominates, with nothing between that sets a
    // mark, reads what that one read.
    crate::frozen_reuse::reuse(keeps, func) || changed
}

/// Does a statement of `stmts[from..to]` set a frozen mark ([`sets_mark`])?
pub(crate) fn stmts_mark(stmts: &[Stmt], from: usize, to: usize) -> bool {
    let to = to.min(stmts.len());
    stmts
        .get(from..to)
        .is_some_and(|s| s.iter().any(|s| matches!(s, Stmt::Assign(_, Rvalue::Binary(BinOp::BitOr, a, b)) if sets_mark(a) || sets_mark(b))))
}

/// May a `bitor` with operand `o` set a frozen mark? The literal `RC_FROZEN` (`Object.freeze`),
/// or a word read from memory (the transfer glue's `bitor (*count), bit`, velt_vir
/// `copy_frozen_mark`, whose bit is computed).
fn sets_mark(o: &Operand) -> bool {
    match o {
        Operand::Const(Const::Int(v), _) => v.get() & RC_FROZEN != 0,
        Operand::Copy(p) => p.proj.iter().any(|p| matches!(p, Proj::Deref(_))),
        _ => false,
    }
}

/// Does terminator `t` keep every mark: no call, or a call of an extern or of a function that
/// keeps them (`keeps`)?
pub(crate) fn term_keeps(keeps: &[bool], t: &Terminator) -> bool {
    match t {
        Terminator::Call {
            callee: Callee::Func(f),
            ..
        } => keeps.get(f.0 as usize) == Some(&true),
        Terminator::Call {
            callee: Callee::Ptr(_),
            ..
        } => false,
        _ => true,
    }
}

/// The frozen tests: `x = bitand (*q as u64), RC_FROZEN` where `q`'s one assignment in `func` is
/// `q = ptradd p, -8` of a local `p`.
pub(crate) fn find_tests(func: &Function) -> Vec<Test> {
    let n = func.locals.len();
    let mut offset_of: Vec<Option<Local>> = vec![None; n];
    // Per local: its assignments other than `q = ptradd p, -8` of the one `p` (a block that
    // `append_versions` copied assigns it again, the same way), plus one for the first of those.
    let mut count = vec![0u32; n];
    for block in &func.blocks {
        for stmt in &block.stmts {
            if let Stmt::Assign(place, rv) = stmt {
                let d = place.local.0 as usize;
                let offset = match (place.proj.is_empty(), rv) {
                    (
                        true,
                        Rvalue::Binary(
                            BinOp::PtrAdd,
                            Operand::Copy(base),
                            Operand::Const(Const::Int(by), _),
                        ),
                    ) if base.proj.is_empty() && by.get() == -8 => Some(base.local),
                    _ => None,
                };
                match (offset, offset_of[d]) {
                    (Some(b), Some(seen)) if b == seen => {}
                    (Some(b), None) if count[d] == 0 => {
                        offset_of[d] = Some(b);
                        count[d] = 1;
                    }
                    _ => count[d] += 2,
                }
            }
        }
        if let Terminator::Call { dest: Some(d), .. } = &block.term {
            count[d.local.0 as usize] += 1;
        }
    }
    let mut out = vec![];
    for (bi, block) in func.blocks.iter().enumerate() {
        for (si, stmt) in block.stmts.iter().enumerate() {
            let Stmt::Assign(place, rv) = stmt else {
                continue;
            };
            let Rvalue::Binary(
                BinOp::BitAnd,
                Operand::Copy(q),
                Operand::Const(Const::Int(bit), Ty::U64),
            ) = rv
            else {
                continue;
            };
            if bit.get() != RC_FROZEN {
                continue;
            }
            let (true, [Proj::Deref(Ty::U64)]) = (place.proj.is_empty(), q.proj.as_slice()) else {
                continue;
            };
            let ql = q.local.0 as usize;
            if let (1, Some(object)) = (count[ql], offset_of[ql]) {
                out.push(Test {
                    block: bi,
                    stmt: si,
                    object,
                });
            }
        }
    }
    out
}

/// Per local: the blocks that assign it (a block once per assignment). A store through the
/// local (`(*p).len = n`) assigns the memory it points at, not the local; a local whose address
/// is taken counts as assigned everywhere (`usize::MAX`).
pub(crate) fn assignments(func: &Function) -> Vec<Vec<usize>> {
    let mut defs = vec![vec![]; func.locals.len()];
    for (bi, block) in func.blocks.iter().enumerate() {
        for stmt in &block.stmts {
            if let Stmt::Assign(place, rv) = stmt {
                if place.proj.is_empty() {
                    defs[place.local.0 as usize].push(bi);
                } else if !place.proj.iter().any(|p| matches!(p, Proj::Deref(_))) {
                    // A field of the local itself.
                    defs[place.local.0 as usize].push(bi);
                }
                if let Rvalue::AddrOf(p) = rv {
                    defs[p.local.0 as usize].push(usize::MAX);
                }
            }
        }
        if let Terminator::Call { dest: Some(d), .. } = &block.term {
            if !d.proj.iter().any(|p| matches!(p, Proj::Deref(_))) {
                defs[d.local.0 as usize].push(bi);
            }
        }
    }
    defs
}

/// Does nothing in the loop `body` set a frozen mark: no call but the runtime's externs and the
/// heap wrappers (`keeps`), and no `bitor` with `RC_FROZEN` (module docs)?
fn quiet(keeps: &[bool], func: &Function, body: &[bool]) -> bool {
    func.blocks.iter().enumerate().all(|(bi, block)| {
        // Blocks added in front of another loop come after `body`'s: outside this one.
        if body.get(bi) != Some(&true) {
            return true;
        }
        let marks = stmts_mark(&block.stmts, 0, usize::MAX);
        let calls = match &block.term {
            Terminator::Call {
                callee: Callee::Func(f),
                ..
            } => keeps.get(f.0 as usize) != Some(&true),
            Terminator::Call {
                callee: Callee::Ptr(_),
                ..
            } => true,
            _ => false,
        };
        !marks && !calls
    })
}

/// Read the marks of the tests `mine` in front of the loop with head `head`: every edge into the
/// head from outside goes through the reads first; each test in the loop then copies its local.
fn hoist(func: &mut Function, head: usize, body: &[bool], tests: &[Test], mine: &[usize]) {
    let head_id = BlockId(head as u32);
    let mut next = head_id;
    let mut zeros = vec![];
    for &i in mine.iter().rev() {
        let t = &tests[i];
        let bit = Local(func.locals.len() as u32);
        func.locals.push(LocalDecl::new(Ty::U64, None));
        let count = Local(func.locals.len() as u32);
        func.locals.push(LocalDecl::new(Ty::Ptr, None));
        let nonnull = Local(func.locals.len() as u32);
        func.locals.push(LocalDecl::new(Ty::Bool, None));
        zeros.push(Stmt::Assign(
            Place::local(bit),
            Rvalue::Use(Operand::Const(Const::int(0), Ty::U64)),
        ));
        let object = Operand::Copy(Place::local(t.object));
        let read = add_block(
            func,
            vec![
                Stmt::Assign(
                    Place::local(count),
                    Rvalue::Binary(
                        BinOp::PtrAdd,
                        object.clone(),
                        Operand::Const(Const::int(-8), Ty::I64),
                    ),
                ),
                Stmt::Assign(
                    Place::local(bit),
                    Rvalue::Binary(
                        BinOp::BitAnd,
                        Operand::Copy(Place {
                            local: count,
                            proj: [Proj::Deref(Ty::U64)].into(),
                        }),
                        Operand::Const(Const::int(RC_FROZEN), Ty::U64),
                    ),
                ),
            ],
            Terminator::Goto(next),
        );
        next = add_block(
            func,
            vec![Stmt::Assign(
                Place::local(nonnull),
                Rvalue::Binary(BinOp::Ne, object, Operand::Const(Const::int(0), Ty::Ptr)),
            )],
            Terminator::Branch {
                cond: Operand::Copy(Place::local(nonnull)),
                then: read,
                els: next,
            },
        );
        // The test in the loop reads the local.
        if let Stmt::Assign(_, rv) = &mut func.blocks[t.block].stmts[t.stmt] {
            *rv = Rvalue::Use(Operand::Copy(Place::local(bit)));
        }
    }
    let first = add_block(func, zeros, Terminator::Goto(next));
    // The blocks added come after `body`'s; none of them jumps to the head from inside.
    for (bi, &inside) in body.iter().enumerate() {
        if inside {
            continue;
        }
        successors_mut(&mut func.blocks[bi].term, &mut |t| {
            if *t == head_id {
                *t = first;
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use velt_vir::vir::BasicBlock;

    fn local(ty: Ty) -> LocalDecl {
        LocalDecl::new(ty, None)
    }

    /// `p` (param 0), a loop `while (i < n) { if (frozen(p)) return; i += 1 }`, optionally with a
    /// call of a program function or a `bitor` with the mark in the loop.
    fn looped(extra: Option<Terminator>, mark: bool) -> Function {
        let mut f = Function::new(
            "f".to_string(),
            vec![Ty::Ptr, Ty::U64],
            Ty::Unit,
            velt_vir::vir::Linkage::Internal,
        );
        // _2 i, _3 q, _4 bit, _5 frozen, _6 less
        for ty in [Ty::U64, Ty::Ptr, Ty::U64, Ty::Bool, Ty::Bool] {
            f.locals.push(local(ty));
        }
        let c = |v: i128, t: Ty| Operand::Const(Const::int(v), t);
        let cp = |l: u32| Operand::Copy(Place::local(Local(l)));
        let mut body = vec![
            Stmt::Assign(
                Place::local(Local(3)),
                Rvalue::Binary(BinOp::PtrAdd, cp(0), c(-8, Ty::I64)),
            ),
            Stmt::Assign(
                Place::local(Local(4)),
                Rvalue::Binary(
                    BinOp::BitAnd,
                    Operand::Copy(Place {
                        local: Local(3),
                        proj: [Proj::Deref(Ty::U64)].into(),
                    }),
                    c(RC_FROZEN, Ty::U64),
                ),
            ),
            Stmt::Assign(
                Place::local(Local(5)),
                Rvalue::Binary(BinOp::Ne, cp(4), c(0, Ty::U64)),
            ),
        ];
        if mark {
            body.push(Stmt::Assign(
                Place::local(Local(2)),
                Rvalue::Binary(BinOp::BitOr, cp(2), c(RC_FROZEN, Ty::U64)),
            ));
        }
        f.blocks = vec![
            // bb0: i = 0
            BasicBlock {
                stmts: vec![Stmt::Assign(
                    Place::local(Local(2)),
                    Rvalue::Use(c(0, Ty::U64)),
                )],
                term: Terminator::Goto(BlockId(1)),
            },
            // bb1: head
            BasicBlock {
                stmts: vec![Stmt::Assign(
                    Place::local(Local(6)),
                    Rvalue::Binary(BinOp::Lt, cp(2), cp(1)),
                )],
                term: Terminator::Branch {
                    cond: cp(6),
                    then: BlockId(2),
                    els: BlockId(4),
                },
            },
            // bb2: the test
            BasicBlock {
                stmts: body,
                term: Terminator::Branch {
                    cond: cp(5),
                    then: BlockId(4),
                    els: BlockId(3),
                },
            },
            // bb3: i += 1 (or a call first)
            BasicBlock {
                stmts: vec![Stmt::Assign(
                    Place::local(Local(2)),
                    Rvalue::Binary(BinOp::Add, cp(2), c(1, Ty::U64)),
                )],
                term: extra.unwrap_or(Terminator::Goto(BlockId(1))),
            },
            BasicBlock {
                stmts: vec![],
                term: Terminator::Return(Operand::Const(Const::Unit, Ty::Unit)),
            },
        ];
        f
    }

    /// Is the test of block 2 still a read of the count word?
    fn reads_in_loop(f: &Function) -> bool {
        matches!(
            &f.blocks[2].stmts[1],
            Stmt::Assign(_, Rvalue::Binary(BinOp::BitAnd, _, _))
        )
    }

    #[test]
    fn a_test_leaves_a_loop_that_sets_no_mark() {
        let mut f = looped(None, false);
        assert!(run(&[], &mut f));
        assert!(!reads_in_loop(&f));
        // The entry goes through the read in front of the loop.
        assert!(!matches!(f.blocks[0].term, Terminator::Goto(BlockId(1))));
    }

    #[test]
    fn a_call_of_the_program_keeps_the_test_in_the_loop() {
        let call = Terminator::Call {
            callee: Callee::Func(velt_vir::vir::FuncId(0)),
            args: vec![],
            dest: None,
            next: BlockId(1),
            unwind: None,
        };
        let mut f = looped(Some(call), false);
        assert!(!run(&[], &mut f));
        assert!(reads_in_loop(&f));
    }

    #[test]
    fn a_call_of_an_append_keeps_every_mark() {
        // `xs[i] = v` at the length calls `_Garray_append_<T>` (#4037): it writes the header
        // and the elements it is given, never a count word, so the test still leaves the loop.
        let call = Terminator::Call {
            callee: Callee::Func(velt_vir::vir::FuncId(0)),
            args: vec![],
            dest: None,
            next: BlockId(1),
            unwind: None,
        };
        let mut program = velt_vir::vir::Program::default();
        for symbol in [
            format!("{}t", velt_vir::ARRAY_APPEND_PREFIX),
            "g".to_string(),
        ] {
            let f = Function::new(symbol, vec![], Ty::Unit, velt_vir::vir::Linkage::Internal);
            program.funcs.push(f);
        }
        let keeps = mark_keeping(&program);
        assert_eq!(keeps, [true, false]);
        let mut f = looped(Some(call), false);
        assert!(run(&keeps, &mut f));
        assert!(!reads_in_loop(&f));
    }

    #[test]
    fn an_address_assigned_again_the_same_way_still_lets_the_test_out() {
        // A block `append_versions` copied assigns the test's address again: `q = ptradd p, -8`
        // twice is still one address of `p`'s count word; another assignment of `q` is not.
        let (q, p) = (
            Place::local(Local(3)),
            Operand::Copy(Place::local(Local(0))),
        );
        let offset = |base: Operand| {
            let minus8 = Operand::Const(Const::int(-8), Ty::I64);
            Stmt::Assign(q.clone(), Rvalue::Binary(BinOp::PtrAdd, base, minus8))
        };
        let mut f = looped(None, false);
        f.blocks[0].stmts.push(offset(p.clone()));
        assert!(run(&[], &mut f));
        assert!(!reads_in_loop(&f));
        let mut f = looped(None, false);
        f.blocks[0]
            .stmts
            .push(offset(Operand::Const(Const::int(64), Ty::Ptr)));
        assert!(!run(&[], &mut f));
    }

    #[test]
    fn a_mark_set_in_the_loop_keeps_the_test_there() {
        let mut f = looped(None, true);
        assert!(!run(&[], &mut f));
        assert!(reads_in_loop(&f));
    }

    /// `p` (param 0): two frozen tests of it, in bb0 and bb1, with `between` as bb0's
    /// terminator (a `Goto(bb1)` or a call continuing there) and a `bitor` with the mark in
    /// bb0 after the first test when `mark`.
    fn two_tests(between: Option<Terminator>, mark: bool) -> Function {
        let mut f = Function::new(
            "g".to_string(),
            vec![Ty::Ptr],
            Ty::Unit,
            velt_vir::vir::Linkage::Internal,
        );
        // _1 q1, _2 bit1, _3 q2, _4 bit2, _5 scratch
        for ty in [Ty::Ptr, Ty::U64, Ty::Ptr, Ty::U64, Ty::U64] {
            f.locals.push(local(ty));
        }
        let c = |v: i128, t: Ty| Operand::Const(Const::int(v), t);
        let cp = |l: u32| Operand::Copy(Place::local(Local(l)));
        let test = |q: u32, bit: u32| {
            vec![
                Stmt::Assign(
                    Place::local(Local(q)),
                    Rvalue::Binary(BinOp::PtrAdd, cp(0), c(-8, Ty::I64)),
                ),
                Stmt::Assign(
                    Place::local(Local(bit)),
                    Rvalue::Binary(
                        BinOp::BitAnd,
                        Operand::Copy(Place {
                            local: Local(q),
                            proj: [Proj::Deref(Ty::U64)].into(),
                        }),
                        c(RC_FROZEN, Ty::U64),
                    ),
                ),
            ]
        };
        let mut first = test(1, 2);
        if mark {
            first.push(Stmt::Assign(
                Place::local(Local(5)),
                Rvalue::Binary(BinOp::BitOr, cp(5), c(RC_FROZEN, Ty::U64)),
            ));
        }
        f.blocks = vec![
            BasicBlock {
                stmts: first,
                term: between.unwrap_or(Terminator::Goto(BlockId(1))),
            },
            BasicBlock {
                stmts: test(3, 4),
                term: Terminator::Return(Operand::Const(Const::Unit, Ty::Unit)),
            },
        ];
        f
    }

    /// Does the second test copy the first's bit?
    fn reused(f: &Function) -> bool {
        matches!(
            &f.blocks[1].stmts[1],
            Stmt::Assign(_, Rvalue::Use(Operand::Copy(p))) if p.local == Local(2)
        )
    }

    #[test]
    fn a_second_test_of_one_object_reads_the_first_ones_bit() {
        let mut f = two_tests(None, false);
        assert!(run(&[], &mut f));
        assert!(reused(&f));
    }

    #[test]
    fn a_call_of_the_program_between_keeps_the_second_test() {
        let call = |f: u32| Terminator::Call {
            callee: Callee::Func(velt_vir::vir::FuncId(f)),
            args: vec![],
            dest: None,
            next: BlockId(1),
            unwind: None,
        };
        let mut f = two_tests(Some(call(0)), false);
        assert!(!run(&[false], &mut f));
        assert!(!reused(&f));
        // A function that keeps every mark (the heap wrappers, array growth) is no obstacle.
        let mut f = two_tests(Some(call(0)), false);
        assert!(run(&[true], &mut f));
        assert!(reused(&f));
    }

    #[test]
    fn a_mark_set_between_keeps_the_second_test() {
        let mut f = two_tests(None, true);
        assert!(!run(&[], &mut f));
        assert!(!reused(&f));
    }
}
