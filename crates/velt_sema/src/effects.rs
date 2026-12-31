//! What evaluating an expression may do to memory, for the stages that order a read of a place
//! against a later operand: sema hoists the current value of `rows[0].out += f()`, VIR lowering
//! forms an element's address again after `xs[0] += grow(xs)` (#580). One predicate, so both
//! stages agree on which right-hand sides need it.

use crate::hir::{self, ExprKind as H, UseMode};

/// Can evaluating `e` run code that changes memory: an assignment, a call that is not an
/// intrinsic, `new`, `await`, or an intrinsic that is handed a place to modify or move
/// (`xs.pop()`)? Then an address into an array computed before `e` may be stale after it.
/// Conservative: anything else but reads, literals and arithmetic counts.
pub fn may_change_memory(e: &hir::Expr) -> bool {
    if let Some(wrap) = routed_wrap(e) {
        return may_change_memory(wrap);
    }
    match &e.kind {
        H::Lit(_) | H::Local(..) | H::Global(_) | H::FnRef(..) => false,
        H::Unary { expr: x, .. }
        | H::Cast(x)
        | H::WrapSome(x)
        | H::Upcast(x)
        | H::Downcast(x)
        | H::UnwrapSome(x, _)
        | H::UnwrapVariant { expr: x, .. }
        | H::Field { base: x, .. } => may_change_memory(x),
        H::Index { base, index, .. } => may_change_memory(base) || may_change_memory(index),
        H::Binary { lhs, rhs, .. } | H::Logical { lhs, rhs, .. } => {
            may_change_memory(lhs) || may_change_memory(rhs)
        }
        H::If { cond, then, els } => {
            may_change_memory(cond) || may_change_memory(then) || may_change_memory(els)
        }
        H::Call {
            callee: hir::Callee::Intrinsic(i),
            args,
        } => runs_user_code(*i) || args.iter().any(|a| may_change_memory(a) || writes_place(a)),
        // A `match` only reads its scrutinee to pick an arm (a literal union read as a `string`
        // is one, with a literal per arm, #3334); what its parts do is what it does.
        H::Match { scrutinee, arms } => {
            may_change_memory(scrutinee)
                || arms.iter().any(|a| {
                    a.guard.as_deref().is_some_and(may_change_memory) || may_change_memory(&a.body)
                })
        }
        _ => true,
    }
}

/// The plain wrap of `e` when `e` is a value of a type parameter wrapped into a union member or
/// an option and routed by its value at a dynamic instantiation (sema `param_member.rs`):
/// `HoldsDynamic(_) ? <routing> : <wrap>`. The routing only reads the value (and moves it where
/// the wrap does), so what evaluating `e` can do is what the wrap can.
pub fn routed_wrap(e: &hir::Expr) -> Option<&hir::Expr> {
    let H::If { cond, els, .. } = &e.kind else {
        return None;
    };
    let fixed = matches!(
        cond.kind,
        H::Call {
            callee: hir::Callee::Intrinsic(hir::Intrinsic::HoldsDynamic),
            ..
        }
    );
    let wrap = matches!(els.kind, H::Variant { .. } | H::WrapSome(_));
    (fixed && wrap).then_some(&**els)
}

/// Does intrinsic `i` run user code itself (a method, getter or function it finds at run
/// time), which may change any memory whatever its arguments are? Every `any` member access
/// does: `o.grow()`, `o.g` with a getter, `xs[0]` (a future index hook), `f(x)`, `o.s = v`
/// with a setter. A new
/// intrinsic that can run user code belongs here.
pub fn runs_user_code(i: hir::Intrinsic) -> bool {
    use hir::Intrinsic as I;
    matches!(
        i,
        I::AnyGet
            | I::AnyIndex
            | I::AnyCall
            | I::AnyApply
            | I::AnyApplyThis
            | I::AnySet
            | I::AnySetIndex
            | I::AnyHas
            | I::AnyDelete
            | I::AnyReflectValue
            | I::AnyReflectHook
            // Whoever asks a waiting generator for its next value runs meanwhile, and a generator
            // asked for one runs.
            | I::Yield
            | I::YieldNow
            | I::YieldDelegate
            | I::GeneratorResume
            | I::GeneratorResumeWith
            | I::GeneratorThrow
            | I::GeneratorReturn
            | I::AsyncGeneratorResume
            | I::AsyncGeneratorReturn
            | I::AsyncGeneratorDispose
            | I::GeneratorDispose
    )
}

/// Is `a` a place passed to modify or move it (an intrinsic argument like `pop`'s receiver)?
pub fn writes_place(a: &hir::Expr) -> bool {
    let mode = match &a.kind {
        H::Local(_, m) | H::Field { mode: m, .. } | H::Index { mode: m, .. } => *m,
        H::UnwrapSome(_, m) | H::UnwrapVariant { mode: m, .. } => *m,
        _ => return false,
    };
    matches!(mode, UseMode::BorrowMut | UseMode::Move)
}

#[cfg(test)]
mod tests {
    use super::may_change_memory;
    use crate::hir::UseMode;
    use crate::hir::{BinOp, Callee, DefId, Expr, ExprKind as H, Intrinsic, Lit, LocalId, TyId};
    use velt_common::Span;

    fn mk(kind: H) -> Expr {
        Expr {
            kind,
            ty: TyId(0),
            span: Span::default(),
        }
    }

    fn local(mode: UseMode) -> Expr {
        mk(H::Local(LocalId(0), mode))
    }

    /// `xs[0]`, read with `mode`.
    fn element(mode: UseMode) -> Expr {
        mk(H::Index {
            base: Box::new(local(UseMode::Borrow)),
            index: Box::new(mk(H::Lit(Lit::Int(velt_common::U128::new(0))))),
            mode,
        })
    }

    fn intrinsic(i: Intrinsic, args: Vec<Expr>) -> Expr {
        mk(H::Call {
            callee: Callee::Intrinsic(i),
            args,
        })
    }

    #[test]
    fn reads_and_arithmetic_change_nothing() {
        let sum = mk(H::Binary {
            op: BinOp::Add,
            lhs: Box::new(element(UseMode::Copy)),
            rhs: Box::new(mk(H::Lit(Lit::Float(1.0)))),
        });
        assert!(!may_change_memory(&sum));
        assert!(!may_change_memory(&intrinsic(
            Intrinsic::ArrayLen,
            vec![local(UseMode::Borrow)]
        )));
    }

    #[test]
    fn an_intrinsic_handed_a_place_to_modify_changes_memory() {
        // `xs.pop()`: the receiver is borrowed mutably.
        let pop = intrinsic(Intrinsic::ArrayPop, vec![local(UseMode::BorrowMut)]);
        assert!(may_change_memory(&pop));
        // Moving an element out of its place changes the place too.
        let moved = intrinsic(Intrinsic::ArrayLen, vec![element(UseMode::Move)]);
        assert!(may_change_memory(&moved));
    }

    #[test]
    fn a_call_to_a_function_or_getter_changes_memory() {
        // A getter is a call of its `Def::Fn` (`p.x` with `get x()`).
        let getter = mk(H::Call {
            callee: Callee::Def(DefId(1), vec![]),
            args: vec![local(UseMode::Borrow)],
        });
        assert!(may_change_memory(&getter));
        // An argument that runs code counts inside an intrinsic as well.
        let len = intrinsic(Intrinsic::ArrayLen, vec![getter]);
        assert!(may_change_memory(&len));
    }

    #[test]
    fn a_member_access_through_any_changes_memory() {
        // `o.grow()` / `o.g` / `o[0]` / `f()` on an `any` run whatever the value holds.
        for i in [
            Intrinsic::AnyGet,
            Intrinsic::AnyIndex,
            Intrinsic::AnyCall,
            Intrinsic::AnyApply,
            Intrinsic::AnySet,
            Intrinsic::AnySetIndex,
            // `key in p` runs a proxy's `has` trap.
            Intrinsic::AnyHas,
        ] {
            assert!(may_change_memory(&intrinsic(
                i,
                vec![local(UseMode::Borrow)]
            )));
        }
        // Reading what an `any` is runs nothing.
        for i in [Intrinsic::AnyTypeof, Intrinsic::AnyIsArray] {
            assert!(!may_change_memory(&intrinsic(
                i,
                vec![local(UseMode::Borrow)]
            )));
        }
    }

    /// `match (x) { A => <body>, _ => 1 }`.
    fn match_of(body: Expr) -> Expr {
        use crate::hir::{Arm, Pat, PatKind};
        let pat = |kind| Pat {
            kind,
            ty: TyId(0),
            span: Span::default(),
        };
        let arm = |kind, body| Arm {
            pat: pat(kind),
            guard: None,
            body,
        };
        mk(H::Match {
            scrutinee: Box::new(local(UseMode::Borrow)),
            arms: vec![
                arm(
                    PatKind::Variant {
                        def: DefId(1),
                        variant: 0,
                        args: vec![],
                    },
                    body,
                ),
                arm(
                    PatKind::Wildcard,
                    mk(H::Lit(Lit::Int(velt_common::U128::new(1)))),
                ),
            ],
        })
    }

    #[test]
    fn a_match_changes_what_its_parts_change() {
        // A literal union read as a `string` (#3334): a literal per arm.
        assert!(!may_change_memory(&match_of(mk(H::Lit(Lit::Int(
            velt_common::U128::new(0)
        ))))));
        let call = mk(H::Call {
            callee: Callee::Def(DefId(2), vec![]),
            args: vec![],
        });
        assert!(may_change_memory(&match_of(call)));
    }

    #[test]
    fn closures_and_await_change_memory() {
        let through_value = mk(H::Call {
            callee: Callee::Indirect(Box::new(local(UseMode::Borrow))),
            args: vec![],
        });
        assert!(may_change_memory(&through_value));
        // Creating a closure may move its captures: conservative.
        assert!(may_change_memory(&mk(H::Closure(DefId(2)))));
        assert!(may_change_memory(&mk(H::Await(Box::new(local(
            UseMode::Move
        ))))));
    }
}
