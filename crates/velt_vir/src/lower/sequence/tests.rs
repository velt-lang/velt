//! Unit tests of what evaluating an expression may write (sequence.rs).

use super::{later_each_in, writes_local, written_local, Later, Written};
use velt_common::Span;
use velt_sema::hir::{Callee, DefId, Expr, ExprKind as H, Lit, LocalId, TyId, UseMode};

fn mk(kind: H) -> Expr {
    Expr {
        kind,
        ty: TyId(0),
        span: Span::default(),
    }
}

fn local() -> Expr {
    mk(H::Local(LocalId(0), UseMode::Borrow))
}

/// `xs[0]`.
fn element() -> Expr {
    mk(H::Index {
        base: Box::new(local()),
        index: Box::new(mk(H::Lit(Lit::Int(velt_common::U128::new(0))))),
        mode: UseMode::Borrow,
    })
}

#[test]
fn reads_write_no_local() {
    // `cmp(xs[b], xs[a])`: the second element read does not make the first one held.
    assert!(!writes_local(&element(), &|_| Written::Unknown));
    assert!(!writes_local(
        &mk(H::UnwrapSome(Box::new(element()), UseMode::Borrow)),
        &|_| Written::Unknown
    ));
    assert_eq!(
        later_each_in(&[element(), element()], &|_| Written::Unknown),
        vec![Later::default(); 2]
    );
}

#[test]
fn a_call_through_a_value_may_write_a_local() {
    let call = mk(H::Call {
        callee: Callee::Indirect(Box::new(local())),
        args: vec![],
    });
    assert!(writes_local(&call, &|_| Written::Unknown));
    assert!(Later::of(&call).any());
}

#[test]
fn a_new_writes_what_its_closures_may() {
    // `new Handler(() => other.n)`: the constructor may run the closure, which writes a
    // local only if it assigns one it captures.
    let new = mk(H::New {
        def: DefId(0),
        type_args: vec![].into(),
        args: vec![mk(H::Closure(DefId(1)))],
    });
    assert!(!writes_local(&new, &|_| Written::Nothing));
    assert!(writes_local(&new, &|_| Written::Unknown));
    assert!(Later::of(&new).locals);
}

#[test]
fn a_closure_writes_the_variable_it_assigns() {
    // `run(() => { k++; ... })`: only `k`, so a part read before it from another variable
    // needs no hold (literal_moves.rs).
    let k = LocalId(7);
    let call = mk(H::Call {
        callee: Callee::Def(DefId(0), vec![]),
        args: vec![mk(H::Closure(DefId(1)))],
    });
    let one = |_: DefId| Written::One(k);
    let later = Later::of_in(&call, &one);
    assert!(later.locals && later.may_write(k) && !later.may_write(LocalId(0)));
    let two = mk(H::Tuple(vec![call.clone(), mk(H::Closure(DefId(2)))]));
    let each = |d: DefId| Written::One(LocalId(d.0));
    assert_eq!(written_local(&two, &each), Written::Unknown);
}
