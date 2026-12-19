//! The ASCII copy of a loop whose `charCodeAt` calls get a cursor (`char_cursor`).
//!
//! Lowering reads a unit of an ASCII string inline and calls `charCodeAtWide` behind a test of
//! the string's words (velt_vir `lower/strings.rs`): per form, a branch whose false edge is the
//! call, `inline ? flag == 0 : units == bytes`. The loop's string stays the same in it, so the
//! test has the same answer in every iteration, but LLVM keeps it in the loop: the cursor's
//! inlined step makes the loop too large to unswitch, and the string's local, whose address the
//! step's calls take, is reloaded after each of them. A scan of ASCII text then ran 23
//! instructions a character where v0.6.0's loop, which LLVM unswitched around its runtime call,
//! ran 6 (#5228).
//!
//! So the test is made once in front of the loop: its computation (the statements the branches'
//! conditions come from) is copied there, and where every call's test passes a copy of the loop
//! runs in which those branches go to the inline read; the calls in it are unreachable. Where a
//! test fails, the original loop runs with its cursor. Both compute the same values.
//!
//! A test is copied only when it is a pure function of the string's words: each local it reads
//! is assigned once in the loop, where that dominates the read, by arithmetic that cannot trap,
//! from constants, other such locals and the words, or is not assigned in the loop at all (a
//! frozen parameter's words, read once on entry). The words are read from the string's local,
//! or through a parameter's pointer, valid in the whole call; char_cursor has proved the loop
//! assigns neither. Loops of at most [`MAX_BLOCKS`] blocks and [`MAX_STMTS`] statements are
//! copied.
//!
//! A loop inside another is copied with the whole nest when the string stays the same in the
//! outer loop too (`char_cursor` picks the outermost such loop): the test then runs once in front
//! of the nest, and the original nest is what it was. Versioning only the inner loop left the
//! test and the copy inside the outer loop, and LLVM allocated the original inner loop's
//! registers worse there: a scan of non-ASCII text in a nest ran 6 instructions a character more.

use std::collections::HashMap;

use velt_vir::vir::{
    BinOp, BlockId, Function, Local, LocalDecl, Operand, Place, Proj, Rvalue, Stmt, Terminator, Ty,
};

use super::Holder;
use crate::invariant_reads::Loop;
use crate::locals::Usage;
use crate::map_probe::region::Dominators;
use crate::noalias::add_block;
use crate::visit::successors_mut;

/// The largest loop copied, in blocks and statements.
const MAX_BLOCKS: usize = 64;
const MAX_STMTS: usize = 600;

/// One call's test: when the string is ASCII, every branch into the call goes the other way.
enum Guard {
    /// One branch into the call, on `cond`.
    One { cond: Local },
    /// Two, one per form: `form` picks the block that tests `then_cond` or the one that tests
    /// `else_cond`.
    Split {
        form: Local,
        then_cond: Local,
        else_cond: Local,
    },
}

/// What one call contributes: its test, the statements that compute it (in order), the branches
/// into the call (their blocks and where they go when the test passes).
struct Site {
    guard: Guard,
    slice: Vec<(usize, usize)>,
    holder: Holder,
    branches: Vec<(usize, BlockId)>,
}

/// A loop to copy: its calls' tests.
pub(super) struct Plan {
    sites: Vec<Site>,
}

/// The plan for the loop `lp` (one of `loops`) whose calls are `calls`, each with the holder of
/// its string, if it can be copied.
pub(super) fn plan(
    func: &Function,
    preds: &[Vec<usize>],
    doms: &Dominators,
    lp: &Loop,
    calls: &[(usize, Holder)],
) -> Option<Plan> {
    let stmts: usize = (0..func.blocks.len())
        .filter(|&b| lp.body.get(b) == Some(&true))
        .map(|b| func.blocks[b].stmts.len())
        .sum();
    if lp.size > MAX_BLOCKS || stmts > MAX_STMTS || lp.head == 0 {
        return None;
    }
    let usage = Usage::of(func);
    let mut sites = vec![];
    for &(call, holder) in calls {
        sites.push(site(func, preds, doms, &usage, lp, call, holder)?);
    }
    Some(Plan { sites })
}

/// The test of the call in block `call`, of the string `holder` holds.
fn site(
    func: &Function,
    preds: &[Vec<usize>],
    doms: &Dominators,
    usage: &Usage,
    lp: &Loop,
    call: usize,
    holder: Holder,
) -> Option<Site> {
    match holder {
        Holder::Local(_) => {}
        Holder::Memory(root) if (root.0 as usize) < func.params.len() => {}
        _ => return None,
    }
    let inside = |b: usize| lp.body.get(b) == Some(&true);
    // A branch into the call from block `p`: its condition, and where it goes otherwise.
    let into = |p: usize| -> Option<(Local, BlockId)> {
        match &func.blocks[p].term {
            Terminator::Branch {
                cond: Operand::Copy(c),
                then,
                els,
            } if inside(p) && c.proj.is_empty() && els.0 as usize == call && *then != *els => {
                Some((c.local, *then))
            }
            _ => None,
        }
    };
    let mut slicer = Slicer {
        func,
        doms,
        usage,
        lp,
        holder,
        order: vec![],
        seen: HashMap::new(),
        visiting: vec![],
    };
    let (guard, branches) = match *preds[call].as_slice() {
        [p] => {
            let (cond, pass) = into(p)?;
            slicer.local(cond, (p, usize::MAX))?;
            (Guard::One { cond }, vec![(p, pass)])
        }
        [p, q] => {
            let ((pc, pp), (qc, qp)) = (into(p)?, into(q)?);
            let (&[d], &[e]) = (preds[p].as_slice(), preds[q].as_slice()) else {
                return None;
            };
            let Terminator::Branch {
                cond: Operand::Copy(f),
                then,
                els,
            } = &func.blocks[d].term
            else {
                return None;
            };
            if d != e || !inside(d) || !f.proj.is_empty() {
                return None;
            }
            let (then_cond, else_cond) = match (then.0 as usize, els.0 as usize) {
                (t, el) if t == p && el == q => (pc, qc),
                (t, el) if t == q && el == p => (qc, pc),
                _ => return None,
            };
            slicer.local(f.local, (d, usize::MAX))?;
            slicer.local(pc, (p, usize::MAX))?;
            slicer.local(qc, (q, usize::MAX))?;
            let guard = Guard::Split {
                form: f.local,
                then_cond,
                else_cond,
            };
            (guard, vec![(p, pp), (q, qp)])
        }
        _ => return None,
    };
    Some(Site {
        guard,
        slice: slicer.order,
        holder,
        branches,
    })
}

/// Collects the statements a test's value comes from ([`site`]).
struct Slicer<'f> {
    func: &'f Function,
    doms: &'f Dominators,
    usage: &'f Usage,
    lp: &'f Loop,
    holder: Holder,
    /// The statements, each after those it reads.
    order: Vec<(usize, usize)>,
    /// Per local sliced, its statement.
    seen: HashMap<Local, (usize, usize)>,
    /// The locals whose computation is being sliced.
    visiting: Vec<Local>,
}

impl Slicer<'_> {
    /// Slice local `l`, read at statement `at` (`usize::MAX`: the block's terminator).
    fn local(&mut self, l: Local, at: (usize, usize)) -> Option<()> {
        let def = match self.seen.get(&l) {
            Some(&d) => d,
            // Read by its own computation: a value carried from the last iteration.
            None if self.visiting.contains(&l) => return None,
            None => {
                // Not assigned in the loop: the value it had in front of it (a word a parameter's
                // reads hoisted there, say), read there as it is.
                let Some(d) = self.def(l)? else {
                    return self.assigned_before(l).then_some(());
                };
                self.visiting.push(l);
                let Stmt::Assign(_, rv) = &self.func.blocks[d.0].stmts[d.1] else {
                    return None;
                };
                match rv {
                    Rvalue::Use(a) | Rvalue::Cast(a, _) | Rvalue::Unary(_, a) => {
                        self.operand(a, d)?;
                    }
                    Rvalue::Binary(op, a, b)
                        if !matches!(op, BinOp::Div | BinOp::Rem | BinOp::PtrAdd) =>
                    {
                        self.operand(a, d)?;
                        self.operand(b, d)?;
                    }
                    _ => return None,
                }
                if let Rvalue::Cast(_, ty) = rv {
                    if !(ty.is_int() || *ty == Ty::Bool) {
                        return None;
                    }
                }
                self.visiting.pop();
                self.seen.insert(l, d);
                self.order.push(d);
                d
            }
        };
        // The assignment runs before the read in every iteration.
        let before = match def.0 == at.0 {
            true => def.1 < at.1,
            false => self.doms.dominates(def.0, at.0),
        };
        before.then_some(())
    }

    /// The one assignment of `l` in the loop (`Some(None)` when there is none), of an integer or a
    /// flag, when nothing else writes it.
    fn def(&self, l: Local) -> Option<Option<(usize, usize)>> {
        let u = self.usage.locals.get(l.0 as usize)?;
        let ty = self.func.locals[l.0 as usize].ty;
        if u.address_taken || u.partial_defs > 0 || !(ty.is_int() || ty == Ty::Bool) {
            return None;
        }
        let mut found = None;
        for (b, block) in self.func.blocks.iter().enumerate() {
            if self.lp.body.get(b) != Some(&true) {
                continue;
            }
            for (s, stmt) in block.stmts.iter().enumerate() {
                if let Stmt::Assign(dest, _) = stmt {
                    if dest.local == l && found.replace((b, s)).is_some() {
                        return None;
                    }
                }
            }
            if let Terminator::Call { dest: Some(d), .. } = &block.term {
                if d.local == l {
                    return None;
                }
            }
        }
        Some(found)
    }

    /// An operand of the statement `at`: a constant, a sliced local or a word of the string.
    fn operand(&mut self, op: &Operand, at: (usize, usize)) -> Option<()> {
        match op {
            Operand::Const(..) => Some(()),
            Operand::Copy(p) if p.proj.is_empty() => self.local(p.local, at),
            Operand::Copy(p) => {
                let w = word(self.func, self.holder, p)?;
                (w.proj.first().is_some_and(|q| matches!(q, Proj::Deref(_)))
                    || self.assigned_before(w.local))
                .then_some(())
            }
        }
    }

    /// Whether `l` is assigned on every way into the loop, so that the test in front of it may
    /// read it (vir invariant 6, as velt_vir's verifier checks it): a parameter, or a local that
    /// a block outside the loop dominating its head assigns, takes the address of or receives a
    /// call's result in. The way in from outside passes that block.
    fn assigned_before(&self, l: Local) -> bool {
        if (l.0 as usize) < self.func.params.len() {
            return true;
        }
        let head = self.lp.head;
        let direct = |p: &Place| {
            p.local == l && !p.proj.first().is_some_and(|q| matches!(q, Proj::Deref(_)))
        };
        self.func.blocks.iter().enumerate().any(|(b, block)| {
            if b == head || self.lp.body.get(b) == Some(&true) || !self.doms.dominates(b, head) {
                return false;
            }
            let in_stmts = block.stmts.iter().any(|s| match s {
                Stmt::Assign(dest, rv) => {
                    direct(dest) || matches!(rv, Rvalue::AddrOf(p) if direct(p))
                }
                _ => false,
            });
            in_stmts || matches!(&block.term, Terminator::Call { dest: Some(d), .. } if direct(d))
        })
    }
}

/// `p` as a read of a word of the string `holder` holds, from in front of the loop: the
/// string's local's field, or the field behind the parameter's pointer.
fn word(func: &Function, holder: Holder, p: &Place) -> Option<Place> {
    match (holder, p.proj.as_slice()) {
        (Holder::Local(l), [Proj::Field(_)]) if p.local == l => Some(p.clone()),
        (Holder::Local(l), [Proj::Deref(_), Proj::Field(k)]) => {
            matches!(super::holder_of(func, p.local, 4), Holder::Local(m) if m == l).then(|| {
                Place {
                    local: l,
                    proj: vec![Proj::Field(*k)],
                }
            })
        }
        (Holder::Memory(root), [Proj::Deref(_), Proj::Field(_)]) => {
            let same = p.local == root
                || matches!(super::holder_of(func, p.local, 4), Holder::Memory(r) if r == root);
            same.then(|| Place {
                local: root,
                proj: p.proj.clone(),
            })
        }
        _ => None,
    }
}

/// Copy the loop `lp` of `plan` and put its sites' tests on the way into it: every edge into
/// `entry` (the block in front of the loop, which goes to its head) goes through them, to the
/// copy where all pass and to `entry` otherwise. `inner` are the blocks added in front of the
/// loops inside it, which the copy takes too.
pub(super) fn apply(
    func: &mut Function,
    lp: &Loop,
    plan: &Plan,
    entry: BlockId,
    inner: &[BlockId],
) {
    let n = func.blocks.len();
    // The copy of each block of the loop (the body covers the blocks there were when it was
    // found; of those added since, only the ones in front of its inner loops are in it).
    let mut map = vec![None; n];
    let mut next = n as u32;
    for (b, m) in map.iter_mut().enumerate() {
        if lp.body.get(b) == Some(&true) || inner.contains(&BlockId(b as u32)) {
            *m = Some(BlockId(next));
            next += 1;
        }
    }
    for b in 0..n {
        let Some(copy) = map[b] else {
            continue;
        };
        let mut block = func.blocks[b].clone();
        let locs = func.locs.get(b).cloned();
        // The calls' copies are left with no way in (`simplify_cfg` removes them).
        for site in &plan.sites {
            if let Some(&(_, pass)) = site.branches.iter().find(|&&(p, _)| p == b) {
                block.term = Terminator::Goto(pass);
            }
        }
        successors_mut(&mut block.term, &mut |t| {
            if let Some(&Some(m)) = map.get(t.0 as usize) {
                *t = m;
            }
        });
        func.blocks.push(block);
        if !func.locs.is_empty() {
            func.locs.push(locs.unwrap_or_default());
        }
        debug_assert_eq!(func.blocks.len() as u32 - 1, copy.0);
    }
    let fast = map[lp.head].expect("ICE: a loop's head is in its body");
    let first = BlockId(func.blocks.len() as u32);
    let mut pass = fast;
    // The tests, built from the last: each passes on to the one built before it.
    for site in plan.sites.iter().rev() {
        pass = test(func, site, pass, entry);
    }
    debug_assert!(pass.0 >= first.0);
    for b in 0..first.0 as usize {
        successors_mut(&mut func.blocks[b].term, &mut |t| {
            if *t == entry {
                *t = pass;
            }
        });
    }
}

/// The blocks of `site`'s test: to `pass` where it passes, to `fail` otherwise. Returns the first.
fn test(func: &mut Function, site: &Site, pass: BlockId, fail: BlockId) -> BlockId {
    let mut fresh: HashMap<Local, Local> = HashMap::new();
    let mut stmts = vec![];
    for &(b, s) in &site.slice {
        let Stmt::Assign(dest, rv) = &func.blocks[b].stmts[s] else {
            unreachable!("ICE: a sliced statement is an assignment");
        };
        let (dest, mut rv) = (dest.local, rv.clone());
        let op = |op: &mut Operand, fresh: &HashMap<Local, Local>, func: &Function| match op {
            Operand::Copy(p) if p.proj.is_empty() => {
                // A local the loop does not assign stays itself.
                p.local = fresh.get(&p.local).copied().unwrap_or(p.local);
            }
            Operand::Copy(p) => {
                *p = word(func, site.holder, p).expect("ICE: a sliced read is of a word");
            }
            Operand::Const(..) => {}
        };
        match &mut rv {
            Rvalue::Use(a) | Rvalue::Cast(a, _) | Rvalue::Unary(_, a) => op(a, &fresh, func),
            Rvalue::Binary(_, a, b) => {
                op(a, &fresh, func);
                op(b, &fresh, func);
            }
            _ => unreachable!("ICE: a sliced statement computes"),
        }
        let t = Local(func.locals.len() as u32);
        func.locals
            .push(LocalDecl::new(func.locals[dest.0 as usize].ty, None));
        fresh.insert(dest, t);
        stmts.push(Stmt::Assign(Place::local(t), rv));
    }
    let cond = |l: Local| Operand::Copy(Place::local(fresh.get(&l).copied().unwrap_or(l)));
    match site.guard {
        Guard::One { cond: c } => {
            let term = Terminator::Branch {
                cond: cond(c),
                then: pass,
                els: fail,
            };
            add_block(func, stmts, term)
        }
        Guard::Split {
            form,
            then_cond,
            else_cond,
        } => {
            let (f, t, e) = (cond(form), cond(then_cond), cond(else_cond));
            let first = add_block(func, stmts, Terminator::Unreachable);
            let then = add_block(func, vec![], branch(t, pass, fail));
            let els = add_block(func, vec![], branch(e, pass, fail));
            func.blocks[first.0 as usize].term = branch(f, then, els);
            first
        }
    }
}

fn branch(cond: Operand, then: BlockId, els: BlockId) -> Terminator {
    Terminator::Branch { cond, then, els }
}
