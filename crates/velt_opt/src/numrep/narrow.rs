//! Which locals `numrep` narrows, and to what (`Plan`).
//!
//! - An `f64` local is narrowed when every definition is an integer-computable form
//!   (`Use`, a conversion of an integer, `neg`, `+ - * %`) whose operands and result are whole,
//!   never NaN and strictly within ±2^53: integer arithmetic gives exactly the double's value
//!   there. It becomes an `i32` when all its values fit, an `i64` otherwise.
//! - An `i64` local is narrowed to `i32` when every definition copies or converts a 32-bit
//!   value (step 1): a constant, a small integer, or another local narrowed to `i32`.
//! - `-0` is the one double an integer cannot hold. A local that may be `-0` is narrowed only
//!   when no read can tell `-0` from 0: comparisons, conversions to integers, ToInt32,
//!   `floatIndex`, the divisor of `%`, adding a value that is never `-0`, subtracting a
//!   non-zero one, and the operands of other narrowed definitions (whose own facts account for
//!   the `-0`). That last rule makes this a greatest fixpoint.

use rustc_hash::FxHashMap;

use velt_vir::vir::{BinOp, Function, Local, Operand, Rvalue, Stmt, Terminator, Ty, UnOp};

use super::fact::Fact;
use super::flow::{operand_ty, Flow, State};
use super::reads::{IntUse, Read, Reads};
use super::Env;
use crate::locals::Usage;

/// Why a local stays as it is (for `--report numbers`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Reason {
    /// A definition may not be a whole number.
    NotWhole,
    /// A definition may be NaN.
    MayBeNan,
    /// A definition may reach ±2^53 (its interval).
    Unbounded(f64, f64),
    /// A definition is not an integer-computable operation (a call, a load, a division).
    Form,
    /// The value may be `-0`, and a read can tell (block, statement or terminator index).
    NegZero(usize, usize),
    /// An `i64` local set from a value that is not a 32-bit integer.
    Wide,
    /// Only converted from an integer and read as a double: an integer would add conversions.
    NoGain,
}

/// The narrowing decisions for one function.
pub(super) struct Plan {
    /// Per local: its new type, when narrowed.
    pub to: Vec<Option<Ty>>,
    /// Per local: the join of the values it is assigned.
    pub range: Vec<Fact>,
    /// Facts about the operands of each narrowed definition, by (block, statement).
    pub operands: FxHashMap<(usize, usize), Vec<Fact>>,
    /// Facts about the `f64` operand of each conversion to an integer type, by (block,
    /// statement): where they are, after the branches before it (`i as usize` after `i >= 0`).
    pub casts: FxHashMap<(usize, usize), Fact>,
    /// Per candidate that stays: why.
    pub reasons: Vec<Option<Reason>>,
}

/// The locals `numrep` may narrow: non-param register `f64` locals, and `i64` ones assigned a
/// small integer somewhere, that are only ever assigned as a whole by statements.
fn candidates(func: &Function) -> Vec<bool> {
    let usage = Usage::of(func);
    let mut keep: Vec<bool> = (0..func.locals.len())
        .map(|i| {
            let l = Local(i as u32);
            let u = usage.get(l);
            i >= func.params.len()
                && matches!(func.locals[i].ty, Ty::F64 | Ty::I64)
                && usage.is_register(l)
                && u.defs > 0
                && u.partial_defs == 0
        })
        .collect();
    for b in &func.blocks {
        if let Terminator::Call { dest: Some(d), .. } = &b.term {
            keep[d.local.0 as usize] = false;
        }
    }
    keep
}

/// Decide what to narrow in `func`.
pub(super) fn plan(env: &Env, flow: &Flow, func: &Function) -> Plan {
    let n = func.locals.len();
    let cand = candidates(func);
    let mut p = Plan {
        to: vec![None; n],
        range: vec![Fact::empty(); n],
        operands: FxHashMap::default(),
        casts: FxHashMap::default(),
        reasons: vec![None; n],
    };
    let mut may_neg_zero = vec![false; n];
    let mut arith = vec![false; n];
    let mut wide = vec![false; n];
    let mut from_int32 = vec![false; n];
    let mut sources: Vec<(Local, Operand)> = vec![];
    let mut reads = Reads {
        cand: &cand,
        list: vec![],
    };
    let mut st: State = flow.scratch();
    for (bi, block) in func.blocks.iter().enumerate() {
        if !flow.load(bi, &mut st) {
            continue;
        }
        for (si, s) in block.stmts.iter().enumerate() {
            if let Stmt::Assign(d, rv) = s {
                reads.assignment(flow, func, &st, rv, d, (bi, si));
                if let Rvalue::Cast(a, to) = rv {
                    if to.is_int() && super::flow::operand_ty(func, a) == Ty::F64 {
                        if let Some(f) = flow.operand(&st, func, a) {
                            p.casts.insert((bi, si), f);
                        }
                    }
                }
                if d.proj.is_empty() && cand[d.local.0 as usize] {
                    let l = d.local;
                    arith[l.0 as usize] |= matches!(rv, Rvalue::Binary(..) | Rvalue::Unary(..));
                    wide[l.0 as usize] |= converts_wide(func, rv);
                    from_int32[l.0 as usize] |= super::int32::from_small_int(func, rv);
                    let r = flow.rvalue(&st, func, rv, func.locals[l.0 as usize].ty);
                    p.range[l.0 as usize] = p.range[l.0 as usize].join(r);
                    may_neg_zero[l.0 as usize] |= r.neg_zero;
                    let ops = operand_facts(flow, func, &st, rv);
                    if func.locals[l.0 as usize].ty == Ty::F64 {
                        if let Err(why) = f64_def(rv, r, &ops, func) {
                            p.reasons[l.0 as usize].get_or_insert(why);
                        }
                    } else {
                        match i64_source(func, rv, &ops) {
                            Ok(Some(src)) => sources.push((l, src)),
                            Ok(None) => {}
                            Err(why) => {
                                p.reasons[l.0 as usize].get_or_insert(why);
                            }
                        }
                    }
                    p.operands.insert((bi, si), ops);
                }
            } else {
                reads.statement(s, (bi, si));
            }
            flow.transfer(&mut st, func, s);
        }
        reads.terminator(env, &block.term, (bi, block.stmts.len()));
    }
    for (l, decl) in func.locals.iter().enumerate() {
        if !cand[l] || p.reasons[l].is_some() {
            continue;
        }
        if p.range[l].lo <= p.range[l].hi {
            // A conversion of a 64-bit integer stays 64 bits: no truncation, and comparisons
            // with the original need no conversion.
            let i32_ = (p.range[l].fits(Ty::I32) && !wide[l]) || decl.ty == Ty::I64;
            p.to[l] = Some(if i32_ { Ty::I32 } else { Ty::I64 });
        } else {
            // Never assigned on a reachable path: nothing to gain.
            p.reasons[l] = Some(Reason::Form);
        }
    }
    let rules = Rules {
        may_neg_zero,
        arith: (arith.iter().zip(from_memory(func)))
            .map(|(a, memory)| *a && !memory)
            .collect(),
        sources,
        reads: reads.list,
        f64_locals: func.locals.iter().map(|l| l.ty == Ty::F64).collect(),
        from_int32,
    };
    while rules.apply(&mut p) || rules.widen(&mut p) {}
    p
}

/// What `settle` checks.
struct Rules {
    may_neg_zero: Vec<bool>,
    /// Per local: some definition is arithmetic (not a copy or conversion) that may gain by itself
    /// from being an integer's ([`from_memory`]).
    arith: Vec<bool>,
    /// `i64` candidates and the locals they copy, which must become `i32` too.
    sources: Vec<(Local, Operand)>,
    reads: Vec<Read>,
    f64_locals: Vec<bool>,
    /// Per local: some definition converts a 32-bit integer (a ToInt32 result: it stays 32
    /// bits).
    from_int32: Vec<bool>,
}

impl Rules {
    /// Drop the narrowed locals that break a rule; returns whether any was dropped (the rules
    /// are applied until none is: a greatest fixpoint).
    fn apply(&self, p: &mut Plan) -> bool {
        let mut changed = false;
        let mut drop = |p: &mut Plan, l: usize, why: Reason| {
            if p.to[l].is_some() {
                p.to[l] = None;
                p.reasons[l] = Some(why);
                changed = true;
            }
        };
        for (l, src) in &self.sources {
            let ok = match src {
                Operand::Copy(q) => p.to[q.local.0 as usize] == Some(Ty::I32),
                Operand::Const(..) => true,
            };
            if !ok {
                drop(p, l.0 as usize, Reason::Wide);
            }
        }
        let mut gains = self.arith.clone();
        for r in &self.reads {
            let i = r.local.0 as usize;
            gains[i] |= match r.int_use {
                IntUse::Yes => true,
                IntUse::With(m) => p.to[m.0 as usize].is_some(),
                IntUse::No => false,
            };
            let seen = !r.blind && !r.into.is_some_and(|d| p.to[d.0 as usize].is_some());
            if self.may_neg_zero[i] && seen {
                drop(p, i, Reason::NegZero(r.at.0, r.at.1));
            }
        }
        for (i, g) in gains.iter().enumerate() {
            if self.f64_locals[i] && !g {
                drop(p, i, Reason::NoGain);
            }
        }
        changed
    }
}

impl Rules {
    /// An `i32` that feeds a 64-bit one (an operand of its definition, or compared with it)
    /// becomes 64-bit too, unless it holds ToInt32 results: one sign extension at its
    /// definition instead of one at every such use (`sum += i` with a 64-bit `sum`). Returns
    /// whether any changed.
    fn widen(&self, p: &mut Plan) -> bool {
        let mut changed = false;
        for r in &self.reads {
            let i = r.local.0 as usize;
            if p.to[i] != Some(Ty::I32) || self.from_int32[i] || !self.f64_locals[i] {
                continue;
            }
            let wide = |l: &Local| p.to[l.0 as usize] == Some(Ty::I64);
            // Also an `i32` converted to a 64-bit integer (an index): one sign extension at its
            // definition instead of one at every access.
            let feeds_wide = r.to_wide
                || match (r.into, r.int_use) {
                    (Some(d), _) => wide(&d),
                    (None, IntUse::With(m)) => wide(&m),
                    _ => false,
                };
            if feeds_wide {
                p.to[i] = Some(Ty::I64);
                changed = true;
            }
        }
        changed
    }
}

/// The locals whose every definition is a constant or computes with constants and doubles just loaded
/// (`ys[i] = xs[i] * xs[i]`, of two arrays of doubles): each operand would be converted to an integer for
/// it. It gains only where a read does.
fn from_memory(func: &Function) -> Vec<bool> {
    let all = |ok: &dyn Fn(&Rvalue) -> bool| {
        let mut out = vec![true; func.locals.len()];
        for s in func.blocks.iter().flat_map(|b| &b.stmts) {
            if let Stmt::Assign(d, rv) = s {
                out[d.local.0 as usize] &= d.proj.is_empty() && ok(rv);
            }
        }
        for b in &func.blocks {
            if let Terminator::Call { dest: Some(d), .. } = &b.term {
                out[d.local.0 as usize] = false;
            }
        }
        (0..func.params.len()).for_each(|i| out[i] = false);
        out
    };
    let loaded = all(&|rv| matches!(rv, Rvalue::Use(Operand::Copy(p)) if !p.proj.is_empty()));
    let plain = |op: &Operand| match op {
        Operand::Copy(p) => !p.proj.is_empty() || loaded[p.local.0 as usize],
        Operand::Const(..) => true,
    };
    all(&|rv| match rv {
        Rvalue::Binary(_, a, b) => plain(a) && plain(b),
        Rvalue::Unary(_, a) => plain(a),
        Rvalue::Use(Operand::Const(..)) => true,
        _ => false,
    })
}

/// Does `rv` copy or convert a 64-bit integer?
fn converts_wide(func: &Function, rv: &Rvalue) -> bool {
    match rv {
        Rvalue::Use(op) | Rvalue::Cast(op, _) => matches!(operand_ty(func, op), Ty::I64 | Ty::U64),
        _ => false,
    }
}

fn operand_facts(flow: &Flow, func: &Function, st: &State, rv: &Rvalue) -> Vec<Fact> {
    let mut ops = vec![];
    crate::visit::rvalue_operands(rv, &mut |op| {
        ops.push(flow.operand(st, func, op).unwrap_or(Fact::top(Ty::F64)))
    });
    ops
}

/// Can this definition of an `f64` local (result `r`, operands `ops`) be computed exactly with
/// integers?
fn f64_def(rv: &Rvalue, r: Fact, ops: &[Fact], func: &Function) -> Result<(), Reason> {
    if !r.integral {
        return Err(Reason::NotWhole);
    }
    if r.nan {
        return Err(Reason::MayBeNan);
    }
    if !r.exact_int() {
        return Err(Reason::Unbounded(r.lo, r.hi));
    }
    let form = match rv {
        Rvalue::Use(_) | Rvalue::Unary(UnOp::Neg, _) => true,
        Rvalue::Cast(op, Ty::F64) => {
            let t = operand_ty(func, op);
            t.is_int() || t == Ty::Bool
        }
        Rvalue::Binary(BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Rem, ..) => true,
        _ => false,
    };
    if form && ops.iter().all(Fact::exact_int) {
        Ok(())
    } else {
        Err(Reason::Form)
    }
}

/// The 32-bit value an `i64` definition copies or converts: `Ok(None)` for a constant or a
/// small integer, `Ok(Some(local))` for a local that must itself become `i32`.
fn i64_source(func: &Function, rv: &Rvalue, ops: &[Fact]) -> Result<Option<Operand>, Reason> {
    let (Rvalue::Use(op) | Rvalue::Cast(op, _)) = rv else {
        return Err(Reason::Wide);
    };
    if !ops.first().is_some_and(|f| f.fits(Ty::I32)) {
        return Err(Reason::Wide);
    }
    match op {
        Operand::Copy(p)
            if matches!(operand_ty(func, op), Ty::F64 | Ty::I64) && p.proj.is_empty() =>
        {
            Ok(Some(op.clone()))
        }
        Operand::Copy(_) if super::int32::small_int(operand_ty(func, op)) => Ok(None),
        Operand::Copy(_) => Err(Reason::Wide),
        Operand::Const(..) => Ok(None),
    }
}
