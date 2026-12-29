//! Headers a loop's copy knows to be plain (view_unswitch/mod.rs).
//!
//! A test in the copy that finds a view goes on in the original, so past it (on its false
//! side) the header it read is a plain array's. So is a header whose length is not 0 (a view's
//! own header has length 0). As long as nothing may write memory (no call but of a quiet
//! function given only numbers, as an index's conversion; no store through a pointer; no write
//! to a local whose address is taken; an `await` polls through a call, and an `await` or a
//! `yield` returns from the function) and the locals the header's place is computed from keep
//! their values, a later read of the same place reads the same header, and it is still plain
//! there:
//! - a later view test of it is false in the copy;
//! - an element access past its length is the plain array's out-of-bounds error, so the copy
//!   goes on in its own copy of the access (whose view test is false) instead of in the
//!   original. As in a program without views, the loop then has no way out at that test but
//!   the error, which lets the backend compile the loop as it would that program's.
//!
//! The places are compared as terms: what each local holds, built from the statements since
//! the loop's header (copies, arithmetic, casts and reads through pointers), forgotten when a
//! local in it is assigned or, for a read of memory, when memory may change.

use std::rc::Rc;

use rustc_hash::{FxHashMap, FxHashSet};
use velt_sema::hir::DefId;

use super::super::FnLower;
use super::whole::Whole;
use super::Tests;
use crate::vir::{self, BinOp, BlockId, Const, Local, Operand, Place, Proj, Rvalue, Terminator};
use crate::vir::{Ty, UnOp};

/// The prelude's conversion of a number index (velt_sema `numbers.rs`), which reads nothing but
/// its number.
pub(in crate::lower) const FLOAT_INDEX: &str = velt_common::std_hook!(float_index);

/// A value as computed from the values the locals in it hold at the point. Its parts are shared:
/// what is known is copied for each way on from a block.
#[derive(Clone, Debug, PartialEq)]
enum Term {
    Local(Local),
    Const(Const, Ty),
    /// A field of an aggregate, or (`Deref`) a read of memory.
    Proj(Rc<Term>, Proj),
    Unary(UnOp, Rc<Term>),
    Binary(BinOp, Rc<Term>, Rc<Term>),
    Cast(Rc<Term>, Ty),
    /// The result of a quiet function (of its definition) given only numbers.
    Call(DefId, Vec<Rc<Term>>),
}

impl Term {
    fn any(&self, f: &impl Fn(&Term) -> bool) -> bool {
        f(self)
            || match self {
                Term::Local(_) | Term::Const(..) => false,
                Term::Proj(t, _) | Term::Unary(_, t) | Term::Cast(t, _) => t.any(f),
                Term::Binary(_, a, b) => a.any(f) || b.any(f),
                Term::Call(_, ts) => ts.iter().any(|t| t.any(f)),
            }
    }

    fn mentions(&self, l: Local) -> bool {
        self.any(&|t| matches!(t, Term::Local(x) if *x == l))
    }

    /// Does the value depend on memory (a read through a pointer, or a local whose address is
    /// taken, which a store through a pointer or a call may change)?
    fn reads_memory(&self, ls: &Locals) -> bool {
        self.any(&|t| match t {
            Term::Proj(_, Proj::Deref(_)) => true,
            Term::Local(l) => ls.addressed(*l),
            _ => false,
        })
    }

    fn contains(&self, x: &Term) -> bool {
        self.any(&|t| t == x)
    }

    /// Is the term small enough to keep (a longer one is forgotten, which proves less but
    /// keeps the work per statement bounded)?
    fn small(&self) -> bool {
        let n = std::cell::Cell::new(0u32);
        !self.any(&|_| {
            n.set(n.get() + 1);
            n.get() > MAX_TERM
        })
    }
}

/// The most nodes a term kept for a local has.
const MAX_TERM: u32 = 48;

thread_local! {
    /// Terms kept at the ends of blocks by [`FnLower::plain_flow`] (`VELT_LOWER_PROFILE`; tests
    /// bound it).
    static TERMS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The terms kept since the last call (and start counting again).
pub(in crate::lower) fn take_terms() -> usize {
    TERMS.with(|t| t.replace(0))
}

/// The most rounds [`FnLower::plain_headers`] takes before it proves nothing.
const MAX_ROUNDS: u32 = 8;

/// The function's locals as [`Known`] asks for them.
struct Locals<'w> {
    whole: &'w Whole,
    params: usize,
    /// The locals whose terms a header this loop tests can be built from: the tests, the locals
    /// their headers' places start at, and those the assignments of these read, transitively.
    /// Only their terms are kept (any other term is never looked up, and forgetting it changes
    /// no kept one, which mentions only these locals), so what is known stays as small as what
    /// the tests need instead of growing with every temporary of a long loop.
    relevant: FxHashSet<Local>,
}

impl Locals<'_> {
    /// Is the local's own address taken?
    fn addressed(&self, l: Local) -> bool {
        self.whole.addressed.contains(&l)
    }

    /// Is it (no parameter, nor addressed) assigned in one place only? Then a term for it is its
    /// assignment's, the same on every way there.
    fn once(&self, l: Local) -> bool {
        self.whole.once(l, self.params)
    }

    /// Is a term for what is written to `p` of any use?
    fn keeps(&self, p: &Place) -> bool {
        p.proj.is_empty() && self.relevant.contains(&p.local) && self.once(p.local)
    }
}

/// What is known at a point of the copy: the terms locals hold, and the plain headers.
#[derive(Clone, Default, PartialEq)]
struct Known {
    env: FxHashMap<Local, Rc<Term>>,
    plain: Vec<Rc<Term>>,
}

impl Known {
    fn meet(&mut self, other: &Known) -> bool {
        let (env, plain) = (self.env.len(), self.plain.len());
        self.env.retain(|l, t| other.env.get(l) == Some(t));
        self.plain.retain(|t| other.plain.contains(t));
        env != self.env.len() || plain != self.plain.len()
    }

    fn forget_memory(&mut self, ls: &Locals) {
        self.env.retain(|_, t| !t.reads_memory(ls));
        // A plain array stays one whatever is written: only which array it is may change.
        self.plain.retain(|t| match &**t {
            Term::Proj(array, Proj::Deref(_)) => !array.reads_memory(ls),
            t => !t.reads_memory(ls),
        });
    }

    fn forget_local(&mut self, l: Local, ls: &Locals) {
        // (The terms kept mention only relevant locals.)
        if ls.relevant.contains(&l) {
            self.env.remove(&l);
            self.env.retain(|_, t| !t.mentions(l));
        }
        self.plain.retain(|t| !t.mentions(l));
        if ls.addressed(l) {
            self.forget_memory(ls);
        }
    }

    /// A write to `p`.
    fn write(&mut self, p: &Place, ls: &Locals) {
        match p.proj.iter().any(|x| matches!(x, Proj::Deref(_))) {
            true => self.forget_memory(ls),
            false => self.forget_local(p.local, ls),
        }
    }

    fn place(&self, p: &Place) -> Rc<Term> {
        let base = self.env.get(&p.local).cloned();
        let base = base.unwrap_or_else(|| Rc::new(Term::Local(p.local)));
        (p.proj.iter()).fold(base, |t, x| Rc::new(Term::Proj(t, x.clone())))
    }

    fn operand(&self, o: &Operand) -> Rc<Term> {
        match o {
            Operand::Copy(p) => self.place(p),
            Operand::Const(c, t) => Rc::new(Term::Const(c.clone(), *t)),
        }
    }

    fn rvalue(&self, rv: &Rvalue) -> Option<Rc<Term>> {
        let b = |o: &Operand| self.operand(o);
        Some(Rc::new(match rv {
            Rvalue::Use(o) => return Some(b(o)),
            Rvalue::Unary(op, o) => Term::Unary(*op, b(o)),
            Rvalue::Binary(op, x, y) => Term::Binary(*op, b(x), b(y)),
            Rvalue::Cast(o, t) => Term::Cast(b(o), *t),
            Rvalue::AddrOf(_) | Rvalue::Aggregate(..) | Rvalue::Intrinsic(..) => return None,
        }))
    }

    /// After a write to `p`: the local holds `t` (when it is assigned only there).
    fn define(&mut self, p: &Place, t: Option<Rc<Term>>, ls: &Locals) {
        let keep = |t: &Rc<Term>| ls.keeps(p) && !t.mentions(p.local) && t.small();
        if let Some(t) = t.filter(keep) {
            self.env.insert(p.local, t);
        }
    }

    fn stmt(&mut self, s: &vir::Stmt, ls: &Locals) {
        match s {
            vir::Stmt::Assign(p, rv) => {
                let t = ls.keeps(p).then(|| self.rvalue(rv)).flatten();
                self.write(p, ls);
                self.define(p, t, ls);
            }
            vir::Stmt::MemCopy { .. } | vir::Stmt::MemCopyDyn { .. } | vir::Stmt::MemSet { .. } => {
                self.forget_memory(ls)
            }
            vir::Stmt::Nop => {}
        }
    }
}

/// What [`FnLower::plain_headers`] proved for a loop's copy: the blocks whose view test is
/// false there, and those whose element access past the length is a plain array's.
pub(super) struct Proven {
    pub(super) tests: FxHashSet<BlockId>,
    pub(super) slows: FxHashSet<BlockId>,
}

impl FnLower<'_, '_> {
    /// The tests of the copy of the loop `region` (header `h`, tests `tests`) that the module
    /// docs prove.
    pub(super) fn plain_headers(
        &self,
        (h, region): (BlockId, &[BlockId]),
        boxes: &[(Local, Ty)],
        tests: &Tests,
        whole: &Whole,
        params: usize,
    ) -> Proven {
        let mut proven = Proven {
            tests: FxHashSet::default(),
            slows: FxHashSet::default(),
        };
        if tests.leave.is_empty() && tests.slows.is_empty() {
            return proven;
        }
        let ls = self.locals_seen(whole, params, region);
        // The copy is entered when none of `boxes` is a view.
        let known = Known {
            env: FxHashMap::default(),
            plain: (boxes.iter())
                .map(|(l, t)| Rc::new(Term::Proj(Rc::new(Term::Local(*l)), Proj::Deref(*t))))
                .collect(),
        };
        let cond = |b: BlockId| match &self.blocks[b.0 as usize].1 {
            Some(Terminator::Branch {
                cond: Operand::Copy(Place { local, proj }),
                ..
            }) if proj.is_empty() => Some(*local),
            _ => None,
        };
        // Only an access whose way on past the length is in the loop (and so in its copy).
        let on_in_loop = |b: BlockId| match &self.blocks[b.0 as usize].1 {
            Some(Terminator::Branch { els, .. }) => region.contains(els),
            _ => false,
        };
        let mut slows: FxHashSet<BlockId> = (region.iter().copied())
            .filter(|&b| cond(b).is_some_and(|c| tests.slows.contains(&c)) && on_in_loop(b))
            .collect();
        // Assume every access past the length is proved (its way on stays in the copy), and
        // drop those that are not until the rest are proved with the copy they make.
        for _ in 0..MAX_ROUNDS {
            let outs = self.plain_flow(h, (region, &known), tests, &slows, &ls);
            let plain_at = |b: BlockId| {
                let c = cond(b)?;
                let k = outs.get(&b)?;
                let hdr = self.tested_header(c, k)?;
                k.plain.contains(&hdr).then_some(c)
            };
            let still: FxHashSet<BlockId> = slows
                .iter()
                .copied()
                .filter(|&b| plain_at(b).is_some())
                .collect();
            if still.len() == slows.len() {
                proven.tests = (region.iter().copied())
                    .filter(|&b| plain_at(b).is_some_and(|c| tests.leave.contains(&c)))
                    .collect();
                proven.slows = slows;
                return proven;
            }
            slows = still;
        }
        proven
    }

    /// The header the test `c` read, as a term at a point where `k` is known, when `c` still
    /// holds what it read there.
    fn tested_header(&self, c: Local, k: &Known) -> Option<Rc<Term>> {
        let p = self.view_loops.hdrs.get(&c)?;
        let hdr = k.place(p);
        k.env.get(&c).filter(|t| t.contains(&hdr)).map(|_| hdr)
    }

    /// What is known at the end of each block of the copy of the loop `region` (before its
    /// terminator), with the accesses `slows` going on in the copy past the length.
    fn plain_flow(
        &self,
        h: BlockId,
        (region, known): (&[BlockId], &Known),
        tests: &Tests,
        slows: &FxHashSet<BlockId>,
        ls: &Locals,
    ) -> FxHashMap<BlockId, Known> {
        let inside: FxHashSet<BlockId> = region.iter().copied().collect();
        let mut ins: FxHashMap<BlockId, Known> = FxHashMap::default();
        let mut outs: FxHashMap<BlockId, Known> = FxHashMap::default();
        ins.insert(h, known.clone());
        let mut work = vec![h];
        while let Some(b) = work.pop() {
            let (stmts, term) = &self.blocks[b.0 as usize];
            let mut k = ins[&b].clone();
            stmts.iter().for_each(|s| k.stmt(s, ls));
            let mut edges: Vec<(BlockId, Known)> = vec![];
            // Where a block that tests nothing goes on (last of its ways) with what is known.
            let mut on = None;
            match term {
                Some(Terminator::Branch { cond, then, els }) => {
                    let c = match cond {
                        Operand::Copy(Place { local, proj }) if proj.is_empty() => Some(*local),
                        _ => None,
                    };
                    let is = |set: &FxHashSet<Local>| c.is_some_and(|c| set.contains(&c));
                    // The false side of a view test or of a zero length test: plain.
                    let mut plain = k.clone();
                    let view = is(&tests.plain) || is(&tests.leave);
                    if view || is(&self.view_loops.zeros) {
                        if let Some(hdr) = c.and_then(|c| self.tested_header(c, &k)) {
                            if !plain.plain.contains(&hdr) {
                                plain.plain.push(hdr);
                            }
                        }
                    }
                    let slow = is(&tests.slows);
                    // An index below the header's length: an element of a plain array.
                    let within = c.filter(|_| slow).and_then(|c| self.tested_header(c, &k));
                    if !view {
                        let mut k = k.clone();
                        k.plain.extend(within.filter(|h| !k.plain.contains(h)));
                        edges.push((*then, k));
                    }
                    // (One that has the range error alone in the copy doesn't come back.)
                    let ends = c.is_some_and(|c| self.view_loops.past.contains_key(&c));
                    if !slow || slows.contains(&b) && !ends {
                        edges.push((*els, plain));
                    }
                }
                Some(Terminator::Call {
                    callee,
                    args,
                    dest,
                    next,
                    unwind,
                }) => {
                    let quiet = self.quiet_call(callee, args);
                    if quiet.is_none() {
                        k.forget_memory(ls);
                    }
                    if let Some(pad) = unwind {
                        edges.push((*pad, k.clone()));
                    }
                    if let Some(p) = dest {
                        let t = quiet.map(|(d, args)| {
                            Rc::new(Term::Call(d, args.iter().map(|a| k.operand(a)).collect()))
                        });
                        k.write(p, ls);
                        k.define(p, t, ls);
                    }
                    on = Some(*next);
                }
                Some(t) => {
                    let ss = super::super::cfg::successors(t);
                    on = ss.last().copied();
                    let others = ss.len().saturating_sub(1);
                    edges.extend(ss.into_iter().take(others).map(|s| (s, k.clone())));
                }
                None => {}
            }
            TERMS.with(|t| t.set(t.get() + k.env.len()));
            match on {
                Some(s) => edges.push((s, k)),
                // (Asked for only at the tests.)
                None => _ = outs.insert(b, k),
            }
            for (s, k) in edges {
                if s == h || !inside.contains(&s) {
                    continue;
                }
                let changed = match ins.get_mut(&s) {
                    Some(old) => old.meet(&k),
                    None => {
                        ins.insert(s, k);
                        true
                    }
                };
                if changed {
                    work.push(s);
                }
            }
        }
        outs
    }

    /// Is this a call of a quiet function (quiet.rs) or of [`FLOAT_INDEX`] given only numbers,
    /// which then cannot write memory (it has nothing to write through, and module state is not
    /// quiet)? Its definition and those numbers when it is: the same numbers give the same
    /// result. The caller's location that an instance may take last (track_caller.rs, every
    /// caller-tracking call in a debug build) is only read for the error, so it is left out:
    /// two sites converting the same index give the same value.
    fn quiet_call<'a>(
        &self,
        callee: &vir::Callee,
        args: &'a [Operand],
    ) -> Option<(DefId, &'a [Operand])> {
        let number = |t: Ty| t.is_int() || t.is_float() || t == Ty::Bool;
        let vir::Callee::Func(f) = callee else {
            return None;
        };
        let (def, by_arg) = *self.view_loops.quiet.get(f)?;
        let args = match by_arg {
            true => args.split_last()?.1,
            false => args,
        };
        let numbers = args.iter().all(|a| match a {
            Operand::Const(_, t) => number(*t),
            Operand::Copy(p) => p.proj.is_empty() && number(self.locals[p.local.0 as usize].ty),
        });
        numbers.then_some((def, args))
    }

    /// The function's locals for [`Known`], for the headers that the branches of `region` test.
    fn locals_seen<'w>(&self, whole: &'w Whole, params: usize, region: &[BlockId]) -> Locals<'w> {
        let mut ls = Locals {
            whole,
            params,
            relevant: FxHashSet::default(),
        };
        let tested = region.iter().filter_map(|&b| {
            let c = super::branch_on(&self.blocks, b)?;
            Some([c, self.view_loops.hdrs.get(&c)?.local])
        });
        let mut work: Vec<Local> = tested.flatten().collect();
        while let Some(l) = work.pop() {
            if ls.relevant.insert(l) && ls.once(l) {
                work.extend(whole.reads.get(&l).into_iter().flatten().copied());
            }
        }
        ls
    }
}
