//! Copies that join an object's web to a pointer that does escape, though nothing reads them.
//!
//! A web is every local connected by copies, wherever the copies run. `enum_sroa` makes one
//! payload local of an inlined callee's `Result`, array or error: the error path stores it in
//! the caller's memory, and the success path still copies the array into it, which nobody
//! reads there. That one dead copy kept the array on the heap, a `push` loop's length and
//! capacity with it (#4172). `dce` keeps the copy: its local is read, only not after it.

use velt_vir::vir::{Function, Local, Rvalue, Stmt, Terminator};

use super::webs::moved;
use crate::srclocs::retain_stmts;
use crate::visit::{derefs, stmt_places, successors, term_places, PlaceUse};

/// Locals per liveness run (one bit each).
const BATCH: usize = 64;

/// The most locals looked at: a function with more joined pointers keeps its webs.
const MAX_LOCALS: usize = 512;

/// Remove the copies into `locals` (and between them) that nothing reads afterwards; whether
/// any was removed.
pub(super) fn remove(func: &mut Function, locals: &[Local]) -> bool {
    let copied = copied_into(func, locals);
    if copied.is_empty() || copied.len() > MAX_LOCALS {
        return false;
    }
    let mut changed = false;
    for batch in copied.chunks(BATCH) {
        changed |= remove_batch(func, batch);
    }
    changed
}

/// Whether there may be such a copy.
pub(super) fn any(func: &Function, locals: &[Local]) -> bool {
    !locals.is_empty() && !copied_into(func, locals).is_empty()
}

/// Those of `locals` that are assigned in more than one place, one a copy, and whose address is
/// never taken: where one of the copies is dead, the local is still alive elsewhere.
fn copied_into(func: &Function, locals: &[Local]) -> Vec<Local> {
    let mut defs = vec![0u32; func.locals.len()];
    let mut copies = vec![false; func.locals.len()];
    let mut taken = vec![false; func.locals.len()];
    for block in &func.blocks {
        for s in &block.stmts {
            if let Stmt::Assign(d, rv) = s {
                if d.proj.is_empty() {
                    defs[d.local.0 as usize] += 1;
                    copies[d.local.0 as usize] |= is_copy(rv);
                }
            }
            stmt_places(s, &mut |p, use_| {
                if use_ == PlaceUse::AddrOf && !derefs(p) {
                    taken[p.local.0 as usize] = true;
                }
            });
        }
        if let Terminator::Call { dest: Some(d), .. } = &block.term {
            if d.proj.is_empty() {
                defs[d.local.0 as usize] += 1;
            }
        }
    }
    (locals.iter().copied())
        .filter(|l| {
            let i = l.0 as usize;
            let named = func.locals[i].debug.is_some();
            copies[i] && defs[i] > 1 && !taken[i] && !named
        })
        .collect()
}

fn is_copy(rv: &Rvalue) -> bool {
    moved(rv).is_some_and(|(src, _)| src.proj.is_empty())
}

/// What reads and kills of the batch's locals (bits) a statement makes.
struct Batch {
    slot: Vec<Option<u32>>,
}

impl Batch {
    fn bit(&self, l: Local) -> u64 {
        self.slot[l.0 as usize].map_or(0, |k| 1 << k)
    }

    /// The live set before `s`, from the one after it. A copy into a dead local reads nothing.
    fn before(&self, s: &Stmt, live: u64) -> u64 {
        let target = match s {
            Stmt::Assign(d, rv) if d.proj.is_empty() => Some((self.bit(d.local), is_copy(rv))),
            _ => None,
        };
        if let Some((bit, copy)) = target {
            if copy && bit != 0 && live & bit == 0 {
                return live;
            }
        }
        let mut out = live & !target.map_or(0, |(bit, _)| bit);
        stmt_places(s, &mut |p, use_| {
            if use_ == PlaceUse::Read || derefs(p) {
                out |= self.bit(p.local);
            }
        });
        out
    }

    /// The live set before `t`, from the one after it. Its result does not end a local's life
    /// here: a call that throws leaves it as it was.
    fn before_term(&self, t: &Terminator, live: u64) -> u64 {
        let mut out = live;
        term_places(t, &mut |p, use_| {
            if use_ == PlaceUse::Read || derefs(p) {
                out |= self.bit(p.local);
            }
        });
        out
    }
}

fn remove_batch(func: &mut Function, locals: &[Local]) -> bool {
    let mut slot = vec![None; func.locals.len()];
    for (k, l) in locals.iter().enumerate() {
        slot[l.0 as usize] = Some(k as u32);
    }
    let batch = Batch { slot };
    let n = func.blocks.len();
    let succs: Vec<Vec<usize>> = (func.blocks.iter())
        .map(|b| successors(&b.term).iter().map(|s| s.0 as usize).collect())
        .collect();
    let mut live_in = vec![0u64; n];
    let mut changed = true;
    while changed {
        changed = false;
        for b in (0..n).rev() {
            let block = &func.blocks[b];
            let out = succs[b].iter().fold(0, |acc, &s| acc | live_in[s]);
            let mut live = batch.before_term(&block.term, out);
            for s in block.stmts.iter().rev() {
                live = batch.before(s, live);
            }
            changed |= live != live_in[b];
            live_in[b] = live;
        }
    }
    let mut removed = false;
    for (b, after) in succs.iter().enumerate() {
        let block = &func.blocks[b];
        let out = after.iter().fold(0, |acc, &s| acc | live_in[s]);
        let mut live = batch.before_term(&block.term, out);
        // Whether each statement is a dead copy, from the last one to the first.
        let mut dead = Vec::with_capacity(block.stmts.len());
        for s in block.stmts.iter().rev() {
            dead.push(match s {
                Stmt::Assign(d, rv) if d.proj.is_empty() && is_copy(rv) => {
                    let bit = batch.bit(d.local);
                    bit != 0 && live & bit == 0
                }
                _ => false,
            });
            live = batch.before(s, live);
        }
        if dead.contains(&true) {
            removed |= retain_stmts(func, b, |_| dead.pop() != Some(true));
        }
    }
    removed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::builder::*;
    use velt_vir::vir::Ty::*;
    use velt_vir::vir::{BlockId, Callee, ExternId, Operand, Place};

    /// `a = src` in a block from which `read` decides whether `a` is read; another path assigns
    /// `a` and reads it.
    fn copies(read: bool) -> Function {
        let mut fb = FuncBuilder::export("main", &[Ptr, Bool], Ptr);
        let a = fb.local(Ptr);
        let (first, ok, err) = (fb.block(), fb.block(), fb.block());
        fb.branch(first, Local(1), ok, err);
        fb.assign(ok, a, Rvalue::Use(copy_local(Local(0))));
        match read {
            true => fb.ret(ok, copy_local(a)),
            false => fb.ret(ok, copy_local(Local(0))),
        }
        fb.assign(err, a, Rvalue::Use(int(0, Ptr)));
        fb.ret(err, copy_local(a));
        fb.finish()
    }

    fn count(f: &Function) -> usize {
        (f.blocks.iter().flat_map(|b| &b.stmts))
            .filter(|s| matches!(s, Stmt::Assign(_, Rvalue::Use(Operand::Copy(_)))))
            .count()
    }

    #[test]
    fn a_copy_nothing_reads_is_removed() {
        let mut f = copies(false);
        assert!(remove(&mut f, &[Local(2)]));
        assert_eq!(count(&f), 0);
    }

    /// `loop { if c { return a }; a = p }`, from an `a` that is null: the copy is read in the
    /// next iteration only, before it in the text.
    #[test]
    fn a_copy_the_next_iteration_reads_stays() {
        let mut fb = FuncBuilder::export("main", &[Ptr, Bool], Ptr);
        let a = fb.local(Ptr);
        let (entry, head, body, exit) = (fb.block(), fb.block(), fb.block(), fb.block());
        fb.assign(entry, a, Rvalue::Use(int(0, Ptr)));
        fb.goto(entry, head);
        fb.branch(head, Local(1), exit, body);
        fb.assign(body, a, Rvalue::Use(copy_local(Local(0))));
        fb.goto(body, head);
        fb.ret(exit, copy_local(a));
        let mut f = fb.finish();
        assert!(!remove(&mut f, &[a]));
    }

    /// `a = p; *a = 1` (and `a = null` on another path): the store reads `a`.
    #[test]
    fn a_copy_that_is_stored_through_stays() {
        let mut fb = FuncBuilder::export("main", &[Ptr, Bool], Ptr);
        let a = fb.local(Ptr);
        let (entry, ok, err) = (fb.block(), fb.block(), fb.block());
        fb.branch(entry, Local(1), ok, err);
        fb.assign(ok, a, Rvalue::Use(copy_local(Local(0))));
        fb.push(ok, Stmt::Assign(deref(a, I64), Rvalue::Use(int(1, I64))));
        fb.ret(ok, copy_local(Local(0)));
        fb.assign(err, a, Rvalue::Use(int(0, Ptr)));
        fb.ret(err, copy_local(a));
        let mut f = fb.finish();
        assert!(!remove(&mut f, &[a]));
    }

    /// A dead copy reads nothing: `b = p; a = b`, `a` dead, makes `b`'s copy dead too.
    #[test]
    fn a_copy_only_a_dead_copy_reads_is_removed() {
        let mut fb = FuncBuilder::export("main", &[Ptr, Bool], Ptr);
        let (a, b) = (fb.local(Ptr), fb.local(Ptr));
        let (entry, ok, err) = (fb.block(), fb.block(), fb.block());
        fb.branch(entry, Local(1), ok, err);
        fb.assign(ok, b, Rvalue::Use(copy_local(Local(0))));
        fb.assign(ok, a, Rvalue::Use(copy_local(b)));
        fb.ret(ok, copy_local(Local(0)));
        fb.assign(err, a, Rvalue::Use(int(0, Ptr)));
        fb.assign(err, b, Rvalue::Use(int(0, Ptr)));
        fb.ret(err, copy_local(a));
        let mut f = fb.finish();
        assert!(remove(&mut f, &[a, b]));
        assert!(f.blocks[1].stmts.is_empty());
    }

    /// `a = p` on one path, `a = null` on the other, then `tail` in the first path's block:
    /// what reads the copy, if anything does.
    fn copied_then(tail: impl FnOnce(&mut FuncBuilder, BlockId, Local)) -> Function {
        let mut fb = FuncBuilder::export("main", &[Ptr, Bool], Ptr);
        let a = fb.local(Ptr);
        let (entry, ok, err) = (fb.block(), fb.block(), fb.block());
        fb.branch(entry, Local(1), ok, err);
        fb.assign(ok, a, Rvalue::Use(copy_local(Local(0))));
        tail(&mut fb, ok, a);
        fb.assign(err, a, Rvalue::Use(int(0, Ptr)));
        fb.ret(err, copy_local(a));
        fb.finish()
    }

    /// A call from `b` to a new block returning `p`, with `dest` and, with `pad`, an unwind
    /// edge to a new block returning `a`.
    fn call(fb: &mut FuncBuilder, b: BlockId, a: Local, dest: Option<Place>, pad: bool) {
        let next = fb.block();
        fb.ret(next, copy_local(Local(0)));
        let unwind = pad.then(|| {
            let pad = fb.block();
            fb.ret(pad, copy_local(a));
            pad
        });
        let callee = Callee::Extern(ExternId(0));
        let (args, next) = (vec![], next);
        fb.term(
            b,
            Terminator::Call {
                callee,
                args,
                dest,
                next,
                unwind,
            },
        );
    }

    /// `q = &a` before the copy, and the copy read through `q` only.
    #[test]
    fn a_copy_read_through_its_address_stays() {
        let mut f = copied_then(|fb, ok, a| {
            let (q, x) = (fb.local(Ptr), fb.local(Ptr));
            fb.assign(ok, q, Rvalue::AddrOf(Place::local(a)));
            fb.assign(ok, x, Rvalue::Use(copy_place(deref(q, Ptr))));
            fb.ret(ok, copy_local(x));
        });
        assert!(!remove(&mut f, &[Local(2)]));
    }

    /// `a = call()` that throws leaves `a` as it was, and the cleanup pad returns it.
    #[test]
    fn a_copy_a_throwing_call_would_overwrite_stays() {
        let mut f = copied_then(|fb, ok, a| call(fb, ok, a, Some(Place::local(a)), true));
        assert!(!remove(&mut f, &[Local(2)]));
    }

    /// `*a = call()`: the call's result is stored through the copy.
    #[test]
    fn a_copy_a_call_stores_its_result_through_stays() {
        let mut f = copied_then(|fb, ok, a| call(fb, ok, a, Some(deref(a, I64)), false));
        assert!(!remove(&mut f, &[Local(2)]));
    }

    /// Only the cleanup pad of a call after the copy reads it.
    #[test]
    fn a_copy_only_a_cleanup_pad_reads_stays() {
        let mut f = copied_then(|fb, ok, a| call(fb, ok, a, None, true));
        assert!(!remove(&mut f, &[Local(2)]));
        // Without the pad's read, the copy goes.
        let mut f = copied_then(|fb, ok, a| call(fb, ok, a, None, false));
        assert!(remove(&mut f, &[Local(2)]));
    }

    /// A source variable keeps its copy, for a debugger to show.
    #[test]
    fn a_copy_into_a_described_variable_stays() {
        let mut f = described(copies(false), Local(2));
        assert!(!remove(&mut f, &[Local(2)]));
    }

    /// `f` with local `l` described for debuggers (a source variable).
    fn described(mut f: Function, l: Local) -> Function {
        use velt_vir::vir::{DebugTyId, LocalDebug, SrcLoc};
        let decl = SrcLoc {
            file: 0,
            line: 1,
            col: 1,
        };
        f.locals[l.0 as usize].debug = Some(Box::new(LocalDebug {
            decl,
            end: None,
            ty: DebugTyId(0),
            by_ref: false,
            param: false,
        }));
        f
    }

    #[test]
    fn a_copy_that_is_read_stays() {
        let mut f = copies(true);
        assert!(!remove(&mut f, &[Local(2)]));
        assert_eq!(count(&f), 1);
    }
}
