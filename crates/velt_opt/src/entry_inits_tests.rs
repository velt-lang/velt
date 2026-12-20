use super::*;
use crate::testkit::builder::*;
use velt_vir::vir::{Place, Rvalue, Ty};

fn zero(l: Local) -> Stmt {
    Stmt::Assign(Place::local(l), Rvalue::Use(int(0, Ty::I64)))
}

/// A poll function `(state, cx) -> u32` with three arms: `start` reads `a` and `b`, `resume`
/// reads only `b` and loops back to itself, `panic` reads nothing. Returns the function and
/// `([a, b, t], [start, resume, panic])`.
fn poll() -> (Function, [Local; 3], [BlockId; 3]) {
    let mut fb = FuncBuilder::internal("g$poll", &[Ty::Ptr, Ty::Ptr], Ty::U32);
    let s = fb.param(0);
    let (a, b, t) = (fb.local(Ty::I64), fb.local(Ty::I64), fb.local(Ty::U32));
    let c = fb.local(Ty::Bool);
    let (entry, start, resume, panic, again) =
        (fb.block(), fb.block(), fb.block(), fb.block(), fb.block());
    fb.assign(entry, t, Rvalue::Use(copy_place(deref(s, Ty::U32))));
    fb.term(
        entry,
        Terminator::Switch {
            value: copy_local(t),
            cases: vec![(0, start), (1, resume), (2, resume)],
            default: panic,
        },
    );
    fb.push(
        start,
        Stmt::Assign(deref(s, Ty::I64), Rvalue::Use(copy_local(a))),
    );
    fb.goto(start, resume);
    fb.push(
        resume,
        Stmt::Assign(deref(s, Ty::I64), Rvalue::Use(copy_local(b))),
    );
    fb.assign(resume, c, Rvalue::Use(boolean(true)));
    fb.branch(resume, c, again, panic);
    fb.goto(again, resume);
    fb.ret(panic, int(0, Ty::U32));
    let mut f = fb.finish();
    f.is_poll = true;
    (f, [a, b, t], [start, resume, panic])
}

/// The block the entry's switch sends tag `tag` to, and that block's statements.
fn arm(f: &Function, tag: i128) -> (BlockId, Vec<Stmt>) {
    let Terminator::Switch { cases, default, .. } = &f.blocks[0].term else {
        panic!("no dispatch: {:?}", f.blocks[0].term);
    };
    let b = cases
        .iter()
        .find(|(v, _)| *v == tag)
        .map_or(*default, |(_, b)| *b);
    (b, f.blocks[b.0 as usize].stmts.clone())
}

#[test]
fn a_poll_function_inits_each_local_on_the_arms_that_reach_it() {
    let (mut f, [a, b, _], [start, resume, panic]) = poll();
    add_entry_inits(&mut f, vec![zero(a), zero(b)], true);
    // Nothing more runs before the dispatch.
    assert_eq!(f.blocks[0].stmts.len(), 1);
    let (to_start, start_inits) = arm(&f, 0);
    assert_eq!(start_inits, vec![zero(a), zero(b)]);
    assert_eq!(f.blocks[to_start.0 as usize].term, Terminator::Goto(start));
    // A resume reaches only `b`, whichever tag sends it there; one init block for both tags.
    let (to_resume, resume_inits) = arm(&f, 1);
    assert_eq!(resume_inits, vec![zero(b)]);
    assert_eq!(arm(&f, 2).0, to_resume);
    assert_eq!(
        f.blocks[to_resume.0 as usize].term,
        Terminator::Goto(resume)
    );
    // The loop back to `resume` does not pass the inits again.
    assert_ne!(to_resume, resume);
    // An arm that names neither keeps its edge.
    assert_eq!(arm(&f, 7).0, panic);
}

#[test]
fn a_local_the_entry_block_names_is_initialized_there() {
    let (mut f, [a, _, t], _) = poll();
    add_entry_inits(&mut f, vec![zero(t), zero(a)], true);
    assert_eq!(f.blocks[0].stmts[0], zero(t));
    assert_eq!(arm(&f, 0).1, vec![zero(a)]);
}

#[test]
fn other_functions_init_at_the_start_of_the_entry_block() {
    let (mut f, [a, b, _], [start, ..]) = poll();
    f.is_poll = false;
    add_entry_inits(&mut f, vec![zero(a), zero(b)], true);
    assert_eq!(&f.blocks[0].stmts[..2], &[zero(a), zero(b)]);
    assert_eq!(arm(&f, 0).0, start);
}

#[test]
fn a_poll_whose_entry_is_a_loop_header_inits_before_it() {
    // Something jumps back to the dispatch: `fresh` moves the old entry, which then is no
    // dispatch of a fresh entry block, so the inits run once, before it.
    let (mut f, [a, _, _], _) = poll();
    let last = f.blocks.len() - 1;
    f.blocks[last].term = Terminator::Goto(BlockId(0));
    add_entry_inits(&mut f, vec![zero(a)], true);
    assert_eq!(f.blocks[0].stmts, vec![zero(a)]);
    assert!(matches!(f.blocks[0].term, Terminator::Goto(_)));
}

#[test]
fn an_init_that_reads_a_local_stays_in_the_entry_block() {
    // `b = a + 1` reads `a`: moved onto an arm where nothing names `a`, it would read `a`
    // unassigned. It stays, and so does the init of `a` it reads, before it; the constant init
    // of the third local still moves.
    let (mut f, [a, b, _], [start, ..]) = poll();
    let reads_a = Stmt::Assign(
        Place::local(b),
        bin(velt_vir::vir::BinOp::Add, copy_local(a), int(1, Ty::I64)),
    );
    let c = Local(f.locals.len() as u32 - 1);
    let zero_c = Stmt::Assign(Place::local(c), Rvalue::Use(boolean(false)));
    add_entry_inits(&mut f, vec![zero(a), reads_a.clone(), zero_c.clone()], true);
    assert_eq!(&f.blocks[0].stmts[..2], &[zero(a), reads_a]);
    let (to_start, inits) = arm(&f, 0);
    assert_eq!(inits, vec![zero_c]);
    assert_eq!(f.blocks[to_start.0 as usize].term, Terminator::Goto(start));
}

#[test]
fn every_init_of_a_local_moves_with_it() {
    // Two inits write fields of one local (an aggregate's zeros): both go to the arms that reach
    // it, not only the last.
    let (mut f, [a, b, _], _) = poll();
    let f0 = Stmt::Assign(field(a, 0), Rvalue::Use(int(0, Ty::I64)));
    let f1 = Stmt::Assign(field(a, 1), Rvalue::Use(int(0, Ty::I64)));
    add_entry_inits(&mut f, vec![f0.clone(), zero(b), f1.clone()], true);
    assert_eq!(arm(&f, 0).1, vec![f0, zero(b), f1]);
    assert_eq!(arm(&f, 1).1, vec![zero(b)]);
}
