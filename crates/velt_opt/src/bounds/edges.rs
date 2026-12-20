//! What a branch's edges tell `bounds`: the comparison holding on one edge and not on the other,
//! as facts and narrowed intervals, and the comparisons a state decides.

use velt_vir::vir::{BinOp, Operand, Terminator};

use super::domain::*;
use super::transfer::Cx;
use crate::visit::successors;

/// The states along each successor edge of block `bi`, with what its branch condition tells.
/// The state along each edge out of block `bi`, from its exit state `out`: `(successor, edge,
/// state)`, `edge` the edge's position among the terminator's successors (a branch's two edges
/// stay apart when both go to one block).
pub(super) fn edge_states(
    cx: &Cx,
    tracked: &[bool],
    bi: usize,
    out: State,
) -> Vec<(usize, usize, State)> {
    let term = &cx.func.blocks[bi].term;
    if let Terminator::Branch {
        cond: Operand::Copy(c),
        then,
        els,
    } = term
    {
        if c.proj.is_empty() {
            let cond = out.conds.iter().find(|k| k.c == c.local.0).cloned();
            let scond = (out.signed.conds.iter())
                .find(|k| k.c == c.local.0)
                .cloned();
            // A branch the state decides takes one edge only: the other is never run, and what
            // it does (an element store's append path, which calls `push`) reaches no join.
            let decided = cond.as_ref().and_then(|k| decide(&out, k));
            if cond.is_some() || scond.is_some() {
                let edge = |truth: bool, mut st: State| {
                    if let Some(k) = &cond {
                        assume(cx, tracked, &mut st, k, truth);
                    }
                    if let Some(k) = &scond {
                        super::signed::assume(cx, &mut st, k, truth);
                    }
                    st
                };
                return match decided {
                    Some(true) => vec![(then.0 as usize, 0, edge(true, out))],
                    Some(false) => vec![(els.0 as usize, 1, edge(false, out))],
                    None => vec![
                        (then.0 as usize, 0, edge(true, out.clone())),
                        (els.0 as usize, 1, edge(false, out)),
                    ],
                };
            }
        }
    }
    successors(term)
        .into_iter()
        .enumerate()
        .map(|(i, s)| (s.0 as usize, i, out.clone()))
        .collect()
}

/// `p + k <= q` from a condition holding (`truth`) or not.
pub(super) fn relation(cond: &Cond, truth: bool) -> (Term, i128, Term) {
    let (a, b) = (cond.a, cond.b);
    match (cond.op, truth) {
        (BinOp::Lt, true) | (BinOp::Ge, false) => (a, 1, b),
        (BinOp::Le, true) | (BinOp::Gt, false) => (a, 0, b),
        (BinOp::Gt, true) | (BinOp::Le, false) => (b, 1, a),
        _ => (b, 0, a), // Ge true, Lt false
    }
}

pub(super) fn assume(cx: &Cx, tracked: &[bool], st: &mut State, cond: &Cond, truth: bool) {
    let (p, k, q) = relation(cond, truth);
    // A signed `c + k <= s` with `c >= 0` makes `s` non-negative, so the unsigned value cast to
    // `s` is `s`: a lower bound. Nothing else follows (a negative `s` is a huge unsigned one).
    if cond.signed && !matches!(p, Term::Const(_)) {
        return;
    }
    // What each side is equal to (`fields::eq_of`: a copy of a length, an index's cast), whatever
    // its value: a fact about those holds however the values change (an index that is `first`
    // less 0 or 1 in a loop's first walks, widened later), so a join keeps it.
    let equal = |t: Term| match t {
        Term::Local(l) => Some(
            (st.eqs.iter())
                .find(|e| e.0 == l && e.2 == 0)
                .map_or(l, |e| e.1),
        ),
        Term::Const(_) => None,
    };
    if let (Some(x), Some(y)) = (equal(p), equal(q)) {
        if x != y {
            add_fact(st, Fact { x: Some(x), k, y });
        }
    }
    let (pv, qv) = (val_of_term(st, p), val_of_term(st, q));
    let local = |t: Term| match t {
        Term::Local(l) if (l as usize) < cx.func.locals.len() && tracked[l as usize] => Some(l),
        _ => None,
    };
    // Intervals: a constant bound on a local without a base.
    if let (Some(l), None, None) = (local(p), pv.base, qv.base) {
        {
            let hi = pv.hi.min(qv.hi - k);
            st.vals.insert(
                l,
                Val {
                    base: None,
                    lo: pv.lo,
                    hi,
                },
            );
        }
    }
    if let (None, Some(l), None) = (pv.base, local(q), qv.base) {
        {
            let lo = qv.lo.max(pv.lo + k);
            st.vals.insert(
                l,
                Val {
                    base: None,
                    lo,
                    hi: qv.hi,
                },
            );
        }
    }
    // Facts: `p + k <= q` with `q` = `t + ql` (exact when `t >= -ql`).
    let Some(t) = qv.base else {
        // `q` is a value now (a length while a loop is first walked), but the term it is still
        // bounds `p` when that value is forgotten: a fact about the term (or the one `q` was read
        // from, `fields::eq_of`), so that a later walk's fact is not one a join already dropped.
        if let Term::Local(ql) = q {
            let y = (st.eqs.iter())
                .find(|e| e.0 == ql && e.2 == 0)
                .map_or(ql, |e| e.1);
            let x = match pv.base {
                None => None,
                Some(b) if pv.lo == 0 && pv.hi == 0 => Some(b),
                _ => return,
            };
            let lower = if x.is_none() { pv.lo } else { 0 };
            if x != Some(y) {
                add_fact(st, Fact { x, k: k + lower, y });
            }
        }
        return;
    };
    // `p` is `b + 0`, so `b` itself: a local, or the term it was read or cast from.
    let x = match pv.base {
        None => None,
        Some(b) if pv.lo == 0 && pv.hi == 0 => Some(b),
        _ => return,
    };
    let lower = if x.is_none() { pv.lo } else { 0 };
    // `q` exact: `t + ql >= 0`, known from `t`'s lower bounds.
    let ql = qv.lo;
    if qv.lo != qv.hi {
        return;
    }
    if ql < 0 && lower_bound(st, t) < -ql {
        return;
    }
    add_fact(
        st,
        Fact {
            x,
            k: k + lower - ql,
            y: t,
        },
    );
}

pub(super) fn decide(st: &State, cond: &Cond) -> Option<bool> {
    if cond.signed {
        return None;
    }
    let (a, b) = (cond.a, cond.b);
    let (lt_ab, le_ab, lt_ba, le_ba) = (
        prove_terms(st, a, 1, b),
        prove_terms(st, a, 0, b),
        prove_terms(st, b, 1, a),
        prove_terms(st, b, 0, a),
    );
    match cond.op {
        BinOp::Lt if lt_ab => Some(true),
        BinOp::Lt if le_ba => Some(false),
        BinOp::Le if le_ab => Some(true),
        BinOp::Le if lt_ba => Some(false),
        BinOp::Gt if lt_ba => Some(true),
        BinOp::Gt if le_ab => Some(false),
        BinOp::Ge if le_ba => Some(true),
        BinOp::Ge if lt_ab => Some(false),
        _ => None,
    }
}
