//! What `bounds` knows of counters that are whole doubles: `for (let i = 0; i < n; i++)` with
//! `n: number` counts in `f64` until `numrep` (late) makes such arrays and counters integers, and
//! the push loop and the copy loop of permutations' start are of this kind.
//!
//! A local is *whole* when every assignment is a whole constant of at most 2^52 in magnitude, a
//! copy of a whole local, or a whole local plus or minus 1.0. Its value is then a whole number:
//! below 2^53 in magnitude `x ± 1` is exact, and every double of 2^53 or more is whole. A step
//! stays exact as long as the counter has not passed 2^53, which takes 2^52 steps from where it
//! started, more than a program takes (`numrep::step_counter` rests on the same argument).
//!
//! The `u64` view of a whole local `w` is `max(w, 0)` (`Cx::pos_term`): what `w as u64` is, the
//! cast saturating at 0, and what an index is after its integrality tests. For a double `n` that
//! may not be whole, `Cx::pos_term` stands for `ceil(max(n, 0))`, and 0 when `n` is NaN. With
//! a whole `p >= 0`, `p < n` puts `p + 1` at most `ceil(n)`, and `p <= n` puts `p` at most
//! `ceil(n)`; with a whole `q`, `n <= q` (or `n < q`) puts `ceil(max(n, 0))` at most `max(q, 0)`.
//! A NaN compares false either way, so a fact from a comparison *not* holding needs both sides
//! known not to be NaN, except the last kind, which holds for NaN (`pos` is 0).

use velt_vir::vir::{BinOp, Const, Function, Operand, Rvalue, Stmt, Terminator, Ty};

use super::domain::{add_fact, kill, val_of_local, Fact, State, Val};
use super::signed::{SCond, STerm};
use super::transfer::{copy_term, Cx};

/// The magnitude a whole local's value stays within (module doc).
pub(super) const LIMIT: i128 = 1 << 53;

/// The largest whole constant a whole local starts from.
const START: i128 = 1 << 52;

/// The whole value of a constant, when it is one (any magnitude a double has exactly).
fn whole_const(c: &Const, ty: Ty) -> Option<i128> {
    match (c, ty) {
        (Const::Float(x), Ty::F64) if x.is_finite() && x.fract() == 0.0 && x.abs() < 1e30 => {
            Some(*x as i128)
        }
        (Const::Int(v), Ty::F64) if v.get().abs() <= START => Some(v.get()),
        _ => None,
    }
}

/// `+1` or `-1` for an operand that is the constant 1.0 or -1.0.
fn unit(op: &Operand) -> Option<i128> {
    match op {
        Operand::Const(c, ty) => whole_const(c, *ty).filter(|c| c.abs() == 1),
        _ => None,
    }
}

/// The local an operand copies, without projections.
fn local(op: &Operand) -> Option<usize> {
    match op {
        Operand::Copy(p) if p.proj.is_empty() => Some(p.local.0 as usize),
        _ => None,
    }
}

/// The step `s + c` of rvalue `rv`, as `(s, c)`, for `c` 1 or -1.
fn step(rv: &Rvalue) -> Option<(usize, i128)> {
    match rv {
        Rvalue::Binary(BinOp::Add, a, b) => match (local(a), local(b)) {
            (Some(s), None) => Some((s, unit(b)?)),
            (None, Some(s)) => Some((s, unit(a)?)),
            _ => None,
        },
        Rvalue::Binary(BinOp::Sub, a, b) => Some((local(a)?, -unit(b)?)),
        _ => None,
    }
}

/// Per local of `func`, whether it is whole (module doc).
pub(super) fn whole_locals(func: &Function) -> Vec<bool> {
    let n = func.locals.len();
    let mut whole: Vec<bool> = (func.locals.iter().enumerate())
        .map(|(i, l)| l.ty == Ty::F64 && i >= func.params.len())
        .collect();
    let mut assigned = vec![false; n];
    for b in &func.blocks {
        for s in &b.stmts {
            let Stmt::Assign(pl, rv) = s else { continue };
            if let Rvalue::AddrOf(p) = rv {
                whole[p.local.0 as usize] = false;
            }
            if pl.proj.is_empty() {
                assigned[pl.local.0 as usize] = true;
            }
        }
        if let Terminator::Call { dest: Some(p), .. } = &b.term {
            whole[p.local.0 as usize] = false;
        }
    }
    for (w, a) in whole.iter_mut().zip(&assigned) {
        *w &= *a;
    }
    loop {
        let mut changed = false;
        for s in func.blocks.iter().flat_map(|b| &b.stmts) {
            let Stmt::Assign(pl, rv) = s else { continue };
            let v = pl.local.0 as usize;
            if !pl.proj.is_empty() || !whole[v] {
                continue;
            }
            let ok = match rv {
                Rvalue::Use(Operand::Const(c, ty)) => {
                    whole_const(c, *ty).is_some_and(|c| c.abs() <= START)
                }
                Rvalue::Use(op) => local(op).is_some_and(|s| whole[s]),
                _ => step(rv).is_some_and(|(s, _)| whole[s]),
            };
            if !ok {
                whole[v] = false;
                changed = true;
            }
        }
        if !changed {
            return whole;
        }
    }
}

/// Per local of `func`, whether it is an `f64` compared with a whole local (`whole`): the bound
/// of a whole counter, which the analysis names too.
pub(super) fn bounds_of_whole(func: &Function, whole: &[bool]) -> Vec<bool> {
    let mut b = vec![false; func.locals.len()];
    for s in func.blocks.iter().flat_map(|b| &b.stmts) {
        let Stmt::Assign(_, Rvalue::Binary(BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge, x, y)) =
            s
        else {
            continue;
        };
        if let (Some(x), Some(y)) = (local(x), local(y)) {
            let f64s = func.locals[x].ty == Ty::F64 && func.locals[y].ty == Ty::F64;
            if f64s && (whole[x] || whole[y]) {
                b[x] = true;
                b[y] = true;
            }
        }
    }
    b
}

/// The interval of whole local `w`.
fn interval(st: &State, w: u32) -> (i128, i128) {
    st.signed.ivs.get(&w).copied().unwrap_or((-LIMIT, LIMIT))
}

/// The assignment `v = rv` of an `f64` local the analysis tracks: a whole local takes an
/// interval and the view of its value (module doc); any other forgets what was known.
pub(super) fn assigned(cx: &Cx, st: &mut State, v: u32, rv: &Rvalue) {
    let pv = cx.pos_term(v);
    if !cx.is_whole(v) {
        kill(st, v);
        kill(st, pv);
        return;
    }
    // Computed before `v` is killed (it may be the source).
    let mut copy_of = None;
    let (iv, view) = match rv {
        Rvalue::Use(Operand::Const(c, ty)) => match whole_const(c, *ty) {
            Some(c) => (
                Some((c, c)),
                Some(Val {
                    base: None,
                    lo: c.max(0),
                    hi: c.max(0),
                }),
            ),
            None => (None, None),
        },
        Rvalue::Use(op) => match local(op) {
            Some(s) if cx.is_whole(s as u32) && s as u32 != v => {
                copy_of = Some(s as u32);
                (st.signed.ivs.get(&(s as u32)).copied(), None)
            }
            _ => (None, None),
        },
        _ => match step(rv) {
            Some((s, c)) if cx.is_whole(s as u32) => {
                let s = s as u32;
                let (lo, hi) = interval(st, s);
                let iv = ((lo + c).clamp(-LIMIT, LIMIT), (hi + c).clamp(-LIMIT, LIMIT));
                // `max(s + c, 0)` is `max(s, 0) + c` where `s` and `s + c` are 0 or more.
                let view = (lo >= 0 && lo + c >= 0).then(|| {
                    let x = val_of_local(st, cx.pos_term(s));
                    match x.base {
                        Some(_) => Val {
                            lo: x.lo + c,
                            hi: x.hi + c,
                            ..x
                        },
                        None => Val {
                            base: Some(cx.pos_term(s)),
                            lo: c,
                            hi: c,
                        },
                    }
                });
                (Some(iv), view)
            }
            _ => (None, None),
        },
    };
    kill(st, v);
    match copy_of {
        Some(s) => copy_term(st, cx.pos_term(s), pv),
        None => {
            kill(st, pv);
            if let Some(x) = view.filter(|x| x.base != Some(pv)) {
                st.vals.insert(pv, x);
            }
        }
    }
    if let Some(iv) = iv {
        st.signed.ivs.insert(v, iv);
    }
}

/// A side of a comparison of doubles: a tracked `f64` local, or a whole constant.
fn fterm(cx: &Cx, op: &Operand) -> Option<STerm> {
    match op {
        Operand::Const(c, ty) => whole_const(c, *ty).map(STerm::Const),
        Operand::Copy(p)
            if p.proj.is_empty()
                && cx.tracks(p.local.0)
                && cx.func.locals[p.local.0 as usize].ty == Ty::F64 =>
        {
            Some(STerm::Local(p.local.0))
        }
        _ => None,
    }
}

/// The comparison `v = a op b` of doubles, when one side is a whole local.
pub(super) fn condition(cx: &Cx, v: u32, rv: &Rvalue) -> Option<SCond> {
    let Rvalue::Binary(op @ (BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge), a, b) = rv else {
        return None;
    };
    let (a, b) = (fterm(cx, a)?, fterm(cx, b)?);
    let whole = |t: &STerm| matches!(t, STerm::Local(l) if cx.is_whole(*l));
    if !whole(&a) && !whole(&b) {
        return None;
    }
    if a == STerm::Local(v) || b == STerm::Local(v) {
        return None;
    }
    Some(SCond {
        c: v,
        op: *op,
        a,
        b,
        float: true,
    })
}

/// What a comparison of doubles holding (`truth`) or not tells (module doc).
pub(super) fn assume(cx: &Cx, st: &mut State, cond: &SCond, truth: bool) {
    // `p + k <= q`, when the comparison's outcome means it.
    let (p, k, q) = match (cond.op, truth) {
        (BinOp::Lt, true) | (BinOp::Ge, false) => (cond.a, 1, cond.b),
        (BinOp::Le, true) | (BinOp::Gt, false) => (cond.a, 0, cond.b),
        (BinOp::Gt, true) | (BinOp::Le, false) => (cond.b, 1, cond.a),
        _ => (cond.b, 0, cond.a),
    };
    // Not NaN: a constant or a whole local.
    let exact = |t: &STerm| match t {
        STerm::Const(_) => true,
        STerm::Local(l) => cx.is_whole(*l),
    };
    let holds = truth || (exact(&p) && exact(&q));
    let iv = |st: &State, t: &STerm| match t {
        STerm::Const(c) => Some((*c, *c)),
        STerm::Local(l) if cx.is_whole(*l) => Some(interval(st, *l)),
        STerm::Local(_) => None,
    };
    if holds {
        // Both sides whole: the intervals narrow as for integers.
        if let (Some(pi), Some(qi)) = (iv(st, &p), iv(st, &q)) {
            if let STerm::Local(l) = p {
                st.signed.ivs.insert(l, (pi.0, pi.1.min(qi.1 - k)));
            }
            if let STerm::Local(l) = q {
                st.signed.ivs.insert(l, (qi.0.max(pi.0 + k), qi.1));
            }
        }
    }
    let pos = |t: &STerm| match t {
        STerm::Local(l) => (Some(cx.pos_term(*l)), 0),
        STerm::Const(c) => (None, (*c).max(0)),
    };
    // A whole `p >= 0` below `q`: `p + k <= ceil(q)`, `max(q, 0)` for a whole `q`.
    if let (true, Some(pi), STerm::Local(ql)) = (holds, iv(st, &p), q) {
        if pi.0 >= 0 {
            let (x, c) = pos(&p);
            add_fact(
                st,
                Fact {
                    x,
                    k: k + c,
                    y: cx.pos_term(ql),
                },
            );
        }
    }
    // A double `p` at most a whole `q`: `ceil(max(p, 0)) <= max(q, 0)`, NaN or not (a constant
    // `p` when the comparison means it); and at most whatever `max(q, 0)` is at most (a loop's
    // exit: the length pushed to is at least `n`).
    let STerm::Local(ql) = q else { return };
    if !cx.is_whole(ql) {
        return;
    }
    let (x, c) = match p {
        STerm::Local(pl) if !cx.is_whole(pl) => (Some(cx.pos_term(pl)), 0),
        STerm::Const(c) if holds => (None, (c + k).max(0)),
        _ => return,
    };
    let y = cx.pos_term(ql);
    add_fact(st, Fact { x, k: c, y });
    let above: Vec<Fact> = (st.facts.iter())
        .filter(|f| f.x == Some(y) && f.y != y && x != Some(f.y) && f.k >= 0)
        .map(|f| Fact {
            x,
            k: c + f.k,
            y: f.y,
        })
        .collect();
    for f in above {
        add_fact(st, f);
    }
}

/// The value of `w as u64` for whole local `w` (module doc): its interval when that is known
/// and not below 0 (a counter below a constant), else its view.
pub(super) fn cast_value(cx: &Cx, st: &State, w: u32) -> Val {
    match st.signed.ivs.get(&w) {
        Some(&(lo, hi)) if lo >= 0 && hi < LIMIT => Val { base: None, lo, hi },
        _ => val_of_local(st, cx.pos_term(w)),
    }
}
