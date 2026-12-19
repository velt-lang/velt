//! What `bounds` knows of signed locals: an interval per local, and the signed comparisons whose
//! branches narrow them. A loop counter `for (let i = 0; i < n; i++)` of type `i64` is in
//! `[0, n - 1]` in the body: its test keeps it below `n`, so `i + 1` never overflows and the
//! interval's low end stays 0 through the widening. With `i >= 0` known, the signed test is an
//! unsigned fact about the counter's `u64` view (`Cx::signed_term`, what a bounds check compares):
//! `i as u64 + 1 <= n as u64`, and `i as u64 + 1 <= max(n, 0)`, where `max(n, 0)` is a term of its
//! own per signed local (`Cx::pos_term`). The latter is what a loop's exit gives, whatever the
//! sign of `n`: after `for (j = 0; j < n; j++)` with `j >= 0`, `max(n, 0) <= j as u64`, so an
//! array pushed to once per iteration is at least `max(n, 0)` long, and a later loop's
//! `i < n` (`i >= 0`) puts `i` below that length.

use rustc_hash::FxHashMap;
use velt_vir::vir::{BinOp, Const, Function, Operand, Rvalue, Ty};

use super::domain::{add_fact, val_of_local, Fact, State, Val, U64_MAX};
use super::transfer::Cx;

/// A signed comparison's operand: a signed local, or a constant (its value).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum STerm {
    Local(u32),
    Const(i128),
}

/// `c = a op b`, a comparison of signed values.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct SCond {
    pub(super) c: u32,
    pub(super) op: BinOp,
    pub(super) a: STerm,
    pub(super) b: STerm,
    /// A comparison of doubles, one side a whole local (`whole`).
    pub(super) float: bool,
}

/// The signed part of a state.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Signed {
    /// Per signed local: the interval of its (signed) value.
    pub(super) ivs: FxHashMap<u32, (i128, i128)>,
    pub(super) conds: Vec<SCond>,
}

impl Signed {
    pub(super) fn kill(&mut self, v: u32) {
        self.ivs.remove(&v);
        let names = |t: &STerm| matches!(t, STerm::Local(l) if *l == v);
        self.conds
            .retain(|c| c.c != v && !names(&c.a) && !names(&c.b));
    }

    pub(super) fn normalize(&mut self) {
        self.conds.sort_by_key(|c| c.c);
    }

    /// What both states agree on: intervals widened to cover both, conditions both have.
    pub(super) fn meet(a: &Signed, b: &Signed) -> Signed {
        let ivs = (a.ivs.iter())
            .filter_map(|(l, x)| {
                let y = b.ivs.get(l)?;
                Some((*l, (x.0.min(y.0), x.1.max(y.1))))
            })
            .collect();
        let conds = (a.conds.iter())
            .filter(|c| b.conds.contains(c))
            .cloned()
            .collect();
        Signed { ivs, conds }
    }

    /// `new` with every bound that moved since `old` pushed to its type's limit.
    pub(super) fn widen(old: &Signed, new: &Signed, func: &Function) -> Signed {
        let ivs = (new.ivs.iter())
            .filter_map(|(l, x)| {
                let o = old.ivs.get(l)?;
                let ty = func.locals.get(*l as usize)?.ty;
                let (min, max) = match ty {
                    Ty::F64 => (-super::whole::LIMIT, super::whole::LIMIT),
                    _ => limits(ty)?,
                };
                let lo = if x.0 < o.0 { min } else { x.0 };
                let hi = if x.1 > o.1 { max } else { x.1 };
                Some((*l, (lo, hi)))
            })
            .collect();
        Signed {
            ivs,
            conds: new.conds.clone(),
        }
    }
}

/// Facts `m` (the join of `a` and `b`) gains from values both sides know exactly: a signed
/// local's view at most a header field (`j as u64 <= xs.1`) on both, as at a push loop's entry
/// (`j = 0`, `xs.1 = 0`) and back edge (`j = 1`, `xs.1 = 1`), where no fact relates them yet.
pub(super) fn related(cx: &Cx, a: &State, b: &State, m: &mut State) {
    let exact = |st: &State, t: u32| st.vals.get(&t).filter(|x| x.base.is_none()).copied();
    let locals = cx.func.locals.len() as u32;
    // A whole double's view is `max(w, 0)` (`whole`).
    let views: Vec<u32> = (0..locals)
        .filter(|s| cx.tracks(*s))
        .filter_map(|s| match cx.func.locals[s as usize].ty {
            ty if ty.is_signed() => Some(cx.signed_term(s)),
            Ty::F64 if cx.is_whole(s) => Some(cx.pos_term(s)),
            _ => None,
        })
        .filter(|t| exact(a, *t).is_some() && exact(b, *t).is_some())
        .collect();
    if views.is_empty() {
        return;
    }
    for f in cx.read_term_ids() {
        let (Some(fa), Some(fb)) = (exact(a, f), exact(b, f)) else {
            continue;
        };
        for &v in &views {
            let (Some(va), Some(vb)) = (exact(a, v), exact(b, v)) else {
                continue;
            };
            let k = (fa.lo - va.hi).min(fb.lo - vb.hi);
            if k >= 0 {
                add_fact(
                    m,
                    Fact {
                        x: Some(v),
                        k,
                        y: f,
                    },
                );
            }
        }
    }
}

/// The smallest and largest value of signed type `ty`.
fn limits(ty: Ty) -> Option<(i128, i128)> {
    let bits = match ty {
        Ty::I8 => 8,
        Ty::I16 => 16,
        Ty::I32 => 32,
        Ty::I64 => 64,
        _ => return None,
    };
    Some((-(1i128 << (bits - 1)), (1i128 << (bits - 1)) - 1))
}

/// The interval of a signed operand.
fn interval(cx: &Cx, st: &State, op: &STerm) -> (i128, i128) {
    match op {
        STerm::Const(c) => (*c, *c),
        STerm::Local(l) => st.signed.ivs.get(l).copied().unwrap_or_else(|| {
            limits(cx.func.locals[*l as usize].ty).unwrap_or((i64::MIN.into(), i64::MAX.into()))
        }),
    }
}

/// A signed operand of type `ty` the analysis follows: a tracked signed local, or a constant.
fn sterm(cx: &Cx, op: &Operand, ty: Ty) -> Option<STerm> {
    match op {
        Operand::Const(Const::Int(c), t) if *t == ty => {
            Some(STerm::Const(crate::constfold::normalize(*c, *t)))
        }
        Operand::Copy(p)
            if p.proj.is_empty()
                && cx.tracks(p.local.0)
                && cx.func.locals[p.local.0 as usize].ty == ty =>
        {
            Some(STerm::Local(p.local.0))
        }
        _ => None,
    }
}

/// The interval and the `u64` view a signed local `v` of type `ty` takes from `rv`, computed
/// before `v` is killed: a constant, a copy, a constant added or subtracted (when it cannot
/// overflow), an unsigned value cast that fits.
pub(super) fn assigned(
    cx: &Cx,
    st: &State,
    ty: Ty,
    rv: &Rvalue,
) -> (Option<(i128, i128)>, Option<Val>) {
    let Some((min, max)) = limits(ty) else {
        return (None, None);
    };
    let as_u64 = |c: i128| c.rem_euclid(U64_MAX + 1);
    match rv {
        Rvalue::Use(op) => match sterm(cx, op, ty) {
            Some(STerm::Const(c)) => (
                Some((c, c)),
                Some(Val {
                    base: None,
                    lo: as_u64(c),
                    hi: as_u64(c),
                }),
            ),
            Some(s @ STerm::Local(_)) => (Some(interval(cx, st, &s)), None),
            None => (None, None),
        },
        Rvalue::Binary(op @ (BinOp::Add | BinOp::Sub), a, b) => {
            let (s, c) = match (sterm(cx, a, ty), sterm(cx, b, ty)) {
                (Some(STerm::Local(s)), Some(STerm::Const(c))) => (s, c),
                (Some(STerm::Const(c)), Some(STerm::Local(s))) if *op == BinOp::Add => (s, c),
                _ => return (None, None),
            };
            let c = if *op == BinOp::Sub { -c } else { c };
            let (lo, hi) = interval(cx, st, &STerm::Local(s));
            let fits = lo + c >= min && hi + c <= max;
            let iv = fits.then_some((lo + c, hi + c));
            // `s + c` as `u64` is `s as u64 + c` modulo 2^64: for `i64` always, for a narrower
            // type when it does not overflow (the sign extension of the sum is the sum).
            // Based on the counter's own view when that is only an interval, so that the counter's
            // facts move to the new value when the counter is assigned it (`domain::rebase`).
            let view = (ty == Ty::I64 || fits)
                .then(|| val_of_local(st, cx.signed_term(s)))
                .map(|x| match x.base {
                    Some(_) => Val {
                        lo: x.lo + c,
                        hi: x.hi + c,
                        ..x
                    },
                    None => Val {
                        base: Some(cx.signed_term(s)),
                        lo: c,
                        hi: c,
                    },
                });
            (iv, view)
        }
        Rvalue::Cast(Operand::Copy(u), _) if u.proj.is_empty() => {
            let from = cx.func.locals[u.local.0 as usize].ty;
            if !super::domain::unsigned(from) || !cx.tracks(u.local.0) {
                return (None, None);
            }
            let x = val_of_local(st, u.local.0);
            let iv = (x.base.is_none() && x.hi <= max).then_some((x.lo, x.hi));
            (iv, None)
        }
        _ => (None, None),
    }
}

/// The comparison `v = a op b` of two signed values, if the analysis follows both.
pub(super) fn condition(cx: &Cx, v: u32, rv: &Rvalue) -> Option<SCond> {
    let Rvalue::Binary(op @ (BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge), a, b) = rv else {
        return None;
    };
    let ty = match (a, b) {
        (Operand::Copy(p), _) | (_, Operand::Copy(p)) if p.proj.is_empty() => {
            cx.func.locals.get(p.local.0 as usize)?.ty
        }
        _ => return None,
    };
    limits(ty)?;
    let (a, b) = (sterm(cx, a, ty)?, sterm(cx, b, ty)?);
    if a == STerm::Local(v) || b == STerm::Local(v) {
        return None;
    }
    Some(SCond {
        c: v,
        op: *op,
        a,
        b,
        float: false,
    })
}

/// What a signed comparison holding (`truth`) or not tells: the intervals narrowed, and the
/// unsigned facts about the operands' `u64` views (module doc).
pub(super) fn assume(cx: &Cx, st: &mut State, cond: &SCond, truth: bool) {
    if cond.float {
        return super::whole::assume(cx, st, cond, truth);
    }
    // `p + k <= q`.
    let (p, k, q) = match (cond.op, truth) {
        (BinOp::Lt, true) | (BinOp::Ge, false) => (cond.a, 1, cond.b),
        (BinOp::Le, true) | (BinOp::Gt, false) => (cond.a, 0, cond.b),
        (BinOp::Gt, true) | (BinOp::Le, false) => (cond.b, 1, cond.a),
        _ => (cond.b, 0, cond.a),
    };
    let (pi, qi) = (interval(cx, st, &p), interval(cx, st, &q));
    let pi = (pi.0, pi.1.min(qi.1 - k));
    let qi = (qi.0.max(pi.0 + k), qi.1);
    if let STerm::Local(l) = p {
        st.signed.ivs.insert(l, pi);
    }
    if let STerm::Local(l) = q {
        st.signed.ivs.insert(l, qi);
    }
    let STerm::Local(ql) = q else {
        return;
    };
    // `p >= 0`: `p as u64 + k <= q as u64`, and `<= max(q, 0)` (q > p >= 0 or q >= p >= 0).
    if pi.0 >= 0 {
        let (x, lower) = match p {
            STerm::Local(l) => (Some(cx.signed_term(l)), 0),
            STerm::Const(c) => (None, c),
        };
        for y in [cx.signed_term(ql), cx.pos_term(ql)] {
            add_fact(st, Fact { x, k: k + lower, y });
        }
        // A constant: also at most whatever `q as u64` is at most (a push loop to a constant
        // count: at its exit the lengths it pushed to are at least the count).
        if x.is_none() {
            let y = cx.signed_term(ql);
            let above: Vec<Fact> = (st.facts.iter())
                .filter(|f| f.x == Some(y) && f.y != y && f.k >= 0)
                .map(|f| Fact {
                    x: None,
                    k: k + lower + f.k,
                    y: f.y,
                })
                .collect();
            for f in above {
                add_fact(st, f);
            }
        }
    }
    // `q >= 0`: `max(p, 0) + k <= q as u64`, when `q >= k` too (for `p < 0`, `max(p, 0)` is 0).
    // And whatever `q as u64` is at most, `max(p, 0)` is: after a push loop, its counter is
    // dead but the lengths it was at most stay at least `max(n, 0)`.
    if qi.0 >= 0 {
        if let STerm::Local(pl) = p {
            let (x, k, y) = (cx.pos_term(pl), k.min(qi.0), cx.signed_term(ql));
            add_fact(st, Fact { x: Some(x), k, y });
            let above: Vec<Fact> = (st.facts.iter())
                .filter(|f| f.x == Some(y) && f.y != x && f.k >= 0)
                .map(|f| Fact {
                    x: Some(x),
                    k: k + f.k,
                    y: f.y,
                })
                .collect();
            for f in above {
                add_fact(st, f);
            }
        }
    }
}
