//! The abstract values of `bounds`: values, facts, conditions, a program point's state, and
//! the proofs and joins over them.

use rustc_hash::FxHashMap;
use velt_vir::vir::{BinOp, Function, Ty};

/// Arrivals at a join block after which its intervals are widened.
pub(super) const WIDEN_AFTER: u32 = 2;
/// Most facts kept per program point (the oldest are dropped beyond it).
pub(super) const MAX_FACTS: usize = 64;

/// `base + k` for `k` in `[lo, hi]` (modulo 2^64), or exactly `[lo, hi]` without a base.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Val {
    pub(super) base: Option<u32>,
    pub(super) lo: i128,
    pub(super) hi: i128,
}

/// `x + k <= y` (mathematical); `x` `None` is 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Fact {
    pub(super) x: Option<u32>,
    pub(super) k: i128,
    pub(super) y: u32,
}

/// `c = a op b`, a comparison, as the operands were when it ran: unsigned, or (`signed`) a
/// signed one between a non-negative constant and an unsigned value cast to a signed type,
/// with the cast's source in its place.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Cond {
    pub(super) c: u32,
    pub(super) op: BinOp,
    pub(super) a: Term,
    pub(super) b: Term,
    pub(super) signed: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct State {
    pub(super) vals: FxHashMap<u32, Val>,
    pub(super) facts: Vec<Fact>,
    pub(super) conds: Vec<Cond>,
    /// `(v, u)`: signed `v` holds unsigned `u` cast (`xs.length` compared with a literal).
    pub(super) casts: Vec<(u32, u32)>,
    /// `(v, t, c)`: local `v` is term `t` plus `c` (modulo 2^64), whatever their values (`fields`).
    pub(super) eqs: Vec<(u32, u32, i128)>,
    /// Locals of constants (`terms::constant_aggregates`) whose one assignment has run.
    pub(super) built: Vec<u32>,
    /// Signed locals' intervals and comparisons (`signed`).
    pub(super) signed: super::signed::Signed,
}

impl State {
    /// Facts, conditions and casts in a fixed order, so that equal states compare equal.
    pub(super) fn normalize(&mut self) {
        self.facts.sort_by_key(|f| (f.x, f.y, f.k));
        self.conds.sort_by_key(|c| c.c);
        self.casts.sort_unstable();
        self.eqs.sort_unstable();
        self.built.sort_unstable();
        self.signed.normalize();
    }
}

pub(super) const U64_MAX: i128 = u64::MAX as i128;

pub(super) fn unsigned(ty: Ty) -> bool {
    matches!(ty, Ty::U8 | Ty::U16 | Ty::U32 | Ty::U64)
}

pub(super) fn max_of(ty: Ty) -> i128 {
    match ty {
        Ty::U8 => u8::MAX as i128,
        Ty::U16 => u16::MAX as i128,
        Ty::U32 => u32::MAX as i128,
        _ => U64_MAX,
    }
}

/// An operand of a comparison: a local (or a frozen field's term, numbered after the locals),
/// or a constant (its value in its type).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Term {
    Local(u32),
    Const(i128),
}

pub(super) fn mentions(t: &Term, v: u32) -> bool {
    matches!(t, Term::Local(l) if *l == v)
}

/// The value of a term.
pub(super) fn val_of_term(st: &State, t: Term) -> Val {
    match t {
        Term::Local(l) => val_of_local(st, l),
        Term::Const(c) => Val {
            base: None,
            lo: c,
            hi: c,
        },
    }
}

/// Forget local `v`: its value, the values based on it, the facts and conditions naming it.
pub(super) fn kill(st: &mut State, v: u32) {
    rebase(st, v);
    st.vals.remove(&v);
    st.vals.retain(|_, x| x.base != Some(v));
    st.facts.retain(|f| f.x != Some(v) && f.y != v);
    st.conds
        .retain(|c| c.c != v && !mentions(&c.a, v) && !mentions(&c.b, v));
    st.casts.retain(|(s, u)| *s != v && *u != v);
    st.eqs.retain(|(l, t, _)| *l != v && *t != v);
    st.signed.kill(v);
}

/// Before `v` is forgotten: when a term `w` is `v + c` exactly (a counter's next value, `j2 = j +
/// 1`, before `j = j2`), what is known of `v` is known of `w` shifted by `c`, the facts and the
/// values based on `v`. Only when `v + c` does not wrap: `c` is 0, a fact `v + K <= y` with `K >=
/// c` (`y` is at most 2^64 - 1), or `v >= -c`.
fn rebase(st: &mut State, v: u32) {
    let Some((w, c)) = (st.vals.iter())
        .filter(|(w, x)| **w != v && x.base == Some(v) && x.lo == x.hi)
        .map(|(w, x)| (*w, x.lo))
        .min()
    else {
        return;
    };
    // `v + 0` is `v`: nothing to wrap (a header's length built from a local the pass forgets).
    let fits = if c == 0 {
        true
    } else if c > 0 {
        st.facts.iter().any(|f| f.x == Some(v) && f.k >= c)
    } else {
        lower_bound(st, v) >= -c
    };
    if !fits {
        return;
    }
    shift_onto(st, v, w, c);
}

/// What is known of `v` moved to `w`, which is `v + c` (mathematically): facts and the values
/// based on `v`. `v` itself keeps them too until it is forgotten.
pub(super) fn shift_onto(st: &mut State, v: u32, w: u32, c: i128) {
    let moved: Vec<Fact> = (st.facts.iter())
        .filter_map(|f| {
            if f.x == Some(v) && f.y != w {
                Some(Fact {
                    x: Some(w),
                    k: f.k - c,
                    y: f.y,
                })
            } else if f.y == v && f.x != Some(w) {
                Some(Fact {
                    k: f.k + c,
                    y: w,
                    ..*f
                })
            } else {
                None
            }
        })
        .collect();
    let based: Vec<(u32, Val)> = (st.vals.iter())
        .filter(|(u, x)| **u != w && x.base == Some(v))
        .map(|(u, x)| {
            let x = Val {
                base: Some(w),
                lo: x.lo - c,
                hi: x.hi - c,
            };
            (*u, x)
        })
        .collect();
    // `w` is `v + c`: what `v` was, plus `c`, when that was an interval or another base.
    let own = st.vals.get(&v).copied().and_then(|x| match x.base {
        Some(b) if b == w => None,
        Some(_) => Some(Val {
            lo: x.lo + c,
            hi: x.hi + c,
            ..x
        }),
        None => (x.lo + c >= 0 && x.hi + c <= U64_MAX).then_some(Val {
            base: None,
            lo: x.lo + c,
            hi: x.hi + c,
        }),
    });
    match own {
        Some(x) => st.vals.insert(w, x),
        None => st.vals.remove(&w),
    };
    st.vals.extend(based);
    for f in moved {
        add_fact(st, f);
    }
}

pub(super) fn add_fact(st: &mut State, f: Fact) {
    if let Some(old) = st.facts.iter_mut().find(|g| g.x == f.x && g.y == f.y) {
        old.k = old.k.max(f.k);
        return;
    }
    if st.facts.len() >= MAX_FACTS {
        st.facts.remove(0);
    }
    st.facts.push(f);
}

pub(super) fn val_of_local(st: &State, l: u32) -> Val {
    st.vals.get(&l).copied().unwrap_or(Val {
        base: Some(l),
        lo: 0,
        hi: 0,
    })
}

/// The largest `K` with `t >= K` known.
pub(super) fn lower_bound(st: &State, t: u32) -> i128 {
    st.facts
        .iter()
        .filter(|f| f.y == t)
        .map(|f| f.k)
        .max()
        .unwrap_or(0)
        .max(0)
}

/// Whether `p + extra <= q` is proven (mathematically, and so without any wrap).
///
/// A side with a base is `base + k` modulo 2^64. It is the mathematical sum when no offset
/// is negative on the left (the left side's partial sums are bounded by the right side's,
/// below 2^64) and no offset is positive on the right (it cannot wrap upward), with the
/// right side's base large enough that its negative offset does not wrap downward.
pub(super) fn prove_le(st: &State, p: Val, extra: i128, q: Val) -> bool {
    let ph = p.hi + extra;
    match (p.base, q.base) {
        (None, None) => ph <= q.lo,
        (_, Some(_)) if q.hi > 0 => false,
        (None, Some(b)) => {
            // `q >= b + q.lo` with `b >= K`.
            let k = lower_bound(st, b);
            k + q.lo >= ph && k + q.lo >= 0
        }
        (Some(a), Some(b)) if a == b => {
            // Both sides on one base: neither wraps if the base has room above it.
            p.lo >= 0 && ph <= q.lo && st.facts.iter().any(|f| f.x == Some(a) && f.k >= ph.max(0))
        }
        (Some(a), Some(b)) => {
            p.lo >= 0 && reach(st, a, b).is_some_and(|k| ph - q.lo <= k && k + q.lo >= 0)
        }
        (Some(_), None) => false,
    }
}

/// The largest `K` with `a + K <= b` that a chain of at most [`MAX_CHAIN`] facts proves (`a + k1
/// <= m`, `m + k2 <= b`: `a + k1 + k2 <= b`).
fn reach(st: &State, a: u32, b: u32) -> Option<i128> {
    let mut best: Option<i128> = None;
    // (term reached, sum of the offsets so far)
    let mut frontier: Vec<(u32, i128)> = vec![(a, 0)];
    for _ in 0..MAX_CHAIN {
        let mut next = vec![];
        for &(m, k) in &frontier {
            for f in st.facts.iter().filter(|f| f.x == Some(m) && f.y != a) {
                let sum = k + f.k;
                if f.y == b {
                    best = Some(best.map_or(sum, |x| x.max(sum)));
                } else if !next
                    .iter()
                    .any(|(t, s): &(u32, i128)| *t == f.y && *s >= sum)
                {
                    next.push((f.y, sum));
                }
            }
        }
        frontier = next;
    }
    best
}

/// Most facts in a chain [`reach`] follows.
const MAX_CHAIN: usize = 3;

/// [`prove_le`] of two terms, each taken as its value and as itself (a term whose value is an
/// interval, a widened length, still has the facts about it).
pub(super) fn prove_terms(st: &State, p: Term, extra: i128, q: Term) -> bool {
    let forms = |t: Term| -> Vec<Val> {
        match t {
            Term::Const(c) => vec![Val {
                base: None,
                lo: c,
                hi: c,
            }],
            Term::Local(l) => {
                let raw = Val {
                    base: Some(l),
                    lo: 0,
                    hi: 0,
                };
                let mut forms = vec![raw];
                let v = val_of_local(st, l);
                if v != raw {
                    forms.push(v);
                }
                // The term it equals (`fields::eq_of`), plus a constant: a copy of a length
                // whose value is a widened interval is still the length.
                forms.extend((st.eqs.iter()).filter(|e| e.0 == l).map(|e| Val {
                    base: Some(e.1),
                    lo: e.2,
                    hi: e.2,
                }));
                forms
            }
        }
    };
    let qs = forms(q);
    forms(p)
        .iter()
        .any(|x| qs.iter().any(|y| prove_le(st, *x, extra, *y)))
}

pub(super) fn meet(a: &State, b: &State) -> State {
    let mut vals = FxHashMap::default();
    for (l, x) in &a.vals {
        if let Some(y) = b.vals.get(l) {
            if x.base == y.base {
                vals.insert(
                    *l,
                    Val {
                        base: x.base,
                        lo: x.lo.min(y.lo),
                        hi: x.hi.max(y.hi),
                    },
                );
            }
        }
    }
    let of_b = with_lost_copies(b, &vals);
    let of_a = with_lost_copies(a, &vals);
    // A fact both sides have, or one side has and the other's values prove (a loop's entry,
    // where the counter and the length are both 0, and its latch, where a fact relates them).
    let other = |f: &Fact, facts: &[Fact], st: &State| -> Option<i128> {
        if let Some(g) = facts.iter().find(|g| g.x == f.x && g.y == f.y) {
            return Some(g.k);
        }
        let x = f.x.map_or(Term::Const(0), Term::Local);
        prove_terms(st, x, f.k, Term::Local(f.y)).then_some(f.k)
    };
    let mut facts: Vec<Fact> = (of_a.iter())
        .filter_map(|f| {
            Some(Fact {
                k: f.k.min(other(f, &of_b, b)?),
                ..*f
            })
        })
        .collect();
    for g in &of_b {
        if !facts.iter().any(|f| f.x == g.x && f.y == g.y) {
            if let Some(k) = other(g, &of_a, a) {
                facts.push(Fact {
                    k: g.k.min(k),
                    ..*g
                });
            }
        }
    }
    let conds = a
        .conds
        .iter()
        .filter(|c| b.conds.contains(c))
        .cloned()
        .collect();
    let casts = a
        .casts
        .iter()
        .filter(|c| b.casts.contains(c))
        .copied()
        .collect();
    let mut st = State {
        vals,
        facts,
        conds,
        casts,
        eqs: (a.eqs.iter())
            .filter(|e| b.eqs.contains(e))
            .copied()
            .collect(),
        built: (a.built.iter())
            .filter(|l| b.built.contains(l))
            .copied()
            .collect(),
        signed: super::signed::Signed::meet(&a.signed, &b.signed),
    };
    st.normalize();
    st.facts.truncate(MAX_FACTS);
    st
}

/// The facts of `st` at a join that keeps the values `kept`, with those about a term whose value
/// `b + 0` the join forgets: what is known of `b` is known of the term. So an index that is one
/// checked value on one path and another on the other is checked on both (`ra` in `union`,
/// `a`'s parent, or the root `findSlow` found).
fn with_lost_copies(st: &State, kept: &FxHashMap<u32, Val>) -> Vec<Fact> {
    let mut facts = st.facts.clone();
    if facts.is_empty() {
        return facts;
    }
    let mut add = |f: Fact| match facts.iter_mut().find(|g| g.x == f.x && g.y == f.y) {
        Some(g) => g.k = g.k.max(f.k),
        None => facts.push(f),
    };
    for (&l, v) in &st.vals {
        let (Some(b), 0, 0) = (v.base, v.lo, v.hi) else {
            continue;
        };
        if kept.contains_key(&l) {
            continue;
        }
        for f in &st.facts {
            if f.x == Some(b) && f.y != l {
                add(Fact { x: Some(l), ..*f });
            }
            if f.y == b && f.x != Some(l) {
                add(Fact { y: l, ..*f });
            }
        }
    }
    facts
}

/// `new` (a join of `old` and an arrival) with every bound that moved pushed to its limit:
/// intervals to the type's range, facts dropped.
pub(super) fn widen(old: &State, new: &State, func: &Function) -> State {
    let mut vals = FxHashMap::default();
    for (l, x) in &new.vals {
        let Some(o) = old.vals.get(l) else { continue };
        if o.base != x.base {
            continue;
        }
        // A term past the locals (a field read, a signed local as `u64`) is a `u64`.
        let ty = func.locals.get(*l as usize).map_or(Ty::U64, |d| d.ty);
        let lo = if x.lo < o.lo {
            if x.base.is_none() {
                0
            } else {
                continue;
            }
        } else {
            x.lo
        };
        let hi = if x.hi > o.hi {
            if x.base.is_none() {
                max_of(ty)
            } else {
                continue;
            }
        } else {
            x.hi
        };
        vals.insert(
            *l,
            Val {
                base: x.base,
                lo,
                hi,
            },
        );
    }
    let facts = new
        .facts
        .iter()
        .filter(|f| old.facts.contains(f))
        .copied()
        .collect();
    State {
        vals,
        facts,
        conds: new.conds.clone(),
        casts: new.casts.clone(),
        eqs: new.eqs.clone(),
        built: new.built.clone(),
        signed: super::signed::Signed::widen(&old.signed, &new.signed, func),
    }
}
