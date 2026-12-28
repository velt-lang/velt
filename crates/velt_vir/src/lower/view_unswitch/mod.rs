//! Loops over a plain array of a view type run as in a program without views (#1485).
//!
//! On a view type every length, element access and growing push tests the view bit of the
//! array's header (array_view.rs), and the view side calls the prelude's helpers. A plain
//! array never takes that side, but the calls on it are in the loop, so the backend must assume
//! they write memory: it reloads the header's length and data on every step and checks the
//! bounds again.
//!
//! So every loop with view tests is *versioned* when the function is finished: the loop is
//! lowered once more as a copy without the view side, which the original loop, kept for views,
//! still has.
//! - A test of a box held in a local the loop does not change (by assignment, or through the
//!   local's address, which must not escape: `view_unswitch/addrs.rs`) is false in the copy, and a
//!   test before the loop picks the copy when the box is not a view. That is sound because the
//!   bit of a box never gets set once the box exists: a view is made only as a new box
//!   (`array_view_new`), and a plain array stays plain whatever is done to it (a push
//!   reallocates its buffer, which is never at an odd address), while a view may become plain
//!   (`view_materialize`).
//! - Any other test (a box in an object field, an element, a variable the loop or a closure may
//!   assign) stays in the copy, but when it finds a view the copy goes on in the original loop
//!   at the same point, its locals handed over (a local whose address the loop takes is not
//!   copied but shared, so the pointers to it stay valid). The copy has no call on the view
//!   side, so the backend keeps a plain array's header in registers there.
//! - An element access whose index is not below the header's length (a view's is 0) goes on
//!   in the original there too, whatever its box. So the copy reads only a plain array's
//!   element, with no way on from the test where the index may be past the length: the index
//!   is known to be below it after the test, which lets `velt_opt` keep it an integer.
//! - Except where the copy knows the header is plain (view_unswitch/plain.rs): the same header
//!   a test before found plain, with nothing in between that may write memory. A view test of
//!   it is false in the copy, and an access past its length is a plain array's, which is only
//!   the out-of-bounds error, as in a program without views.
//!
//! Tuple views (tuple_view.rs) are versioned too, on another fact: a tuple's view word holds a
//! counted reference to its `TupleView` object, so while no such object is alive
//! (`tupleViewsLive`, a count std keeps in a static atomic) no tuple is a view.
//! - A test before the loop enters the copy only while none is alive, and in the copy every test
//!   of a tuple's view word is false.
//! - A call in the copy that may run code may make a view (a conversion from `any` is a call of
//!   std's `tupleViewNew`): after it the copy goes on only while none is alive, else in the
//!   original at the same point, as a test that leaves does. A runtime function that calls no
//!   code back, a quiet function and the drop of a value whose drop runs no code are no such
//!   calls (`may_make_tuple_view`). A view made on another thread is no value this loop reads:
//!   a value reaches another thread transferred (a view goes as a plain tuple) or in a
//!   `shared`, which the loop reads through calls.
//! - In such a version a local whose address only goes straight into its block's call (`&t`
//!   handed to drop glue) is the copy's own, as the other locals are, so that velt_opt pairs the
//!   copy's retains and releases (borrowed_copies) as in a program without views.
//!
//! The backend should compile the copy as it would the loop of a program without views: the
//! copy's blocks are in the order the backend's own loop versioning leaves a copy in (reverse
//! postorder), and the way from the test before the loop into the original calls std's
//! `viewCold` (`@cold`, view_table.rs), so that the original is the rare loop (the LLVM backend then
//! lays the copy out first and keeps the copy's constants in registers).

use rustc_hash::{FxHashMap, FxHashSet};

use super::hook_calls::Construct;
mod addrs;
mod handover;
mod joins;
mod notes;
pub(super) mod plain;
mod runs;

use super::FnLower;
use crate::vir::{self, BlockId, Local, Operand, Place, Proj, Rvalue, Terminator, Ty};
use handover::HandOver;
pub(in crate::lower) use notes::ViewLoops;

impl FnLower<'_, '_> {
    /// The branch that ends `b`, copied with `tests`, where the copy goes one way only: a plain array
    /// past its length is past it at the bounds check too, and an empty one is no view.
    fn one_way(&self, b: BlockId, tests: &Tests, proven: &plain::Proven) -> Option<BlockId> {
        let branch = |b: BlockId| match &self.blocks[b.0 as usize].1 {
            Some(Terminator::Branch {
                cond: Operand::Copy(p),
                then,
                els,
            }) if p.proj.is_empty() => Some((p.local, *then, *els)),
            _ => None,
        };
        let (cond, then, els) = branch(b)?;
        if let Some(slow) = self.view_loops.again.get(&cond) {
            return tests.slows.contains(slow).then_some(els);
        }
        if !self.view_loops.zeros.contains(&cond) {
            return None;
        }
        let (is, _, on) = branch(then)?;
        let plain = tests.plain.contains(&is) || proven.tests.contains(&then);
        (plain && on == els).then_some(els)
    }

    /// Are there loops [`Self::version_view_loops`] would version?
    pub(super) fn has_view_loops(&self) -> bool {
        let l = &self.view_loops;
        !l.tests.is_empty() || !l.slows.is_empty() || !l.tuples.is_empty()
    }

    /// The first block of a loop about to be lowered (for [`Self::note_loop`]).
    pub(super) fn loop_start(&self) -> u32 {
        self.blocks.len() as u32
    }

    /// A loop with header `header` was lowered into the blocks from `first` on.
    pub(super) fn note_loop(&mut self, header: BlockId, first: u32) {
        if !self.cx.boxing.array_views.is_empty() || !self.cx.boxing.tuple_views.is_empty() {
            let end = self.blocks.len() as u32;
            self.view_loops.loops.push((header, first, end));
        }
    }

    /// Version the loops of the module docs, outermost first; a loop inside one versioned for
    /// a box is not versioned for it again.
    pub(super) fn version_view_loops(&mut self, params: usize) {
        if !self.has_view_loops() {
            return;
        }
        let versions = self.view_loop_versions();
        self.view_loops.loops.clear();
        for mut v in versions {
            if v.h == BlockId(0) {
                let body = self.split_entry();
                let first = v.region.iter_mut().filter(|b| **b == v.h);
                first.for_each(|b| *b = body);
                v.h = body;
            }
            self.version(&v, params);
        }
    }

    /// The loops [`Self::version_view_loops`] versions, in order. Versioning one changes no
    /// fact the choice of a later one reads (those blocks are outside its range, and the
    /// copies come after every range), so they are all chosen first.
    pub(super) fn view_loop_versions(&self) -> Vec<Version> {
        let mut out = vec![];
        let mut loops = self.view_loops.loops.clone();
        loops.sort_by_key(|&(_, first, end)| (first, std::cmp::Reverse(end)));
        let addrs = self.addresses();
        // The blocks using each test (the copies made below are in no loop's range).
        let mut tested: FxHashSet<Local> = self.view_loops.tests.iter().map(|x| x.0).collect();
        tested.extend(self.view_loops.slows.iter().copied());
        tested.extend(self.view_loops.tuples.iter().copied());
        let uses = self.test_uses(&tested);
        let mut handled: FxHashSet<Local> = FxHashSet::default();
        let natural = |&(h, first, end): &(BlockId, u32, u32)| {
            Some((h, self.natural_loop(h, first, end)?.into_iter().collect()))
        };
        let naturals: Vec<joins::Natural> = loops.iter().filter_map(natural).collect();
        for (h, first, end) in loops {
            let Some(region) = self.natural_loop(h, first, end) else {
                continue;
            };
            let inner = (naturals.iter())
                .filter(|(o, _)| *o != h && region.contains(o))
                .cloned()
                .collect();
            let used_here = |t: &Local| {
                uses.get(t)
                    .is_some_and(|bs| region.iter().any(|b| bs.contains(b)))
            };
            let here: Vec<(Local, Option<(Local, Ty)>)> = self
                .view_loops
                .tests
                .iter()
                .filter(|(t, _)| !handled.contains(t) && used_here(t))
                .copied()
                .collect();
            let tuples: FxHashSet<Local> = (self.view_loops.tuples.iter())
                .filter(|t| !handled.contains(t) && used_here(t))
                .copied()
                .collect();
            let slows: FxHashSet<Local> = (self.view_loops.slows.iter())
                .filter(|t| !handled.contains(t) && used_here(t))
                .copied()
                .collect();
            if here.is_empty() && slows.is_empty() && tuples.is_empty() {
                continue;
            }
            handled.extend(tuples.iter().copied());
            let mut seen = FxHashSet::default();
            // The boxes of the accesses too, in the order of their tests.
            let mut read: Vec<(Local, (Local, Ty))> = (slows.iter())
                .filter_map(|t| Some((*t, held_box(self.view_loops.hdrs.get(t)?)?)))
                .filter(|(_, (b, _))| self.locals[b.0 as usize].ty == Ty::Ptr)
                .collect();
            read.sort_unstable_by_key(|(t, _)| t.0);
            let boxes: Vec<(Local, Ty)> = here
                .iter()
                .filter_map(|(_, held)| *held)
                .chain(read.into_iter().map(|(_, held)| held))
                .filter(|(b, _)| seen.insert(*b))
                .filter(|(b, _)| !region.iter().any(|&r| self.block_assigns(r, *b)))
                .filter(|(b, _)| !self.written_through(*b, &region, &addrs))
                .collect();
            type Test = (Local, Option<(Local, Ty)>);
            let (plain, leave): (Vec<&Test>, Vec<_>) = here.iter().partition(|(_, held)| {
                held.is_some_and(|(b, _)| boxes.iter().any(|(x, _)| *x == b))
            });
            let plain: FxHashSet<Local> = plain.iter().map(|x| x.0).collect();
            let leave: FxHashSet<Local> = leave.iter().map(|x| x.0).collect();
            // The loops inside this one are versioned with it (the copy holds theirs, and the
            // original runs only for a view).
            handled.extend(here.iter().map(|x| x.0));
            handled.extend(slows.iter().copied());
            let tests = Tests {
                plain,
                leave,
                slows,
                tuples,
            };
            out.push(Version {
                h,
                region,
                boxes,
                tests,
                inner,
                run: false,
            });
        }
        out.extend(self.view_runs(&handled));
        out
    }

    /// The blocks of the loop with header `h` among the live blocks `first..end`: those
    /// reached from `h` that reach `h` again, when the loop is entered only through `h`.
    fn natural_loop(&self, h: BlockId, first: u32, end: u32) -> Option<Vec<BlockId>> {
        let inr = |b: BlockId| b.0 >= first && b.0 < end && self.live[b.0 as usize];
        if !inr(h) {
            return None;
        }
        let succ = |b: BlockId| match &self.blocks[b.0 as usize].1 {
            Some(t) => super::cfg::successors(t),
            None => super::cfg::Successors::new(),
        };
        // Reached from the header.
        let mut fwd = FxHashSet::default();
        let mut work = vec![h];
        while let Some(b) = work.pop() {
            if fwd.insert(b) {
                work.extend(succ(b).into_iter().filter(|&s| inr(s)));
            }
        }
        // Of those, the ones reaching the header again.
        let mut back = FxHashSet::default();
        back.insert(h);
        let mut grew = true;
        while grew {
            grew = false;
            for &b in &fwd {
                if !back.contains(&b) && succ(b).iter().any(|s| back.contains(s)) {
                    back.insert(b);
                    grew = true;
                }
            }
        }
        if !fwd.iter().any(|&b| succ(b).contains(&h)) {
            return None;
        }
        // Entered only through the header.
        for (i, (_, t)) in self.blocks.iter().enumerate() {
            let b = BlockId(i as u32);
            if !self.live[i] || back.contains(&b) {
                continue;
            }
            let into = t.iter().flat_map(super::cfg::successors);
            if into.filter(|s| back.contains(s)).any(|s| s != h) {
                return None;
            }
        }
        let mut region: Vec<BlockId> = back.into_iter().collect();
        region.sort_by_key(|b| b.0);
        Some(region)
    }

    /// The blocks of the loop `inside` (header `h`) in reverse postorder, successors visited in
    /// their terminator's order: the order the backend's own loop versioning gives a copy, so
    /// that the copy's blocks are laid out as the loop's would be in a program without views.
    fn loop_rpo(&self, h: BlockId, inside: &FxHashSet<BlockId>) -> Vec<BlockId> {
        let succ = |b: BlockId| match &self.blocks[b.0 as usize].1 {
            Some(t) => super::cfg::successors(t),
            None => super::cfg::Successors::new(),
        };
        let mut post = Vec::with_capacity(inside.len());
        let mut seen = FxHashSet::default();
        seen.insert(h);
        let mut stack = vec![(h, succ(h), 0)];
        while let Some((b, ss, i)) = stack.last_mut() {
            match ss.get(*i).copied() {
                Some(s) => {
                    *i += 1;
                    if inside.contains(&s) && seen.insert(s) {
                        let next = succ(s);
                        stack.push((s, next, 0));
                    }
                }
                None => {
                    post.push(*b);
                    stack.pop();
                }
            }
        }
        post.reverse();
        post
    }

    /// Does block `b` assign the local `l` (as a whole)?
    fn block_assigns(&self, b: BlockId, l: Local) -> bool {
        let (stmts, term) = &self.blocks[b.0 as usize];
        let whole = |p: &Place| p.local == l && p.proj.is_empty();
        stmts
            .iter()
            .any(|s| matches!(s, vir::Stmt::Assign(p, _) if whole(p)))
            || matches!(term, Some(Terminator::Call { dest: Some(p), .. }) if whole(p))
    }

    /// Might the loop `region` change the local `l` through its address?
    fn written_through(
        &self,
        l: Local,
        region: &[BlockId],
        addrs: &FxHashMap<Local, Option<Vec<Local>>>,
    ) -> bool {
        let Some(held) = addrs.get(&l) else {
            return false;
        };
        let Some(held) = held else {
            return true;
        };
        let mut seen = region.iter().any(|&b| {
            self.blocks[b.0 as usize].0.iter().any(|s| {
                matches!(s, vir::Stmt::Assign(_, Rvalue::AddrOf(p))
                    if p.local == l && !matches!(p.proj.first(), Some(Proj::Deref(_))))
            })
        });
        let mut note = |x: &mut Local| seen |= held.contains(x);
        for &b in region {
            let (mut stmts, mut term) = self.blocks[b.0 as usize].clone();
            stmts.iter_mut().for_each(|s| stmt_locals(s, &mut note));
            term.iter_mut().for_each(|t| term_locals(t, &mut note));
        }
        seen
    }

    /// Copy the loop `region` (header `h`) with its tests as `tests` says, and enter the copy
    /// from before the loop when none of `boxes` (their header type each) is a view.
    fn version(
        &mut self,
        Version {
            h,
            region,
            boxes,
            tests,
            inner,
            run,
        }: &Version,
        params: usize,
    ) {
        let h = *h;
        let Tests {
            plain,
            leave,
            slows,
            tuples,
        } = tests;
        let inside: FxHashSet<BlockId> = region.iter().copied().collect();
        let copies = self.blocks.len();
        let mut map = FxHashMap::default();
        for b in self.loop_rpo(h, &inside) {
            let c = self.new_block();
            self.live[c.0 as usize] = true;
            map.insert(b, c);
        }
        // The copy's own locals: those only the loop mentions (not the parameters, nor a poll
        // function's inputs, which the state gives the body unassigned: async_fn) are new in
        // the copy, so that each temporary keeps its single assignment. A local whose address
        // the loop takes (a string buffer, a `let` a closure captures) is shared: the copy's
        // pointers to it stay valid in the original when the copy goes on there.
        let mut outside: FxHashSet<Local> = region
            .iter()
            .flat_map(|b| &self.blocks[b.0 as usize].0)
            .filter_map(|s| match s {
                vir::Stmt::Assign(_, Rvalue::AddrOf(p))
                    if !matches!(p.proj.first(), Some(Proj::Deref(_))) =>
                {
                    Some(p.local)
                }
                _ => None,
            })
            .collect();
        // In a version for tuple views, a local whose address only goes straight into its
        // block's call (`&t` to drop glue) is the copy's own, so that velt_opt sees each loop's
        // borrowed copies on their own (borrowed_copies): no pointer to it is live where the
        // copy goes on in the original.
        if !tuples.is_empty() {
            let lent = self.lent_to_calls(region);
            outside.retain(|l| !lent.contains(l));
        }
        outside.extend(self.poll_inputs());
        for (i, (stmts, term)) in self.blocks.iter_mut().enumerate().take(copies) {
            if self.live[i] && !inside.contains(&BlockId(i as u32)) {
                let mut note = |l: &mut Local| {
                    outside.insert(*l);
                };
                stmts.iter_mut().for_each(|s| stmt_locals(s, &mut note));
                term.iter_mut().for_each(|t| term_locals(t, &mut note));
            }
        }
        let mut fresh = FxHashMap::default();
        let mut copied = vec![];
        // The accesses past the length of an array known plain: only the range error.
        let proven = self.plain_headers(h, region, boxes, tests, params);
        let (mut errors, mut added) = (FxHashMap::default(), vec![]);
        for &b in region {
            let past = branch_on(&self.blocks, b).and_then(|c| self.view_loops.past.get(&c));
            if let Some(&past) = past.filter(|_| proven.slows.contains(&b)) {
                let c = self.new_block();
                self.live[c.0 as usize] = true;
                map.insert(past, c);
                errors.insert(b, past);
                added.push(past);
            }
        }
        for &b in region.iter().chain(&added) {
            let (mut stmts, mut term) = self.blocks[b.0 as usize].clone();
            let mut rename = |l: &mut Local| {
                if l.0 as usize >= params && !outside.contains(l) {
                    *l = *fresh.entry(*l).or_insert_with(|| {
                        let d = self.locals[l.0 as usize].clone();
                        self.locals.push(d);
                        Local(self.locals.len() as u32 - 1)
                    });
                }
            };
            stmts.iter_mut().for_each(|s| stmt_locals(s, &mut rename));
            term.iter_mut().for_each(|t| term_locals(t, &mut rename));
            copied.push((b, stmts, term));
        }
        let named = |set: &FxHashSet<Local>, o: &Operand| {
            set.iter()
                .any(|&p| is_local(o, p) || fresh.get(&p).is_some_and(|&q| is_local(o, q)))
        };
        // Where the copy goes on in the original, the original's locals take the values of the
        // copy's that are live there (and assigned on every way there).
        let hand = match leave.is_empty() && slows.is_empty() && tuples.is_empty() {
            true => HandOver::default(),
            false => HandOver::of(&self.blocks, h, region, fresh.keys().copied()),
        };
        let one_way: FxHashMap<BlockId, Option<BlockId>> = (region.iter())
            .chain(&added)
            .map(|&b| (b, self.one_way(b, tests, &proven)))
            .collect();
        let (mut edges, mut asked, mut handed) = (vec![], vec![], vec![]);
        for (b, stmts, term) in copied {
            let c = map[&b];
            let locs = self.block_locs[b.0 as usize].clone();
            // A block going on in the original at `to` from the end of `b` in the copy: the
            // original's locals live there take the values of the copy's.
            let mut hand_over = |this: &mut Self, to: BlockId| {
                let back = hand.locals(b, to);
                handed.extend(back.iter().copied());
                let stmts: Vec<vir::Stmt> = back
                    .iter()
                    .map(|l| {
                        let from = Operand::Copy(Place::local(fresh[l]));
                        vir::Stmt::Assign(Place::local(*l), Rvalue::Use(from))
                    })
                    .collect();
                let edge = this.new_block();
                this.live[edge.0 as usize] = true;
                let n = stmts.len();
                edges.push((edge, to));
                this.blocks[edge.0 as usize] = (stmts, None);
                this.block_locs[edge.0 as usize] = (vec![locs.1; n], locs.1);
                edge
            };
            let term = match term {
                Some(_) if one_way[&b].is_some() => one_way[&b].map(Terminator::Goto),
                // A test of one of `boxes`, or of a header known plain, is false in the copy, and
                // so is a tuple view's while none is alive.
                Some(Terminator::Branch { cond, els, .. })
                    if named(plain, &cond) || proven.tests.contains(&b) || named(tuples, &cond) =>
                {
                    Some(Terminator::Goto(els))
                }
                // A call that may run code may make a tuple view: the copy goes on after it only
                // while none is alive, else in the original.
                Some(Terminator::Call {
                    callee,
                    args,
                    dest,
                    next,
                    unwind,
                }) if !tuples.is_empty() && self.may_make_tuple_view(&callee) => {
                    let check = self.new_block();
                    self.live[check.0 as usize] = true;
                    let back = hand_over(self, next);
                    let on = map.get(&next).copied().unwrap_or(next);
                    self.tuple_views_live_check(check, locs.1, back, on);
                    Some(Terminator::Call {
                        callee,
                        args,
                        dest,
                        next: check,
                        unwind,
                    })
                }
                Some(Terminator::Branch { cond, then, els }) if named(leave, &cond) => {
                    let ask =
                        branch_on(&self.blocks, b).filter(|c| self.view_loops.asks.contains(c));
                    let then = hand_over(self, then);
                    // Empty: a view only if it has a view's data.
                    let then = match ask.and_then(|c| self.view_loops.hdrs.get(&c).cloned()) {
                        Some(mut hdr) => {
                            hdr.local = fresh.get(&hdr.local).copied().unwrap_or(hdr.local);
                            let test = self.new_block();
                            self.live[test.0 as usize] = true;
                            (self.cur, self.loc) = (test, locs.1);
                            let is = self.view_bits(&hdr);
                            self.branch(is, then, els);
                            // (`els` is the original's block: mapped below.)
                            asked.push(test);
                            test
                        }
                        None => then,
                    };
                    Some(Terminator::Branch { cond, then, els })
                }
                // Past the header's length: a view, or an error on a plain array (which is all
                // it is for a header known plain).
                Some(Terminator::Branch { cond, then, els })
                    if named(slows, &cond) && !proven.slows.contains(&b) =>
                {
                    let els = hand_over(self, els);
                    Some(Terminator::Branch { cond, then, els })
                }
                Some(Terminator::Branch { cond, then, .. }) if errors.contains_key(&b) => {
                    Some(Terminator::Branch {
                        cond,
                        then,
                        els: errors[&b],
                    })
                }
                t => t,
            };
            let term =
                term.map(|t| super::cfg::remap_term(t, |s| map.get(&s).copied().unwrap_or(s)));
            self.blocks[c.0 as usize] = (stmts, term);
            self.block_locs[c.0 as usize] = locs;
        }
        for b in asked {
            let t = self.blocks[b.0 as usize].1.take();
            let on = |s: BlockId| map.get(&s).copied().unwrap_or(s);
            self.blocks[b.0 as usize].1 = t.map(|t| super::cfg::remap_term(t, on));
        }
        if *run {
            for (edge, then) in edges.drain(..) {
                // Rare too: no loop tells the backend which way runs often.
                self.loc = self.block_locs[edge.0 as usize].1;
                self.switch_to(edge);
                self.view_cold(Construct::View);
                self.goto(then);
            }
        }
        // The test before the loop, entered by every jump into it from outside.
        let entry = self.new_block();
        for i in 0..copies {
            if !self.live[i] || inside.contains(&BlockId(i as u32)) {
                continue;
            }
            if let Some(t) = self.blocks[i].1.take() {
                let t = super::cfg::remap_term(t, |s| if s == h { entry } else { s });
                self.blocks[i].1 = Some(t);
            }
        }
        self.live[entry.0 as usize] = true;
        self.loc = self.block_locs[h.0 as usize].1;
        let mut at = entry;
        if !tuples.is_empty() {
            // The copy runs only while no tuple view is alive.
            let next = self.new_block();
            let cold = self.new_block();
            self.tuple_views_live_check(at, self.loc, cold, next);
            self.live[cold.0 as usize] = true;
            self.live[next.0 as usize] = true;
            self.switch_to(cold);
            self.view_cold(Construct::TupleView);
            self.goto(h);
            at = next;
        }
        for (l, t) in boxes {
            self.switch_to(at);
            let bx = Operand::Copy(Place::local(*l));
            let some = self.non_null(bx);
            let test = self.new_block();
            self.branch(some, test, h);
            self.switch_to(test);
            let hdr = Place {
                local: *l,
                proj: vec![Proj::Deref(*t)],
            };
            let is = self.proxy_tagged(Operand::Copy(super::operand::proj(&hdr, Proj::Field(0))));
            let view = self.new_block();
            at = self.new_block();
            self.branch(is, view, at);
            // A view runs the original: `viewCold` marks that way as rare, so
            // that the backend treats the copy as the loop (its constants, registers, layout).
            self.switch_to(view);
            self.view_cold(Construct::View);
            self.goto(h);
        }
        self.switch_to(at);
        self.goto(map[&h]);
        if !edges.is_empty() {
            let mut loops = vec![(h, inside)];
            loops.extend(inner.iter().cloned());
            handed.sort_unstable_by_key(|l: &Local| l.0);
            handed.dedup();
            self.join_by_heads(&loops, edges, handed, entry);
        }
    }
}

impl FnLower<'_, '_> {
    /// The locals of the loop `region` whose address is taken only into a temporary that is
    /// used once, as an argument of its block's call.
    fn lent_to_calls(&self, region: &[BlockId]) -> FxHashSet<Local> {
        let mut uses: FxHashMap<Local, usize> = FxHashMap::default();
        let mut count = |l: &mut Local| *uses.entry(*l).or_default() += 1;
        for (stmts, term) in &self.blocks {
            let (mut stmts, mut term) = (stmts.clone(), term.clone());
            stmts.iter_mut().for_each(|s| stmt_locals(s, &mut count));
            term.iter_mut().for_each(|t| term_locals(t, &mut count));
        }
        let mut lent = FxHashSet::default();
        let mut not = FxHashSet::default();
        for &b in region {
            let (stmts, term) = &self.blocks[b.0 as usize];
            let args: Vec<&Operand> = match term {
                Some(Terminator::Call { args, .. }) => args.iter().collect(),
                _ => vec![],
            };
            for s in stmts {
                if let vir::Stmt::Assign(t, Rvalue::AddrOf(p)) = s {
                    if matches!(p.proj.first(), Some(Proj::Deref(_))) {
                        continue;
                    }
                    // The temporary: assigned here, and read once, by the call.
                    let once = t.proj.is_empty()
                        && uses.get(&t.local) == Some(&2)
                        && args.iter().any(|a| is_local(a, t.local));
                    match once {
                        true => lent.insert(p.local),
                        false => not.insert(p.local),
                    };
                }
            }
        }
        lent.retain(|l| !not.contains(l));
        lent
    }

    /// May a call of `callee` in a loop's copy make a tuple view: may it run code? An extern
    /// that calls no code back, a quiet function (quiet.rs) and the drop of a value whose drop
    /// runs no code cannot.
    fn may_make_tuple_view(&self, callee: &vir::Callee) -> bool {
        match callee {
            vir::Callee::Extern(e) => super::boxing::calls_back(&self.cx.externs[e.0 as usize]),
            vir::Callee::Func(g) => {
                !self.view_loops.quiet.contains_key(g) && !self.view_loops.silent.contains(g)
            }
            _ => true,
        }
    }

    /// At the block `at` (location `loc`): on to `live` when a tuple view is alive
    /// (`tupleViewsLive`), else to `none`.
    fn tuple_views_live_check(
        &mut self,
        at: BlockId,
        loc: Option<vir::SrcLoc>,
        live: BlockId,
        none: BlockId,
    ) {
        self.switch_to(at);
        self.loc = loc;
        let r = Place::local(self.temp(Ty::Bool));
        super::hook_calls::tuple_views_live(self, super::hook_calls::Construct::TupleView)
            .emit_to(self, r.clone());
        self.branch(Operand::Copy(r), live, none);
    }
}

/// A loop to version, or a run of accesses: its header, its blocks, the boxes tested before it, and its tests.
pub(super) struct Version {
    h: BlockId,
    region: Vec<BlockId>,
    pub(super) boxes: Vec<(Local, Ty)>,
    pub(super) tests: Tests,
    /// The loops inside it.
    inner: Vec<joins::Natural>,
    /// A run of accesses outside loops (`runs.rs`).
    pub(super) run: bool,
}

/// The tests in a loop's copy: false there (`plain`), going on in the original when true
/// (`leave`), and element accesses' `i < len` going on in the original when false (`slows`).
pub(super) struct Tests {
    pub(super) plain: FxHashSet<Local>,
    pub(super) leave: FxHashSet<Local>,
    pub(super) slows: FxHashSet<Local>,
    /// Tuple view word tests: false in the copy, which runs while no tuple view is alive.
    pub(super) tuples: FxHashSet<Local>,
}

/// The local that holds the box of the header at `hdr`, and the header's type, where one does.
fn held_box(hdr: &Place) -> Option<(Local, Ty)> {
    match hdr.proj[..] {
        [Proj::Deref(t)] => Some((hdr.local, t)),
        _ => None,
    }
}

/// The local that the branch ending `b` tests.
fn branch_on(blocks: &addrs::Blocks, b: BlockId) -> Option<Local> {
    match &blocks[b.0 as usize].1 {
        Some(Terminator::Branch {
            cond: Operand::Copy(p),
            ..
        }) if p.proj.is_empty() => Some(p.local),
        _ => None,
    }
}

fn is_local(o: &Operand, l: Local) -> bool {
    matches!(o, Operand::Copy(Place { local, proj }) if *local == l && proj.is_empty())
}

/// Visit every local `s` mentions.
pub(super) fn stmt_locals(s: &mut vir::Stmt, f: &mut impl FnMut(&mut Local)) {
    match s {
        vir::Stmt::Assign(p, rv) => {
            f(&mut p.local);
            match rv {
                Rvalue::Use(o) | Rvalue::Unary(_, o) | Rvalue::Cast(o, _) => op_locals(o, f),
                Rvalue::Binary(_, a, b) => {
                    op_locals(a, f);
                    op_locals(b, f);
                }
                Rvalue::AddrOf(p) => f(&mut p.local),
                Rvalue::Aggregate(_, os) | Rvalue::Intrinsic(_, os) => {
                    os.iter_mut().for_each(|o| op_locals(o, f))
                }
            }
        }
        vir::Stmt::MemCopy { dst, src, .. } => {
            op_locals(dst, f);
            op_locals(src, f);
        }
        vir::Stmt::MemCopyDyn { dst, src, len, .. } => {
            op_locals(dst, f);
            op_locals(src, f);
            op_locals(len, f);
        }
        vir::Stmt::MemSet { dst, byte, len } => {
            op_locals(dst, f);
            op_locals(byte, f);
            op_locals(len, f);
        }
        vir::Stmt::Nop => {}
    }
}

/// Visit every local `t` mentions.
pub(super) fn term_locals(t: &mut Terminator, f: &mut impl FnMut(&mut Local)) {
    match t {
        Terminator::Branch { cond: o, .. }
        | Terminator::Switch { value: o, .. }
        | Terminator::Return(o) => op_locals(o, f),
        Terminator::Call {
            callee, args, dest, ..
        } => {
            if let vir::Callee::Ptr(through) = callee {
                op_locals(&mut through.target, f);
            }
            args.iter_mut().for_each(|o| op_locals(o, f));
            if let Some(p) = dest {
                f(&mut p.local);
            }
        }
        Terminator::Goto(_) | Terminator::Unreachable => {}
    }
}

fn op_locals(o: &mut Operand, f: &mut impl FnMut(&mut Local)) {
    if let Operand::Copy(p) = o {
        f(&mut p.local);
    }
}
