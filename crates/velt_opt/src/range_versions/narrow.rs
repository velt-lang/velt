//! Loops whose element checks test an index its type bounds: `table[b as usize]` with `b: u8`.
//!
//! The index is at most 255 there, whatever the loop does, so where the array's length is above
//! 255 every such check passes. LLVM proves it only when it knows the length as a constant or a
//! range: a table built by pushing 256 entries is 256 long, but a later write that may append
//! (`table[i] = v` at the length) makes its length a value that only grows, which LLVM does not
//! bound, and an array a function is given has no known length at all. A check costs a compare
//! and a branch per lookup (reverse-complement's inner loop, two lookups per step: 1.14-1.24x
//! the time of a check-free loop).
//!
//! Here, where the length is a local the loop does not assign (an array split into locals, or a
//! length `invariant_reads` read before the loop), one test in front of the loop, that the
//! length is above the largest index, picks a copy of the loop in which those checks are `true`.
//! Where it fails the original loop runs, unchanged, and fails where it would have. Both copies
//! compute the same values, so which one runs changes nothing but the time.
//!
//! **What an index is bounded by** ([`largest`]): every assignment of the index local, anywhere
//! in the function, is a zero extension of a `u8`, `u16`, `u32` or `bool` (`cast b as u64`, of
//! a local or of a read through a pointer), an `and` with a constant (`x & 255`), an unsigned
//! remainder by a constant (`x % 64`), a constant, or a copy of such a local; its address is never
//! taken; and it is no parameter (whose argument is a value no assignment gives). So every value
//! it ever holds is at most the largest of those bounds, wherever it is read.
//!
//! **What a decided check is**: `c = lt x, n` (or `gt n, x`) in the loop with `x` such an index,
//! assigned in the loop (one the loop does not assign makes a comparison of one value throughout),
//! and `n` a `u64` local the loop does not assign whose address is not taken: it has one value
//! through the whole loop, the one the test in front read. And it is an element's check: its
//! false edge goes to the out-of-bounds panic, or to a write's test for an append at the length
//! before it ([`element_check`]); a comparison the program makes (a digit with the radix) would
//! rarely pass the test in front, and its copy would be dead code.

use velt_vir::vir::{
    BinOp, BlockId, Const, Function, Local, Operand, Place, Proj, Rvalue, Stmt, Terminator, Ty,
};

use super::rewrite::{bin, copied_body, copy_block, enter, Chain};
use super::{defs_in, invariant, register, Cx, Decided, MAX_BLOCKS, MAX_STMTS};

/// The largest index bound taken: one of a `u32`. A larger one leaves no length that passes.
const MAX_INDEX: u64 = u32::MAX as u64;

/// A loop to copy: per length, the largest index tested against it, and the checks decided.
pub(super) struct Plan {
    head: usize,
    body: Vec<bool>,
    limits: Vec<(Local, u64)>,
    decided: Vec<Decided>,
}

pub(super) fn analyse(cx: &Cx) -> Option<Plan> {
    let (func, lp) = (cx.func, cx.lp);
    if lp.head == 0 || lp.size > MAX_BLOCKS {
        return None;
    }
    let body = || (0..func.blocks.len()).filter(|&b| lp.body[b]);
    if body().map(|b| func.blocks[b].stmts.len()).sum::<usize>() > MAX_STMTS {
        return None;
    }
    let defs = defs_in(cx);
    let mut limits: Vec<(Local, u64)> = vec![];
    let mut decided = vec![];
    for b in body() {
        for (s, st) in func.blocks[b].stmts.iter().enumerate() {
            let Stmt::Assign(c, Rvalue::Binary(op, x, y)) = st else {
                continue;
            };
            let (x, n) = match op {
                BinOp::Lt => (x, y),
                BinOp::Gt => (y, x),
                _ => continue,
            };
            let bool_dest = c.proj.is_empty()
                && func.locals.get(c.local.0 as usize).map(|d| d.ty) == Some(Ty::Bool);
            let Operand::Copy(np) = n else { continue };
            if !bool_dest || !np.proj.is_empty() || !register(cx, np.local) {
                continue;
            }
            // An index the loop does not assign makes the comparison one value through the loop
            // (`m > 32` of a length `m`): no element's check, and the backend takes it out itself.
            let varies = matches!(x, Operand::Copy(p) if defs.contains_key(&p.local.0));
            if !varies || !invariant(cx, &defs, n) || !element_check(func, b, s, c.local) {
                continue;
            }
            let Some(max) = largest(cx, x, 0) else {
                continue;
            };
            match limits.iter_mut().find(|(l, _)| *l == np.local) {
                Some((_, m)) => *m = (*m).max(max),
                None => limits.push((np.local, max)),
            }
            decided.push(Decided::Compare(b, s));
        }
    }
    (!decided.is_empty()).then(|| Plan {
        head: lp.head,
        body: lp.body.clone(),
        limits,
        decided,
    })
}

/// Whether the comparison into `c` at `(b, s)` is an element's check: the block's last
/// statement, branched on, its false edge going to the out-of-bounds panic, directly or through
/// the test a write makes for an append at the length (`eq x, n`). Other comparisons of a small
/// value with an invariant one (a digit with the radix in `parseInt`) test what the program
/// computes: the test in front would rarely pass, and the copy would be dead code.
fn element_check(func: &Function, b: usize, s: usize, c: Local) -> bool {
    let block = &func.blocks[b];
    let Terminator::Branch {
        cond: Operand::Copy(p),
        els,
        ..
    } = &block.term
    else {
        return false;
    };
    if s + 1 != block.stmts.len() || p.local != c || !p.proj.is_empty() {
        return false;
    }
    let els = els.0 as usize;
    if panics(func, els) {
        return true;
    }
    // A write's test for an append at the length: `branch (eq x, n), append, panic`.
    let next = &func.blocks[els];
    matches!(
        (next.stmts.as_slice(), &next.term),
        ([Stmt::Assign(_, Rvalue::Binary(BinOp::Eq, ..))], Terminator::Branch { els, .. })
            if panics(func, els.0 as usize)
    )
}

/// Whether every path from block `b` ends in `unreachable` after a few straight-line blocks: a
/// panic (`_Goob_u64` and the call's `unreachable` successor).
fn panics(func: &Function, mut b: usize) -> bool {
    for _ in 0..4 {
        match &func.blocks[b].term {
            Terminator::Unreachable => return true,
            Terminator::Goto(t) => b = t.0 as usize,
            Terminator::Call { next, .. } => b = next.0 as usize,
            _ => return false,
        }
    }
    false
}

/// The largest value `op` can hold (module doc, "What an index is bounded by"), if at most
/// [`MAX_INDEX`].
fn largest(cx: &Cx, op: &Operand, depth: u32) -> Option<u64> {
    if depth > 4 {
        return None;
    }
    let l = match op {
        Operand::Const(Const::Int(k), Ty::U64) => {
            return u64::try_from(k.get()).ok().filter(|&k| k <= MAX_INDEX);
        }
        Operand::Copy(p) if p.proj.is_empty() && register(cx, p.local) => p.local,
        _ => return None,
    };
    // A parameter holds its argument before any assignment: not one of the bounded values.
    if (l.0 as usize) < cx.func.params.len() {
        return None;
    }
    let sites = cx.all.get(&l.0)?;
    let mut max = 0;
    for &(b, s) in sites {
        let Some(Stmt::Assign(p, rv)) = cx.func.blocks[b].stmts.get(s) else {
            // A call's result.
            return None;
        };
        if !p.proj.is_empty() {
            return None;
        }
        max = max.max(bound_of(cx, rv, depth)?);
    }
    Some(max)
}

/// The largest value `rv`, assigned to a `u64` local, gives it.
fn bound_of(cx: &Cx, rv: &Rvalue, depth: u32) -> Option<u64> {
    // A local's type, or what a read through a pointer reads (`cast (*p as u8) as u64`).
    let ty_of = |op: &Operand| match op {
        Operand::Const(_, ty) => Some(*ty),
        Operand::Copy(p) => match p.proj.last() {
            None => cx.func.locals.get(p.local.0 as usize).map(|d| d.ty),
            Some(Proj::Deref(ty)) => Some(*ty),
            Some(_) => None,
        },
    };
    let konst = |op: &Operand| match op {
        Operand::Const(Const::Int(k), Ty::U64) => u64::try_from(k.get()).ok(),
        _ => None,
    };
    let max = match rv {
        Rvalue::Use(x) => largest(cx, x, depth + 1)?,
        Rvalue::Cast(x, Ty::U64) => match ty_of(x)? {
            Ty::Bool => 1,
            Ty::U8 => u8::MAX.into(),
            Ty::U16 => u16::MAX.into(),
            Ty::U32 => u32::MAX.into(),
            _ => return None,
        },
        Rvalue::Binary(BinOp::BitAnd, x, y) => konst(y).or_else(|| konst(x))?,
        Rvalue::Binary(BinOp::Rem, _, y) => konst(y).filter(|&k| k > 0)? - 1,
        _ => return None,
    };
    (max <= MAX_INDEX).then_some(max)
}

/// Copy `plan`'s loop with its decided checks `true`, and send every edge into its head through
/// the test of each length, which goes to the copy where all pass and to the original loop
/// elsewhere.
pub(super) fn apply(func: &mut Function, plan: &Plan) {
    let n = func.blocks.len();
    let map = copied_body(&plan.body, n);
    for b in (0..n).filter(|&b| map[b].is_some()) {
        copy_block(func, &plan.decided, &map, b);
    }
    let fast = BlockId(map[plan.head].expect("ICE: loop head is in its body"));
    let mut chain = Chain::new(func);
    for &(len, max) in &plan.limits {
        let ok = chain.local(Ty::Bool);
        let max = Operand::Const(Const::int(max.into()), Ty::U64);
        let len = Operand::Copy(Place::local(len));
        chain.test(vec![bin(ok, BinOp::Gt, len, max)], ok);
    }
    let entry = chain.finish(BlockId(plan.head as u32), vec![], fast);
    enter(func, &plan.body, n, plan.head, entry);
}
