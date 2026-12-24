//! Loops counted by an `i32` or an `i64`, up or down, whose element checks one check in front proves.
//!
//! `for (let i = to; i > from; i--) a[i] = a[i - 1]` checks `i - 1` and `i` against `a.length`
//! for every element, each sign-extended to `u64`. LLVM removes neither check, as `i32` sums
//! wrap (`d + i` in a copy `dst[d + i] = src[s + i]`), so a move of elements stays a loop of
//! compares. As for the `u64` loops of the parent module, the head bounds the counter: in an
//! iteration going up it is between its value on entry and the bound, going down between the
//! bound and its value on entry. So the lowest and the highest value of every index are known in
//! front of the loop, and where both are in the array (computed in `i64`, where sums of a few
//! `i32` cannot wrap) a copy of the loop runs with those checks `true`. The copy counts in `u64`
//! beside the `i32`, and computes the checked indices from that, so the backend sees addresses
//! that go up or down by a constant: it makes a move of elements a `memmove`.
//!
//! **What a loop must look like** ([`analyse`]):
//! - **The counter's test** is the loop head's branch, `i < D` or `i <= D` going up, `i > D` or
//!   `i >= D` going down (either way round), all `i32`, with `D` a constant or a local the loop
//!   does not assign; its true edge stays in the loop and is the only way into the block it
//!   reaches.
//! - **The counter** is assigned once in the loop, `i = add i, S` going up and `i = sub i, S`
//!   (or `add i, -S`) going down, or a copy of such a sum. As in the parent module, only what is
//!   read before that assignment sees the tested value.
//! - **The checks** are `u < n` (or `n > u`) with `n` a `u64` the loop does not change and `u`
//!   the sign extension of an `i32` sum of `i`, constants and at most [`MAX_BASES`] locals the
//!   loop does not assign.
//! - **No call** but SIMD operations: a copy of a loop that calls anything gains little. Stores
//!   are no obstacle: every value the checks read is in a local whose address is not taken (a
//!   length is in one where `invariant_reads` read it in front of the loop).
//!
//! **Why no value wraps.** Let `lo` and `hi` be the counter's first and last tested values (its
//! value on entry and the bound, in the loop's order). Where `lo > hi` the head fails at once, so
//! no decided check runs. Otherwise the check tests that one step past the last is an `i32`, so
//! by induction the counter never wraps and stays between them wherever it holds the tested
//! value. For each limit it
//! tests that `lo + bases + k` is at least 0 for the smallest `k`, and that `hi + bases + k` for
//! the largest is below the limit and at most `i32`'s largest value, so every checked index,
//! computed modulo 2^32, is its mathematical value, which is not negative and below the limit:
//! its sign extension is that value too, and so is the copy's `j + bases + k`.
//!
//! **An `i64` counter** (`for (let j = 0; j < n; j++) s += u[j]`, `n: i64`), with bound and bases of
//! that type, has no wider type to compute the check in. Constants are moved to the other side of a
//! comparison instead: `lo >= -k` for the smallest `k`, and the last value at most the largest
//! `i64` less a step. Where the loop runs, `lo <= hi`, so the highest index `hi + k` is then not
//! negative and below 2^64: computed modulo 2^64 it is its mathematical value, and is compared with
//! the limit as it is. (`D - 1` wraps only for a `D` no `i64` is below, as `D + 1` going down: the
//! loop doesn't run.) Where an index adds bases, the check first tests that the value on entry, the
//! bound and every base lie within [`WIDE`] of 0, so that no sum of them wraps.

use velt_vir::vir::{
    BinOp, BlockId, Callee, Const, Function, Local, LocalDecl, Operand, Place, Rvalue, Stmt,
    Terminator, Ty,
};

use super::rewrite::{bin, copied_body, enter, Chain};
use super::{after, defs_in, guarded, is_counter_candidate, last_def, same, Counter, Cx, Defs};
use super::{Branching, MAX_BLOCKS};
use crate::visit::successors_mut;

/// Most statements of a loop that is copied.
const MAX_STMTS: usize = 120;
/// Most locals summed in an index besides the counter.
const MAX_BASES: usize = 3;
/// Constants in indices, and steps, are below this.
const SMALL: i64 = 1 << 20;

/// How far from 0 the check in front lets an `i64` counter, its bound and its bases be: a sum of a
/// counter, [`MAX_BASES`] of them and a few small constants is below 2^63.
const WIDE: i64 = 1 << 60;

/// A loop to copy.
pub(super) struct Plan {
    head: usize,
    /// The type of the counter, its bound and the bases.
    ty: Ty,
    body: Vec<bool>,
    counter: Local,
    /// Where the counter is assigned.
    inc: (usize, usize),
    down: bool,
    /// `<` or `>`, rather than `<=` or `>=`.
    strict: bool,
    bound: Operand,
    step: i64,
    ranges: Vec<Range>,
    /// The comparisons decided, as (block, statement).
    decided: Vec<(usize, usize)>,
    /// The sign extensions of the checked indices.
    casts: Vec<Extension>,
}

/// The sign extension at (block, statement) of a sum.
type Extension = (usize, usize, Sum);

/// What the copy adds to its counter for a sum's `(bases, k)`, in a local.
type Added = (Vec<Local>, i64, Local);

/// One limit's indices: `bases + i + k` for `k` from `min` to `max`.
struct Range {
    limit: Operand,
    bases: Vec<Local>,
    min: i64,
    max: i64,
}

/// A sum of the counter, locals (in order) and a constant.
#[derive(Clone, Debug, PartialEq)]
struct Sum {
    bases: Vec<Local>,
    counter: bool,
    k: i64,
}

pub(super) fn analyse(cx: &Cx) -> Option<Plan> {
    let (func, lp) = (cx.func, cx.lp);
    let head = lp.head;
    if head == 0 || lp.size > MAX_BLOCKS || !calls_nothing(cx) {
        return None;
    }
    let body = || (0..func.blocks.len()).filter(|&b| lp.body[b]);
    if body().map(|b| func.blocks[b].stmts.len()).sum::<usize>() > MAX_STMTS {
        return None;
    }
    let Branching { cond, then } = Branching::of(cx)?;
    let defs = defs_in(cx);
    let (local, op, bound, ty) = [Ty::I32, Ty::I64].into_iter().find_map(|ty| {
        let (local, op, bound) = counter_test(cx, &defs, head, cond, ty)?;
        Some((local, op, bound, ty))
    })?;
    let (down, strict) = match op {
        BinOp::Lt => (false, true),
        BinOp::Le => (false, false),
        BinOp::Gt => (true, true),
        BinOp::Ge => (true, false),
        _ => return None,
    };
    let (inc, step) = increment(cx, &defs, local, ty)?;
    if inc.0 == head || (step < 0) != down {
        return None;
    }
    let counter = Counter {
        local,
        then,
        inc,
        after: after(cx, inc.0),
    };
    let mut plan = Plan {
        head,
        ty,
        body: lp.body.clone(),
        counter: local,
        inc,
        down,
        strict,
        bound,
        step: step.abs(),
        ranges: vec![],
        decided: vec![],
        casts: vec![],
    };
    for b in body() {
        for (s, st) in func.blocks[b].stmts.iter().enumerate() {
            if let Some((limit, cast)) = check(cx, &defs, (&counter, ty), st, (b, s)) {
                if plan.head_implies(cx, &limit, &cast.2) {
                    continue;
                }
                plan.note(limit, &cast.2);
                plan.decided.push((b, s));
                if !plan.casts.contains(&cast) {
                    plan.casts.push(cast);
                }
            }
        }
    }
    (!plan.decided.is_empty()).then_some(plan)
}

impl Plan {
    /// Whether the head tests an `i64` counter against the limit itself (`i < xs.length`, the
    /// length cast to `i64`) and the check is of the counter: LLVM removes it, and a copy of the
    /// loop would only add the check in front.
    fn head_implies(&self, cx: &Cx, limit: &Operand, sum: &Sum) -> bool {
        let Operand::Copy(d) = &self.bound else {
            return false;
        };
        let Some([(b, s)]) = cx.all.get(&d.local.0).map(Vec::as_slice) else {
            return false;
        };
        let Some(Stmt::Assign(_, Rvalue::Cast(n, Ty::I64))) = cx.func.blocks[*b].stmts.get(*s)
        else {
            return false;
        };
        let plain = sum.bases.is_empty() && sum.k == 0 && self.strict && !self.down;
        self.ty == Ty::I64 && plain && same::head_bound(cx, cx.all, limit, n)
    }

    fn note(&mut self, limit: Operand, sum: &Sum) {
        let same = |r: &&mut Range| r.limit == limit && r.bases == sum.bases;
        match self.ranges.iter_mut().find(same) {
            Some(r) => {
                r.min = r.min.min(sum.k);
                r.max = r.max.max(sum.k);
            }
            None => self.ranges.push(Range {
                limit,
                bases: sum.bases.clone(),
                min: sum.k,
                max: sum.k,
            }),
        }
    }
}

/// Whether the loop calls nothing but SIMD operations.
fn calls_nothing(cx: &Cx) -> bool {
    (cx.func.blocks.iter().zip(&cx.lp.body))
        .filter(|(_, inside)| **inside)
        .all(|(b, _)| match &b.term {
            Terminator::Call {
                callee: Callee::Extern(e),
                unwind: None,
                ..
            } => cx.externs.harmless.get(e.0 as usize) == Some(&true),
            Terminator::Call { .. } => false,
            _ => true,
        })
}

/// Whether `l` is of type `ty` and not address-taken: the pass may reason about its value.
fn register(cx: &Cx, l: Local, ty: Ty) -> bool {
    cx.func.locals.get(l.0 as usize).map(|d| d.ty) == Some(ty) && !cx.usage.get(l).address_taken
}

/// The local `op` reads whole, when it is a register of type `ty`.
fn local(cx: &Cx, op: &Operand, ty: Ty) -> Option<Local> {
    match op {
        Operand::Copy(p) if p.proj.is_empty() && register(cx, p.local, ty) => Some(p.local),
        _ => None,
    }
}

/// Whether `op` is a constant of type `ty`, or a register of it the loop does not assign.
fn invariant(cx: &Cx, defs: &Defs, op: &Operand, ty: Ty) -> bool {
    match op {
        Operand::Const(Const::Int(_), t) => *t == ty,
        _ => local(cx, op, ty).is_some_and(|l| !defs.contains_key(&l.0)),
    }
}

/// The head's test of `c`: `(i, op, D)` for `i op D`.
fn counter_test(
    cx: &Cx,
    defs: &Defs,
    head: usize,
    c: Local,
    ty: Ty,
) -> Option<(Local, BinOp, Operand)> {
    let stmts = &cx.func.blocks[head].stmts;
    let (_, Rvalue::Binary(op, x, y)) = last_def(stmts, c, stmts.len())? else {
        return None;
    };
    let counter = |op: &Operand| local(cx, op, ty).filter(|l| is_counter_candidate(defs, *l, head));
    if let Some(i) = counter(x) {
        return invariant(cx, defs, y, ty).then(|| (i, *op, y.clone()));
    }
    let swapped = match op {
        BinOp::Lt => BinOp::Gt,
        BinOp::Le => BinOp::Ge,
        BinOp::Gt => BinOp::Lt,
        BinOp::Ge => BinOp::Le,
        _ => return None,
    };
    let i = counter(y)?;
    invariant(cx, defs, x, ty).then(|| (i, swapped, x.clone()))
}

/// The one assignment of the counter in the loop and what it adds: `i = add i, S`,
/// `i = sub i, S`, or a copy of such a value computed earlier in its block.
fn increment(cx: &Cx, defs: &Defs, i: Local, ty: Ty) -> Option<((usize, usize), i64)> {
    let [(b, s)] = defs.get(&i.0)?.as_slice() else {
        return None;
    };
    let stmts = &cx.func.blocks[*b].stmts;
    let Some(Stmt::Assign(_, rv)) = stmts.get(*s) else {
        return None;
    };
    let small = |k: &i128| {
        i64::try_from(*k)
            .ok()
            .filter(|k| *k != 0 && k.abs() < SMALL)
    };
    let of_i = |op: &Operand| local(cx, op, ty) == Some(i);
    let step = |rv: &Rvalue| match rv {
        Rvalue::Binary(BinOp::Add, a, Operand::Const(Const::Int(k), _)) if of_i(a) => small(k),
        Rvalue::Binary(BinOp::Add, Operand::Const(Const::Int(k), _), a) if of_i(a) => small(k),
        Rvalue::Binary(BinOp::Sub, a, Operand::Const(Const::Int(k), _)) if of_i(a) => {
            small(k).map(|k| -k)
        }
        _ => None,
    };
    let k = match rv {
        Rvalue::Use(Operand::Copy(t)) if t.proj.is_empty() => {
            let one = defs
                .get(&t.local.0)
                .is_some_and(|d| d.len() == 1 && d[0].0 == *b);
            if !one || !register(cx, t.local, ty) {
                return None;
            }
            step(last_def(stmts, t.local, *s)?.1)?
        }
        rv => step(rv)?,
    };
    Some(((*b, *s), k))
}

/// The one assignment in the loop of local `l`, where it dominates `at`.
fn one_def<'a>(
    cx: &Cx<'a>,
    defs: &Defs,
    l: Local,
    at: (usize, usize),
) -> Option<((usize, usize), &'a Rvalue)> {
    let [(b, s)] = defs.get(&l.0)?.as_slice() else {
        return None;
    };
    let dominates = if *b == at.0 {
        *s < at.1
    } else {
        cx.doms.dominates(*b, at.0)
    };
    match cx.func.blocks[*b].stmts.get(*s) {
        Some(Stmt::Assign(p, rv)) if dominates && p.proj.is_empty() => Some(((*b, *s), rv)),
        _ => None,
    }
}

/// The check `st` at `at` makes of an index of the counter: the limit, and the sign extension
/// that is compared.
fn check(
    cx: &Cx,
    defs: &Defs,
    (counter, ty): (&Counter, Ty),
    st: &Stmt,
    at: (usize, usize),
) -> Option<(Operand, Extension)> {
    let Stmt::Assign(c, Rvalue::Binary(op, x, y)) = st else {
        return None;
    };
    let (x, n) = match op {
        BinOp::Lt => (x, y),
        BinOp::Gt => (y, x),
        _ => return None,
    };
    if !c.proj.is_empty() || !register(cx, c.local, Ty::Bool) {
        return None;
    }
    let limit = limit(cx, defs, n, at)?;
    // The sign extension, through copies.
    let (mut l, mut here) = (local(cx, x, Ty::U64)?, at);
    for _ in 0..4 {
        let (site, rv) = one_def(cx, defs, l, here)?;
        match rv {
            Rvalue::Use(op) => (l, here) = (local(cx, op, Ty::U64)?, site),
            Rvalue::Cast(op, Ty::U64) => {
                local(cx, op, ty)?;
                let sum = sum(cx, defs, (counter, ty), op, site, 0)?;
                let sees = sum.counter && guarded(cx, counter, site) && guarded(cx, counter, at);
                return sees.then_some((limit, (site.0, site.1, sum)));
            }
            _ => return None,
        }
    }
    None
}

/// `n`, read at `at`, as an operand the loop does not change: itself, or what it copies.
fn limit(cx: &Cx, defs: &Defs, n: &Operand, at: (usize, usize)) -> Option<Operand> {
    let (mut n, mut here) = (n.clone(), at);
    for _ in 0..4 {
        if invariant(cx, defs, &n, Ty::U64) {
            return Some(n);
        }
        let (site, rv) = one_def(cx, defs, local(cx, &n, Ty::U64)?, here)?;
        let Rvalue::Use(op) = rv else { return None };
        (n, here) = (op.clone(), site);
    }
    None
}

/// `op`, a value of the counter's type `ty` read at `at`, as a [`Sum`].
fn sum(
    cx: &Cx,
    defs: &Defs,
    (counter, ty): (&Counter, Ty),
    op: &Operand,
    at: (usize, usize),
    depth: u32,
) -> Option<Sum> {
    if depth > 8 {
        return None;
    }
    let of = |bases, counter, k| Sum { bases, counter, k };
    if let Operand::Const(Const::Int(k), _) = op {
        let k = i64::try_from(*k).ok().filter(|k| k.abs() < SMALL)?;
        return Some(of(vec![], false, k));
    }
    let l = local(cx, op, ty)?;
    if l == counter.local {
        return guarded(cx, counter, at).then(|| of(vec![], true, 0));
    }
    if !defs.contains_key(&l.0) {
        return Some(of(vec![l], false, 0));
    }
    let (here, rv) = one_def(cx, defs, l, at)?;
    match rv {
        Rvalue::Use(x) => sum(cx, defs, (counter, ty), x, here, depth + 1),
        Rvalue::Binary(op @ (BinOp::Add | BinOp::Sub), x, y) => {
            let a = sum(cx, defs, (counter, ty), x, here, depth + 1)?;
            let b = sum(cx, defs, (counter, ty), y, here, depth + 1)?;
            let minus = *op == BinOp::Sub;
            if (a.counter && b.counter) || (minus && (b.counter || !b.bases.is_empty())) {
                return None;
            }
            let mut bases = a.bases;
            bases.extend(b.bases);
            bases.sort_unstable_by_key(|l| l.0);
            let k = if minus { a.k - b.k } else { a.k + b.k };
            (bases.len() <= MAX_BASES && k.abs() < SMALL)
                .then(|| of(bases, a.counter || b.counter, k))
        }
        _ => None,
    }
}

/// Copy `plan`'s loop, with the check in front of both.
pub(super) fn apply(func: &mut Function, plan: &Plan) {
    let n = func.blocks.len();
    let map = copied_body(&plan.body, n);
    let new = |func: &mut Function, ty: Ty| {
        func.locals.push(LocalDecl::new(ty, None));
        Local(func.locals.len() as u32 - 1)
    };
    // The copy's `u64` counter, and what each sign extension adds to it.
    let j = new(func, Ty::U64);
    let mut added: Vec<Added> = vec![];
    for (_, _, sum) in &plan.casts {
        if !added.iter().any(|a| a.0 == sum.bases && a.1 == sum.k) {
            let l = new(func, Ty::U64);
            added.push((sum.bases.clone(), sum.k, l));
        }
    }
    for b in (0..n).filter(|&b| map[b].is_some()) {
        let mut block = func.blocks[b].clone();
        successors_mut(&mut block.term, &mut |t| {
            if let Some(&Some(m)) = map.get(t.0 as usize) {
                *t = BlockId(m);
            }
        });
        let mut set = |s: usize, rv: Rvalue| match &mut block.stmts[s] {
            Stmt::Assign(_, old) => *old = rv,
            _ => panic!("ICE: a check or sign extension is an assignment"),
        };
        for &(_, s) in plan.decided.iter().filter(|d| d.0 == b) {
            set(s, Rvalue::Use(Operand::Const(Const::Bool(true), Ty::Bool)));
        }
        for (_, s, sum) in plan.casts.iter().filter(|c| c.0 == b) {
            let same = |a: &&Added| a.0 == sum.bases && a.1 == sum.k;
            let add = added.iter().find(same).expect("ICE: every sum is added").2;
            set(*s, Rvalue::Binary(BinOp::Add, copy(j), copy(add)));
        }
        let mut locs = func.locs.get(b).cloned();
        if plan.inc.0 == b {
            let op = if plan.down { BinOp::Sub } else { BinOp::Add };
            let step = Operand::Const(Const::Int(plan.step.into()), Ty::U64);
            let at = plan.inc.1 + 1;
            block.stmts.insert(at, bin(j, op, copy(j), step));
            if let Some(l) = locs.as_mut().filter(|l| at <= l.len()) {
                let inc = l[at - 1];
                l.insert(at, inc);
            }
        }
        func.blocks.push(block);
        if !func.locs.is_empty() {
            func.locs.push(locs.unwrap_or_default());
        }
    }
    let fast = BlockId(map[plan.head].expect("ICE: loop head is in its body"));
    let entry = front(func, plan, fast, j, &added);
    enter(func, &plan.body, n, plan.head, entry);
}

fn copy(l: Local) -> Operand {
    Operand::Copy(Place::local(l))
}

fn int(k: i64) -> Operand {
    Operand::Const(Const::Int(k.into()), Ty::I64)
}

/// `op`, of type `ty`, as an `i64`, computed at the end of `stmts`.
fn wide(chain: &mut Chain, stmts: &mut Vec<Stmt>, op: Operand, ty: Ty) -> Local {
    let l = chain.local(Ty::I64);
    let value = match ty {
        Ty::I64 => Rvalue::Use(op),
        _ => Rvalue::Cast(op, Ty::I64),
    };
    stmts.push(Stmt::Assign(Place::local(l), value));
    l
}

/// `a + b`, computed at the end of `stmts`.
fn plus(chain: &mut Chain, stmts: &mut Vec<Stmt>, a: Local, b: Operand) -> Local {
    let l = chain.local(Ty::I64);
    stmts.push(bin(l, BinOp::Add, copy(a), b));
    l
}

/// Test that the `i64` in `l` is within [`WIDE`] of 0, after the statements `stmts`.
fn near_zero(chain: &mut Chain, stmts: &mut Vec<Stmt>, l: Local) {
    let mut stmts = std::mem::take(stmts);
    let above = plus(chain, &mut stmts, l, int(WIDE));
    let (at, ok) = (chain.local(Ty::U64), chain.local(Ty::Bool));
    let as_u64 = Rvalue::Cast(copy(above), Ty::U64);
    stmts.push(Stmt::Assign(Place::local(at), as_u64));
    let limit = Operand::Const(Const::Int(i128::from(WIDE) * 2), Ty::U64);
    stmts.push(bin(ok, BinOp::Le, copy(at), limit));
    chain.test(stmts, ok);
}

/// The check in front of the loop, all in `i64` (module doc): the original loop where it fails,
/// else the copy's `u64` values and the copy. Returns its first block.
fn front(func: &mut Function, plan: &Plan, fast: BlockId, j: Local, added: &[Added]) -> BlockId {
    let mut chain = Chain::new(func);
    // The counter's lowest and highest tested values.
    let mut stmts = vec![];
    let entry = wide(&mut chain, &mut stmts, copy(plan.counter), plan.ty);
    let bound = match &plan.bound {
        Operand::Const(Const::Int(k), _) => {
            let l = chain.local(Ty::I64);
            let k = Operand::Const(Const::Int(*k), Ty::I64);
            stmts.push(Stmt::Assign(Place::local(l), Rvalue::Use(k)));
            l
        }
        op => wide(&mut chain, &mut stmts, op.clone(), plan.ty),
    };
    let inner = match (plan.strict, plan.down) {
        (false, _) => bound,
        (true, false) => plus(&mut chain, &mut stmts, bound, int(-1)),
        (true, true) => plus(&mut chain, &mut stmts, bound, int(1)),
    };
    let wide_ty = plan.ty == Ty::I64;
    let sums_bases = plan.ranges.iter().any(|r| !r.bases.is_empty());
    if wide_ty && sums_bases {
        near_zero(&mut chain, &mut stmts, entry);
        near_zero(&mut chain, &mut stmts, bound);
    }
    let (lo, hi) = if plan.down {
        (inner, entry)
    } else {
        (entry, inner)
    };
    // No test of `lo <= hi`: where they are out of order the loop runs no iteration, so no
    // decided check is reached. The statements above go in front of the first test.
    let mut pre = stmts;
    // One step past the last value, unless that is the bound.
    if !plan.strict || plan.step != 1 {
        let mut stmts = std::mem::take(&mut pre);
        let ok = chain.local(Ty::Bool);
        if wide_ty {
            // Against a constant: a sum could wrap.
            stmts.push(match plan.down {
                true => bin(ok, BinOp::Ge, copy(lo), int(i64::MIN + plan.step)),
                false => bin(ok, BinOp::Le, copy(hi), int(i64::MAX - plan.step)),
            });
        } else if plan.down {
            let past = plus(&mut chain, &mut stmts, lo, int(-plan.step));
            stmts.push(bin(ok, BinOp::Ge, copy(past), int(i32::MIN.into())));
        } else {
            let past = plus(&mut chain, &mut stmts, hi, int(plan.step));
            stmts.push(bin(ok, BinOp::Le, copy(past), int(i32::MAX.into())));
        }
        chain.test(stmts, ok);
    }
    // Each sum of locals, once.
    let mut sums: Vec<(&[Local], Option<Local>)> = vec![];
    for r in &plan.ranges {
        let mut stmts = std::mem::take(&mut pre);
        let base = match sums.iter().find(|s| s.0 == r.bases.as_slice()) {
            Some(s) => s.1,
            None => {
                let mut total = None;
                for &b in &r.bases {
                    let w = wide(&mut chain, &mut stmts, copy(b), plan.ty);
                    if wide_ty {
                        near_zero(&mut chain, &mut stmts, w);
                    }
                    total = Some(match total {
                        Some(t) => plus(&mut chain, &mut stmts, t, copy(w)),
                        None => w,
                    });
                }
                sums.push((&r.bases, total));
                total
            }
        };
        let end = |chain: &mut Chain, stmts: &mut Vec<Stmt>, of: Local, k: i64| {
            let with = match base {
                Some(b) => plus(chain, stmts, of, copy(b)),
                None => of,
            };
            if k == 0 {
                with
            } else {
                plus(chain, stmts, with, int(k))
            }
        };
        let ok = chain.local(Ty::Bool);
        if wide_ty {
            let first = end(&mut chain, &mut stmts, lo, 0);
            stmts.push(bin(ok, BinOp::Ge, copy(first), int(-r.min)));
        } else {
            let first = end(&mut chain, &mut stmts, lo, r.min);
            stmts.push(bin(ok, BinOp::Ge, copy(first), int(0)));
        }
        chain.test(stmts, ok);
        let mut stmts = vec![];
        let last = end(&mut chain, &mut stmts, hi, r.max);
        let (at, ok) = (chain.local(Ty::U64), chain.local(Ty::Bool));
        let as_u64 = Rvalue::Cast(copy(last), Ty::U64);
        stmts.push(Stmt::Assign(Place::local(at), as_u64));
        stmts.push(bin(ok, BinOp::Lt, copy(at), r.limit.clone()));
        chain.test(stmts, ok);
        // `hi` is an `i32`; a sum past it may not be.
        if !wide_ty && (base.is_some() || r.max > 0) {
            let ok = chain.local(Ty::Bool);
            let top = bin(ok, BinOp::Le, copy(last), int(i32::MAX.into()));
            chain.test(vec![top], ok);
        }
    }
    let mut stmts = vec![Stmt::Assign(
        Place::local(j),
        Rvalue::Cast(copy(entry), Ty::U64),
    )];
    for (bases, k, add) in added {
        let base = sums.iter().find(|s| s.0 == bases.as_slice());
        let value = match base.and_then(|s| s.1) {
            Some(b) => {
                let total = plus(&mut chain, &mut stmts, b, int(*k));
                Rvalue::Cast(copy(total), Ty::U64)
            }
            // `k` modulo 2^64.
            None => Rvalue::Use(Operand::Const(Const::Int((*k as u64).into()), Ty::U64)),
        };
        stmts.push(Stmt::Assign(Place::local(*add), value));
    }
    chain.finish(BlockId(plan.head as u32), stmts, fast)
}
