//! Unit tests for `dead_ways` on hand-built VIR: a result and an error that share a register.

use super::*;
use velt_vir::vir::{BasicBlock, BlockId, Linkage, LocalDecl, Place, Terminator};

fn copy(l: u32) -> Operand {
    Operand::Copy(Place::local(Local(l)))
}

fn set_to(to: u32, from: u32) -> Stmt {
    Stmt::Assign(Place::local(Local(to)), Rvalue::Use(copy(from)))
}

fn block(stmts: Vec<Stmt>, term: Terminator) -> BasicBlock {
    BasicBlock { stmts, term }
}

/// `f(ok, text, error)`: `_3` is `text` on one way and `error` on the other, which returns it; the
/// first returns `_<then>`.
fn shared(then: u32) -> Function {
    let params = vec![Ty::Bool, Ty::Ptr, Ty::Ptr];
    let mut f = Function::new("f".into(), params, Ty::Ptr, Linkage::Internal);
    f.locals.push(LocalDecl::new(Ty::Ptr, None));
    let (then_, els) = (BlockId(1), BlockId(2));
    let cond = copy(0);
    f.blocks = vec![
        block(
            vec![],
            Terminator::Branch {
                cond,
                then: then_,
                els,
            },
        ),
        block(vec![set_to(3, 1)], Terminator::Return(copy(then))),
        block(vec![set_to(3, 2)], Terminator::Return(copy(3))),
    ];
    f
}

#[test]
fn a_copy_only_the_other_way_reads_goes() {
    let mut f = shared(1);
    assert!(run(&mut f));
    assert_eq!(f.blocks[1].stmts, vec![Stmt::Nop]);
    assert_eq!(f.blocks[2].stmts, vec![set_to(3, 2)]);
}

#[test]
fn a_copy_that_is_read_stays() {
    let mut f = shared(3);
    assert!(!run(&mut f));
    assert_eq!(f.blocks[1].stmts, vec![set_to(3, 1)]);
}

/// A loop: what one turn leaves in the register the next one reads.
#[test]
fn a_copy_the_next_turn_reads_stays() {
    let mut f = shared(1);
    f.blocks[1].term = Terminator::Goto(BlockId(0));
    f.blocks[0].stmts = vec![set_to(1, 3)];
    assert!(!run(&mut f));
}
