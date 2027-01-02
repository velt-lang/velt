//! What a call stores of one of its arguments into another: by the summaries of what it runs (`super::summary`), or,
//! where that isn't known, all that it may.

use std::borrow::Borrow;

use velt_common::Span;

use super::dispatch::dispatched;
use super::links::given;
use super::summary::{outer_mode, Summaries};
use crate::body::places::is_place;
use crate::hir::{Callee, Expr, Intrinsic, UseMode};

/// The flows of the call at `span`: `(argument, destination)` pairs, the destination an argument
/// index or `None` for the function value called. A known callee follows its summary; any other
/// may store any argument into any argument it modifies, or keep it in the function value; a
/// dispatched call also does what the methods it may run do (`dispatched_flows`).
pub(super) fn call_flows<A: Borrow<Expr>>(
    s: &Summaries,
    callee: &Callee,
    span: Span,
    args: &[A],
) -> Vec<(usize, Option<usize>)> {
    if let Callee::Def(g, _) = callee {
        if let Some(sum) = s.get(*g) {
            // A constructor `new` runs (`Dispatch::as_ctor_call`): its `this` is the object the
            // `new` makes, holding the arguments stored into it (no flow into it adds to that),
            // so a store of `this` is a store of each of those.
            if let Some((_, this)) = s.dispatch.ctor(span).filter(|c| c.0 == *g) {
                let held = s.held(span, args.len().saturating_sub(this));
                let mut out = vec![];
                for &(a, b) in sum.flows.iter().filter(|f| f.1 >= this && f.1 < args.len()) {
                    if a >= this {
                        out.extend((a < args.len()).then_some((a, Some(b))));
                    } else {
                        out.extend(
                            held.iter()
                                .map(|h| h + this)
                                .filter(|&h| h != b)
                                .map(|h| (h, Some(b))),
                        );
                    }
                }
                return out;
            }
            return sum
                .flows
                .iter()
                .filter(|(a, b)| *a < args.len() && *b < args.len())
                .map(|&(a, b)| (a, Some(b)))
                .collect();
        }
    }
    dispatched_flows(s, callee, span, args).unwrap_or_else(|| unknown_flows(callee, args))
}

/// The flows of a call whose callee is not known: any argument into any argument it may modify,
/// and into a function value it calls.
fn unknown_flows<A: Borrow<Expr>>(callee: &Callee, args: &[A]) -> Vec<(usize, Option<usize>)> {
    if let Callee::Intrinsic(i) = callee {
        if let Some(kept) = any_keeps(*i, args.len()) {
            let kept = kept.map(|a| (a, Some(0)));
            // `apply` with an object: the function may store into that as well.
            let with = (2..args.len()).filter(|_| *i == Intrinsic::AnyApplyThis);
            return kept.chain(with.map(|a| (a, Some(1)))).collect();
        }
    }
    let mut out = vec![];
    for (b, d) in args.iter().map(A::borrow).enumerate() {
        // What another call gave (`b.errors.push(x)`) has no mode: of the builtins `push` changes
        // it, and a callee that isn't known may.
        let taken = match callee {
            Callee::Intrinsic(i) => b == 0 && *i == Intrinsic::ArrayPush,
            _ => true,
        };
        if is_place(d) && outer_mode(d) == Some(UseMode::BorrowMut) || taken && given(d) {
            out.extend((0..args.len()).filter(|a| *a != b).map(|a| (a, Some(b))));
        }
    }
    if matches!(callee, Callee::Indirect(_)) {
        out.extend((0..args.len()).map(|a| (a, None)));
    }
    out
}

/// Which of the `n` arguments of a builtin on an `any`, its first argument, that value may keep:
/// what is written into a member of it (`e.part = v`, `e[k] = v`), and what a function it is, or
/// a method it has, is called with, whose body is not known (#6833).
fn any_keeps(i: Intrinsic, n: usize) -> Option<std::ops::Range<usize>> {
    match i {
        Intrinsic::AnySet | Intrinsic::AnySetIndex => Some(2..n),
        Intrinsic::AnyCall | Intrinsic::AnyApply | Intrinsic::AnyApplyThis => Some(1..n),
        _ => None,
    }
}

/// The flows of a dispatched call whose targets are summarized: what the methods it may run
/// store (an argument into another, as `b.item = o`), and for targets found by name, what an
/// unknown callee may do. `None` for a call with no targets, or one not summarized.
fn dispatched_flows<A: Borrow<Expr>>(
    s: &Summaries,
    callee: &Callee,
    span: Span,
    args: &[A],
) -> Option<Vec<(usize, Option<usize>)>> {
    let targets = s.dispatch.targets(span);
    if !dispatched(callee) || targets.is_empty() {
        return None;
    }
    let mut out = vec![];
    for &t in targets {
        for &(a, b) in &s.get(t.0)?.flows {
            let arg = |p| s.dispatch.arg_of(t, p).filter(|&x| x < args.len());
            if let (Some(a), Some(b)) = (arg(a), arg(b)) {
                out.push((a, Some(b)));
            }
        }
    }
    // Targets found by name may not be all the call runs: it may do what any callee may as well.
    // Known targets do only what their summaries say, as a call by name does.
    if s.dispatch.by_name(span) {
        out.extend(unknown_flows(callee, args));
    }
    Some(out)
}
