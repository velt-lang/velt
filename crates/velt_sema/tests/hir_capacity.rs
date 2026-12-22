//! A checked program's blocks hold no room beyond their statements: the HIR lives through
//! lowering, and a statement list grown one push at a time kept room for 4 or twice its length,
//! most of it unused (most blocks hold one or two statements, #5249).

mod common;

use common::hir_walk::func;
use common::programs::ok_src;
use velt_sema::hir::{Block, StmtKind};

/// Every block in `b`, `b` first, through `if` statements' branches.
fn blocks<'b>(b: &'b Block, out: &mut Vec<&'b Block>) {
    out.push(b);
    for s in &b.stmts {
        if let StmtKind::If { then, els, .. } = &s.kind {
            blocks(then, out);
            if let Some(e) = els {
                blocks(e, out);
            }
        }
    }
}

#[test]
fn a_checked_functions_blocks_have_no_room_beyond_their_statements() {
    let p = ok_src(
        "function g(a: i64) { console.log(a); }
         function f(a: i64) {
           g(a);
           if (a > 1) { g(2); } else g(3);
           if (a > 2) { g(4); g(5); g(6); }
         }
         function main() { f(1); }",
    );
    let mut all = vec![];
    blocks(&func(&p, "f").body.block, &mut all);
    assert!(
        all.len() >= 4,
        "expected the body and three branches, got {}",
        all.len()
    );
    for (i, b) in all.iter().enumerate() {
        assert_eq!(b.stmts.capacity(), b.stmts.len(), "block {i}");
    }
}
