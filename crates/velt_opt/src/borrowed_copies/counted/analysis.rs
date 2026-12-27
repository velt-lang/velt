//! A family's members, count pointers and releases, and the checks of the module doc.

use rustc_hash::{FxHashMap, FxHashSet};

use velt_vir::vir::{BinOp, BlockId, Local, Operand, Place, Proj, Rvalue, Stmt, Terminator, Ty};

use super::{count_word, is_int, local_of, Cx, Family, Point, Release};
use crate::visit::{rvalue_operands, stmt_operands, term_operands};

/// How the code at one point treats the family.
#[derive(Default)]
struct Walk {
    /// Points that use the object (read or write through a member, pass a member to a call,
    /// compare it with anything but null).
    uses: FxHashSet<Point>,
    bail: bool,
}

impl Cx<'_> {
    /// The family whose increment is the store at `inc` through `r`'s count pointer.
    pub(super) fn family(&self, r: Local, inc: Point) -> Option<Family> {
        let mut members: FxHashSet<Local> = [r].into_iter().collect();
        let mut work = vec![r];
        while let Some(m) = work.pop() {
            let copied =
                move |rv: &Rvalue| matches!(rv, Rvalue::Use(op) if local_of(op) == Some(m));
            for d in self.index.assigned(self.func, m, copied) {
                if members.insert(d) {
                    work.push(d);
                }
            }
        }
        let params = self.func.params.len();
        let glue_addrs = self.glue_addrs(&members)?;
        let derived = self.derived(&members)?;
        for &m in &members {
            let scalar = self.func.locals[m.0 as usize].ty == velt_vir::vir::Ty::Ptr;
            let ok = (m.0 as usize) >= params
                && (self.usage.is_register(m) || (scalar && self.usage.get(m).address_taken));
            if !ok {
                return None;
            }
        }
        let offset = |rv: &Rvalue| matches!(rv, Rvalue::Binary(BinOp::PtrAdd, ..));
        let counts: FxHashSet<Local> = (members.iter())
            .flat_map(|&m| self.index.assigned(self.func, m, offset))
            .filter(|&q| self.count_base(q).is_some_and(|b| members.contains(&b)))
            .collect();
        let mut fam = Family {
            root: r,
            members,
            glue_addrs,
            derived,
            counts,
            inc,
            releases: vec![],
            own: vec![],
            owned: false,
            held_calls: FxHashSet::default(),
            count_stmts: FxHashSet::default(),
        };
        // The increment's `add`, when it is a register of its own.
        if let Some(Rvalue::Use(op)) = self.rvalue_at(inc) {
            fam.count_stmts.insert(*self.defs.get(&local_of(op)?)?);
        }
        for b in self.maybe_releases(&fam) {
            if let Some(r) = self.release(&mut fam, b) {
                fam.releases.push(r);
            }
        }
        Some(fam)
    }

    /// The blocks that may be a release of `fam`, in order: those calling something with the
    /// address of a member, and those branching on a comparison of a count word of a member.
    fn maybe_releases(&self, fam: &Family) -> Vec<usize> {
        let (index, func) = (self.index, self.func);
        let mut blocks: Vec<usize> = (fam.glue_addrs.iter())
            .flat_map(|&a| index.terms(func, a).map(|(b, _)| b))
            .collect();
        // `n = *q; t = eq n, 1; branch t`, or `t = eq *q, 1; branch t`.
        let compares = |rv: &Rvalue| matches!(rv, Rvalue::Binary(BinOp::Eq, ..));
        let branches = |t: Local| index.terms(func, t).map(|(b, _)| b);
        for &q in &fam.counts {
            blocks.extend(index.assigned(func, q, compares).flat_map(branches));
            for n in index.assigned(func, q, |rv| matches!(rv, Rvalue::Use(_))) {
                blocks.extend(index.assigned(func, n, compares).flat_map(branches));
            }
        }
        blocks.sort_unstable();
        blocks.dedup();
        blocks
    }

    /// Whether `s` writes a member with the root's own load.
    fn loads_member(&self, fam: &Family, s: &Stmt) -> bool {
        matches!(s, Stmt::Assign(d, rv) if d.proj.is_empty()
            && fam.members.contains(&d.local)
            && (d.local == fam.root || self.repeats_root_load(fam, rv)))
    }

    /// Whether `rv` is the root's own load, `*p` of a register `p` written once.
    pub(super) fn repeats_root_load(&self, fam: &Family, rv: &Rvalue) -> bool {
        let Some((_, root_rv)) = self.def_of(fam.root) else {
            return false;
        };
        let Rvalue::Use(Operand::Copy(src)) = root_rv else {
            return false;
        };
        let stable_base = matches!(src.proj.as_slice(), [Proj::Deref(_)])
            && self.usage.is_register(src.local)
            && self.usage.get(src.local).defs == 1;
        stable_base && rv == root_rv
    }

    /// The registers taking a member's address, when every such address goes only to release
    /// glue as its one argument (`None` when some address goes elsewhere).
    fn glue_addrs(&self, members: &FxHashSet<Local>) -> Option<FxHashSet<Local>> {
        let mut addrs = FxHashSet::default();
        for (d, p) in self.addresses(members) {
            if !p.proj.is_empty() {
                continue;
            }
            let reg = self.usage.is_register(d.local) && self.usage.get(d.local).defs == 1;
            if !d.proj.is_empty() || !reg {
                return None;
            }
            addrs.insert(d.local);
        }
        let glue_reads = |a: Local| {
            (self.index.terms(self.func, a))
                .filter(|(_, t)| self.glue_arg(t) == Some(a))
                .count()
        };
        let only_glue = (addrs.iter()).all(|&a| glue_reads(a) == self.usage.get(a).reads as usize);
        only_glue.then_some(addrs)
    }

    /// The addresses taken of `members` or of something behind them: `d = &p` for each.
    fn addresses<'a>(
        &'a self,
        members: &'a FxHashSet<Local>,
    ) -> impl Iterator<Item = (&'a Place, &'a Place)> + 'a {
        (members.iter()).flat_map(move |&m| {
            (self.index.stmts(self.func, m)).filter_map(move |(_, s)| match s {
                Stmt::Assign(d, Rvalue::AddrOf(p)) if p.local == m => Some((d, p)),
                _ => None,
            })
        })
    }

    /// The registers written once with the address of a part of a member's object
    /// (`&(*m).rows`): pointers into it, whose uses are uses of the object (`None` when such an
    /// address goes into another kind of local).
    fn derived(&self, members: &FxHashSet<Local>) -> Option<FxHashSet<Local>> {
        let mut out = FxHashSet::default();
        for (d, p) in self.addresses(members) {
            if !matches!(p.proj.first(), Some(Proj::Deref(_))) {
                continue;
            }
            let reg = self.usage.is_register(d.local) && self.usage.get(d.local).defs == 1;
            if !reg || !d.proj.is_empty() {
                return None;
            }
            out.insert(d.local);
        }
        Some(out)
    }

    /// `call g(a)` of release glue `g` with no result: `a`.
    fn glue_arg(&self, t: &Terminator) -> Option<Local> {
        let Terminator::Call {
            callee: velt_vir::vir::Callee::Func(g),
            args,
            dest: None,
            ..
        } = t
        else {
            return None;
        };
        let glue = self.frees.glue.get(g.0 as usize).copied().unwrap_or(false);
        match args.as_slice() {
            [a] if glue => local_of(a),
            _ => None,
        }
    }

    /// Block `b` as a release of `fam`: it branches on `count == 1`, its other side stores
    /// `count - 1`, or it calls release glue with a member's address. Records the statements
    /// computing them.
    fn release(&self, fam: &mut Family, b: usize) -> Option<Release> {
        if let Some(a) = self.glue_arg(&self.func.blocks[b].term) {
            let Terminator::Call { next, .. } = self.func.blocks[b].term else {
                return None;
            };
            if !fam.glue_addrs.contains(&a) {
                return None;
            }
            // `a = &m`: the member whose reference the glue releases.
            let Some((_, Rvalue::AddrOf(m))) = self.def_of(a) else {
                return None;
            };
            return Some(Release {
                test: b,
                dec: next,
                store: None,
                through: m.local,
            });
        }
        let Terminator::Branch { cond, els, .. } = &self.func.blocks[b].term else {
            return None;
        };
        let (test_at, test) = self.def_of(local_of(cond)?)?;
        let Rvalue::Binary(BinOp::Eq, count, one) = test else {
            return None;
        };
        if !is_int(one, 1) {
            return None;
        }
        let mut stmts = vec![test_at];
        let q = match count {
            Operand::Copy(p) if count_word(p).is_some() => p.local,
            op => {
                let (at, rv) = self.def_of(local_of(op)?)?;
                let Rvalue::Use(Operand::Copy(p)) = rv else {
                    return None;
                };
                stmts.push(at);
                count_word(p)?
            }
        };
        if !fam.counts.contains(&q) {
            return None;
        }
        let dec = &self.func.blocks[els.0 as usize];
        let (store, sub_at) = dec.stmts.iter().enumerate().find_map(|(si, s)| {
            let Stmt::Assign(dst, rv) = s else {
                return None;
            };
            if !count_word(dst).is_some_and(|q2| fam.counts.contains(&q2)) {
                return None;
            }
            let (sub_at, sub) = match rv {
                Rvalue::Use(op) => {
                    let (at, rv) = self.def_of(local_of(op)?)?;
                    (Some(at), rv)
                }
                rv => (None, rv),
            };
            matches!(sub, Rvalue::Binary(BinOp::Sub, _, o) if is_int(o, 1)).then_some((si, sub_at))
        })?;
        let through = self.count_base(q)?;
        fam.count_stmts.extend(stmts.into_iter().chain(sub_at));
        Some(Release {
            test: b,
            dec: *els,
            store: Some((els.0 as usize, store)),
            through,
        })
    }

    /// The uses of `fam`'s object when everything but its calls allows it to borrow (module
    /// doc); its calls are checked by [`Cx::unfreed`] once every family is known. The blocks
    /// looked at are those reachable once `fam.releases` skip their freeing paths: every
    /// release before [`Cx::pair`] (the fewest blocks, so a family refused here is refused
    /// whatever its pairing), the paired ones after it.
    pub(super) fn check(&self, fam: &Family) -> Option<FxHashSet<Point>> {
        let cut = cut_of(std::iter::once(fam));
        let reach = self.reachable(&cut);
        let mut w = Walk::default();
        let held = self.held(fam);
        let reads = |op: &Operand| matches!(op, Operand::Copy(p) if held.contains(&p.local));
        // Whatever names none of the family's locals does nothing to it.
        let locals = (fam.members.iter())
            .chain(&fam.counts)
            .chain(&fam.derived)
            .chain(&held);
        for (b, si) in locals.flat_map(|&l| self.index.mentions(l)) {
            if !reach[b] {
                continue;
            }
            let block = &self.func.blocks[b];
            let mut used = false;
            match block.stmts.get(si) {
                Some(s) => {
                    self.stmt(fam, &mut w, (b, si), s);
                    stmt_operands(s, &mut |op| used |= reads(op));
                }
                None if fam.release_at(b).is_none() => {
                    self.term(fam, &mut w, (b, si), &block.term);
                    term_operands(&block.term, &mut |op| used |= reads(op));
                }
                None => {}
            }
            if w.bail {
                return None;
            }
            if used {
                w.uses.insert((b, si));
            }
        }
        Some(w.uses)
    }

    /// The locals holding what the object holds, read out of it with no reference of their own
    /// (a loop's `const [o, n] of pairs`): the object keeps that alive, so using one uses the
    /// object. A value with an increment of its own needs nothing from it, borrowed or not; one
    /// lowering lent (`LocalDecl::lent`) has none, whatever is counted through it: that count is
    /// the one of what keeps the value (`kept.push(m)`).
    fn held(&self, fam: &Family) -> FxHashSet<Local> {
        let mut held: FxHashSet<Local> = FxHashSet::default();
        let through = |held: &FxHashSet<Local>, p: &Place| {
            held.contains(&p.local)
                || matches!(p.proj.first(), Some(Proj::Deref(_)))
                    && (fam.members.contains(&p.local) || fam.derived.contains(&p.local))
        };
        let mut work: Vec<Local> = fam.members.iter().chain(&fam.derived).copied().collect();
        while let Some(l) = work.pop() {
            for (_, s) in self.index.stmts(self.func, l) {
                let Stmt::Assign(d, rv) = s else { continue };
                if held.contains(&d.local)
                    || fam.members.contains(&d.local)
                    || fam.counts.contains(&d.local)
                    || self.counted.contains(&d.local) && !self.func.locals[d.local.0 as usize].lent
                {
                    continue;
                }
                let ty = self.func.locals[d.local.0 as usize].ty;
                let words = matches!(ty, Ty::Ptr | Ty::Agg(_));
                let found = match rv {
                    // Past two steps, a word of a value stored inline: a string's.
                    Rvalue::Use(Operand::Copy(p)) => {
                        through(&held, p) && (words || p.proj.len() > 2 && ty == Ty::U64)
                    }
                    Rvalue::Binary(BinOp::PtrAdd, Operand::Copy(p), _) => through(&held, p),
                    Rvalue::AddrOf(p) => held.contains(&p.local),
                    _ => false,
                };
                if found {
                    held.insert(d.local);
                    work.push(d.local);
                }
            }
        }
        held
    }

    /// The blocks reachable once each release of `cut` goes straight to its decrement.
    pub(super) fn reachable(&self, cut: &Cut) -> Vec<bool> {
        let mut seen = vec![false; self.func.blocks.len()];
        let mut work = vec![0usize];
        while let Some(b) = work.pop() {
            if !std::mem::replace(&mut seen[b], true) {
                match cut.get(&b) {
                    Some(dec) => work.push(dec.0 as usize),
                    None => work.extend(self.index.successors(b)),
                }
            }
        }
        seen
    }

    /// The predecessors of each block among the blocks `reach`, once the releases of `cut` go
    /// straight to their decrements.
    pub(super) fn preds(&self, cut: &Cut, reach: &[bool]) -> Vec<Vec<usize>> {
        let mut preds = vec![vec![]; reach.len()];
        for b in (0..reach.len()).filter(|&b| reach[b]) {
            match cut.get(&b) {
                Some(dec) => preds[dec.0 as usize].push(b),
                None => self.index.successors(b).for_each(|s| preds[s].push(b)),
            }
        }
        preds
    }

    fn explained(&self, fam: &Family, at: Point) -> bool {
        at == fam.inc
            || fam.count_stmts.contains(&at)
            || (fam.releases.iter().chain(&fam.own)).any(|r| r.store == Some(at))
    }

    fn stmt(&self, fam: &Family, w: &mut Walk, at: Point, s: &Stmt) {
        if self.explained(fam, at) {
            return;
        }
        match s {
            Stmt::Assign(dst, rv) => self.assign(fam, w, at, dst, rv),
            Stmt::Nop => {}
            _ => stmt_operands(s, &mut |op| self.operand(fam, w, at, op, false)),
        }
    }

    fn assign(&self, fam: &Family, w: &mut Walk, at: Point, dst: &Place, rv: &Rvalue) {
        let d = dst.local;
        if fam.counts.contains(&d) {
            // A count pointer's own definition (`q = ptradd m, -8`) is the only write.
            w.bail |= !dst.proj.is_empty() || self.count_base(d).is_none();
            return;
        }
        if fam.members.contains(&d) {
            match dst.proj.first() {
                None => {
                    // The root's definition (a load), the null of a drop flag, a copy, or the
                    // plain copy of a nullable field the root's load repeats once it found the
                    // field set (`c = this.cursor; if (c != null) { r = this.cursor; r.count++;
                    // c = r }`): the same pointer, or null.
                    let root = d == fam.root;
                    let ok = root
                        || self.repeats_root_load(fam, rv)
                        || match rv {
                            Rvalue::Use(op) if is_int(op, 0) => true,
                            Rvalue::Use(op) => {
                                local_of(op).is_some_and(|m| fam.members.contains(&m))
                            }
                            _ => false,
                        };
                    w.bail |= !ok;
                    if root {
                        rvalue_operands(rv, &mut |op| self.operand(fam, w, at, op, false));
                    }
                    return;
                }
                Some(Proj::Deref(_)) => {
                    w.uses.insert(at);
                }
                Some(_) => w.bail = true,
            }
        }
        if fam.derived.contains(&d) && !dst.proj.is_empty() {
            // A write through a pointer into the object: a use of it.
            w.uses.insert(at);
        }
        if let Rvalue::AddrOf(p) = rv {
            // The address release glue is given, or a pointer into the object (a use).
            let glue = fam.glue_addrs.contains(&d) && fam.members.contains(&p.local);
            let inside = fam.derived.contains(&d) && fam.members.contains(&p.local);
            if inside {
                w.uses.insert(at);
            }
            w.bail |= !glue
                && !inside
                && (fam.members.contains(&p.local) || fam.counts.contains(&p.local));
            return;
        }
        // A member's value may only be copied into a member, offset to its count word, or
        // compared; stored into memory, it escapes.
        let value_ok = match rv {
            Rvalue::Use(_) => dst.proj.is_empty() && fam.members.contains(&d),
            Rvalue::Binary(BinOp::PtrAdd, _, off) => is_int(off, -8) && fam.counts.contains(&d),
            Rvalue::Binary(op, a, b) if is_compare(*op) => {
                // Compared with null: a drop's test, not a use of the object.
                let member = |o: &Operand| local_of(o).is_some_and(|m| fam.members.contains(&m));
                if (member(a) || member(b)) && !(is_int(a, 0) || is_int(b, 0)) {
                    w.uses.insert(at);
                }
                true
            }
            _ => false,
        };
        rvalue_operands(rv, &mut |op| self.operand(fam, w, at, op, value_ok));
    }

    /// `op` read at `at`; `value_ok`: the statement may read a member's value itself.
    fn operand(&self, fam: &Family, w: &mut Walk, at: Point, op: &Operand, value_ok: bool) {
        let Operand::Copy(p) = op else { return };
        if fam.counts.contains(&p.local) {
            w.bail = true;
        } else if fam.members.contains(&p.local) || fam.derived.contains(&p.local) {
            if fam.derived.contains(&p.local) {
                // Read through or handed on: a use of the object either way.
                w.uses.insert(at);
            }
            match p.proj.first() {
                None => w.bail |= !value_ok,
                Some(Proj::Deref(_)) => {
                    w.uses.insert(at);
                }
                Some(_) => w.bail = true,
            }
        }
    }

    fn term(&self, fam: &Family, w: &mut Walk, at: Point, t: &Terminator) {
        match t {
            Terminator::Call {
                callee, args, dest, ..
            } => {
                if let velt_vir::vir::Callee::Ptr(through) = callee {
                    self.operand(fam, w, at, &through.target, false);
                }
                let frees_block = matches!(callee, velt_vir::vir::Callee::Extern(e) if Some(*e) == self.frees.free);
                for (i, a) in args.iter().enumerate() {
                    if i == 0 && frees_block && local_of(a).is_some_and(|q| fam.counts.contains(&q))
                    {
                        // The object's block freed through its count pointer: the end of a
                        // release the family keeps (a paired one never reaches its free).
                        w.uses.insert(at);
                        continue;
                    }
                    // Passed to the call, which borrows it.
                    self.operand(fam, w, at, a, true);
                    if local_of(a)
                        .is_some_and(|m| fam.members.contains(&m) || fam.derived.contains(&m))
                    {
                        w.uses.insert(at);
                    }
                }
                if let Some(d) = dest {
                    if fam.members.contains(&d.local) || fam.counts.contains(&d.local) {
                        w.bail |= d.proj.is_empty() || !matches!(d.proj[0], Proj::Deref(_));
                        w.uses.insert(at);
                    }
                }
            }
            t => term_operands(t, &mut |op| self.operand(fam, w, at, op, false)),
        }
    }

    /// No call that may free runs while `fam` holds its increment's reference and its object is
    /// still used after the call, or is handed the object, or freeing it may run code of the
    /// program (module doc), once the releases of `cut` (every family borrowed with it) no
    /// longer free.
    pub(super) fn unfreed(
        &self,
        fam: &Family,
        cut: &Cut,
        reach: &[bool],
        preds: &[Vec<usize>],
        uses: &FxHashSet<Point>,
    ) -> bool {
        let n = self.func.blocks.len();
        // Per block with a use of the object, the increment, or a load the copy starts from
        // (the root's, or its repeat for a nullable field, which the increment follows when the
        // field is set): the first of them, and whether it is a use. Before the others the
        // copy holds no object yet.
        let mut first: FxHashMap<usize, (usize, bool)> = FxHashMap::default();
        let starts = (fam.members.iter())
            .flat_map(|&m| self.index.stmts(self.func, m))
            .filter(|(_, s)| self.loads_member(fam, s))
            .map(|(at, _)| at);
        let points = (uses.iter().map(|&at| (at, true)))
            .chain(starts.chain([fam.inc]).map(|at| (at, false)));
        for ((b, si), used) in points {
            let e = first.entry(b).or_insert((si, used));
            // At one point, the start comes first.
            if si < e.0 || si == e.0 && !used {
                *e = (si, used);
            }
        }
        // Whether the object may be used after the start of each block (before its next
        // increment).
        let mut live_in = vec![false; n];
        let mut work: Vec<usize> = (first.iter())
            .filter(|&(&b, &(_, used))| reach[b] && used)
            .map(|(&b, _)| b)
            .collect();
        work.iter().for_each(|&b| live_in[b] = true);
        while let Some(b) = work.pop() {
            for &p in &preds[b] {
                if !live_in[p] && !first.contains_key(&p) {
                    live_in[p] = true;
                    work.push(p);
                }
            }
        }
        // A release of a family borrowed with this one (a glue call) goes away too.
        // Only while the family holds the increment's reference does the object lose a count
        // it had: before and after, its count is what it was.
        (fam.held_calls.iter().copied())
            .filter(|&b| reach[b] && !cut.contains_key(&b))
            .all(|b| {
                let block = &self.func.blocks[b];
                let Terminator::Call {
                    callee,
                    next,
                    unwind,
                    ..
                } = &block.term
                else {
                    return true;
                };
                let handed = uses.contains(&(b, block.stmts.len()));
                let used = handed
                    || live_in[next.0 as usize]
                    || unwind.is_some_and(|p| live_in[p.0 as usize]);
                let disposes = self.frees.disposes;
                !(used || disposes) || !self.frees.may_free(callee, handed || disposes)
            })
    }
}

/// Release tests that go straight to their decrements: test block → decrement block.
pub(super) type Cut = FxHashMap<usize, BlockId>;

/// The releases of `fams`.
pub(super) fn cut_of<'a>(fams: impl Iterator<Item = &'a Family>) -> Cut {
    fams.flat_map(|f| f.releases.iter().map(|r| (r.test, r.dec)))
        .collect()
}

fn is_compare(op: BinOp) -> bool {
    matches!(
        op,
        BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge
    )
}
