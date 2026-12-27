//! The control flow the pairing sees once each release goes straight to its decrement.

use super::*;

#[test]
fn a_cut_release_reaches_only_its_decrement() {
    // `bb0: if (c) bb1 else bb2; bb1: goto bb3; bb2: goto bb3; bb3: return`, with bb0 a
    // release whose decrement is bb2: bb1 (its freeing path) is out of reach, and bb3 is
    // reached from bb2 alone.
    let mut fb = FuncBuilder::export("f", &[Ty::Bool], Ty::Unit);
    let c = fb.param(0);
    let [b0, b1, b2, b3] = [(); 4].map(|_| fb.block());
    fb.branch(b0, c, b1, b2);
    fb.goto(b1, b3);
    fb.goto(b2, b3);
    fb.ret(b3, Operand::Const(Const::Unit, Ty::Unit));
    let func = fb.finish();
    let frees = Frees {
        funcs: vec![],
        returns: vec![],
        externs: vec![],
        glue: vec![],
        free: None,
        catches: false,
        disposes: false,
    };
    let usage = Usage::of(&func);
    let defs = single_defs(&func, &usage);
    let index = index::Index::of(&func);
    let cx = Cx {
        frees: &frees,
        func: &func,
        usage: &usage,
        defs: &defs,
        index: &index,
        counted: FxHashSet::default(),
    };
    let none = analysis::Cut::default();
    let all = cx.reachable(&none);
    assert_eq!(all, [true; 4]);
    assert_eq!(
        cx.preds(&none, &all),
        [vec![], vec![0], vec![0], vec![1, 2]]
    );
    let cut: analysis::Cut = [(0, b2)].into_iter().collect();
    let reach = cx.reachable(&cut);
    assert_eq!(reach, [true, false, true, true]);
    assert_eq!(cx.preds(&cut, &reach), [vec![], vec![], vec![0], vec![2]]);
}
