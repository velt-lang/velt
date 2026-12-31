//! Calls of a function value whose body is known: a `const` holding one arrow or function
//! expression (`const see = (s: string): void => { … }`), at module level, in a function, or
//! captured by a closure. What such a call writes is what the body writes (replaceable.rs), as for
//! a declared function. A parameter holds what the caller gives it, which the call may tell
//! (`xs.map((x) => …)`, callee_stores.rs). A `let`, a field, an element or a value chosen at run
//! time may hold any function.

use std::cell::{Cell, Ref, RefCell};

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::{FileId, Span};
use velt_sema::hir::{self, Callee, DefId, ExprKind as K, Intrinsic, LocalId, StmtKind as S};

use super::frame_envs::children;
use super::record::{Said, Say};
use super::whole::Whole;
use crate::lower::record::Overview;

/// What a function value is known to be.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Held {
    Closure(DefId),
    /// The function's own argument at this position (after its captures).
    Param(usize),
}

impl Say for Held {
    fn say(&self) -> Said {
        match self {
            Held::Closure(d) => d.say(),
            Held::Param(i) => i.say(),
        }
    }
}

/// What the callee expression and the arguments of each call hold, by the address of the
/// expression: the program is not changed while it is lowered, and a copy of a call made
/// meanwhile is one not known. The functions of a file are walked when it is first asked about one:
/// a reload of `velt dev` asks about few.
pub(super) struct KnownCalls {
    found: RefCell<Found>,
    /// Was every function looked through but for the calm ones ([`KnownCalls::look_everywhere`])?
    everywhere: Cell<bool>,
    /// The module constants that hold one closure.
    constants: FxHashMap<DefId, DefId>,
    /// The address of the program they were found in, which alone they are asked of.
    program: usize,
}

/// Which program `hir` is: nothing of it is read.
fn address(hir: Whole<'_>) -> usize {
    super::record::table(|o| std::ptr::from_ref(hir.program(o)) as usize)
}

#[derive(Default)]
struct Found {
    by_expr: FxHashMap<usize, Held>,
    /// The same by place in the function at an address, as its questions name them (keep/again.rs): two
    /// functions may have one place, as a static method's copies for the subclasses of its class.
    at: FxHashMap<(usize, Span), Held>,
    /// The closures that a constant of a function holds, and those of them that go anywhere but to a
    /// call as its callee.
    named: FxHashSet<DefId>,
    values: FxHashSet<DefId>,
    /// What the variables called or given hold, of the function at an address.
    vars: FxHashMap<(usize, LocalId), Held>,
    /// The functions of each file not walked yet.
    left: FxHashMap<FileId, Vec<DefId>>,
}

impl KnownCalls {
    /// `of`: the function that `e` is in. An expression that lowering copied (a `finally` has a copy for
    /// each way out of its `try`) isn't known by its address, but a variable is still that variable.
    pub(super) fn get(
        &self,
        hir: Whole<'_>,
        of: Option<&hir::FnDef>,
        e: &hir::Expr,
    ) -> Option<Held> {
        self.look(hir, e.span.file);
        let found = self.found.borrow();
        let known = found.by_expr.get(&key(e)).copied();
        known.or_else(|| match &e.kind {
            K::Local(l, _) => found.vars.get(&(at_address(of?), *l)).copied(),
            _ => constant(&self.constants, e),
        })
    }

    /// The closures module constants hold, which every function that calls one by its name knows.
    pub(super) fn of_constants(&self) -> impl Iterator<Item = DefId> + '_ {
        self.constants.values().copied()
    }

    /// The closure `e` is known to be, an expression of the program itself.
    pub(super) fn closure(&self, hir: Whole<'_>, e: &hir::Expr) -> Option<DefId> {
        match self.get(hir, None, e)? {
            Held::Closure(d) => Some(d),
            Held::Param(_) => None,
        }
    }

    /// Does the variable `l` of `f` hold one closure, for good? Asked to check what is known of a call.
    pub(super) fn held_by(&self, f: &hir::FnDef, l: LocalId) -> bool {
        let found = self.found.borrow();
        matches!(found.vars.get(&(at_address(f), l)), Some(Held::Closure(_)))
    }

    /// Is the closure `d` one of a function's constant that is only ever called? Of one whose file was
    /// asked about ([`KnownCalls::look`]).
    pub(super) fn only_called(&self, d: DefId) -> bool {
        let found = self.found.borrow();
        found.named.contains(&d) && !found.values.contains(&d)
    }

    pub(super) fn at(&self, hir: Whole<'_>, of: &hir::FnDef, at: Span) -> Option<Held> {
        self.look(hir, at.file);
        let found = self.found.borrow();
        found.at.get(&(at_address(of), at)).copied()
    }

    /// Walks the functions of `file`, if none asked for them yet. An expression may be of another
    /// file than the function it is in (a default argument, at each call that leaves it out): who
    /// asks about one looks at its function's file too (`Cx::look_for_calls`). A constant's,
    /// evaluated where it is used, holds no call of what it captures.
    pub(super) fn look(&self, hir: Whole<'_>, file: FileId) {
        let mut found = self.found.borrow_mut();
        let Some(fns) = found.left.remove(&file) else {
            return;
        };
        self.walk(hir, fns, &mut found);
    }

    /// [`KnownCalls::look`] of every file, but for the functions that are `calm` (can_throw/calm.rs), which
    /// make no closure and call no function value.
    fn look_everywhere(&self, hir: Whole<'_>, calm: &[bool]) {
        let mut found = self.found.borrow_mut();
        let is_calm = |d: &DefId| calm.get(d.0 as usize) == Some(&true);
        let mut fns = vec![];
        found.left.retain(|_, left| {
            fns.extend(left.iter().copied().filter(|d| !is_calm(d)));
            left.retain(is_calm);
            !left.is_empty()
        });
        self.walk(hir, fns, &mut found);
        self.everywhere.set(true);
    }

    /// All that is known, for whoever reads it on several threads; `None` where not every function was
    /// looked through yet.
    pub(super) fn all(&self) -> Option<All<'_>> {
        self.everywhere.get().then(|| All {
            found: self.found.borrow(),
            constants: &self.constants,
        })
    }

    fn walk(&self, hir: Whole<'_>, fns: Vec<DefId>, found: &mut Found) {
        let mut w = Walk {
            hir,
            constants: &self.constants,
            out: found,
        };
        super::record::table(|o| {
            for d in fns {
                if let hir::Def::Fn(f) = &hir.all_defs(o)[d.0 as usize] {
                    w.block(&f.body.block, f, &mut params(f));
                }
            }
        });
    }

    /// Are these the calls of `hir`? A reload replaces the program, and the expressions of another
    /// may lie at the addresses of the old one's.
    pub(super) fn is_of(&self, hir: Whole<'_>) -> bool {
        self.program == address(hir)
    }

    /// Does each constant hold the function it holds in `other`?
    pub(super) fn same_constants(&self, other: &KnownCalls) -> bool {
        self.constants == other.constants
    }

    /// Those of `hir`, whose code assigns the module variables `reassigned` as a whole.
    pub(super) fn of(hir: Whole<'_>, reassigned: &FxHashSet<DefId>, o: Overview<'_>) -> KnownCalls {
        let mut constants = FxHashMap::default();
        let mut found = Found::default();
        for (i, def) in hir.all_defs(o).iter().enumerate() {
            let d = DefId(i as u32);
            match def {
                hir::Def::Global(g) => {
                    if let (Some(c), false) = (literal(&g.init), reassigned.contains(&d)) {
                        constants.insert(d, c);
                    }
                }
                hir::Def::Fn(f) => found.left.entry(f.span.file).or_default().push(d),
                _ => {}
            }
        }
        KnownCalls {
            found: RefCell::new(found),
            everywhere: Cell::new(false),
            constants,
            program: address(hir),
        }
    }
}

/// What [`KnownCalls::all`] gives.
pub(super) struct All<'k> {
    found: Ref<'k, Found>,
    constants: &'k FxHashMap<DefId, DefId>,
}

impl All<'_> {
    pub(super) fn calls(&self) -> Calls<'_> {
        Calls {
            found: &self.found,
            constants: self.constants,
        }
    }
}

/// [`KnownCalls`] of which every function was looked through.
#[derive(Clone, Copy)]
pub(super) struct Calls<'k> {
    found: &'k Found,
    constants: &'k FxHashMap<DefId, DefId>,
}

impl Calls<'_> {
    /// As [`KnownCalls::closure`].
    pub(super) fn closure(self, e: &hir::Expr) -> Option<DefId> {
        let known = self.found.by_expr.get(&key(e)).copied();
        match known.or_else(|| constant(self.constants, e))? {
            Held::Closure(d) => Some(d),
            Held::Param(_) => None,
        }
    }
}

/// The closure that the module constant `e` holds.
fn constant(constants: &FxHashMap<DefId, DefId>, e: &hir::Expr) -> Option<Held> {
    match &e.kind {
        K::Global(d) => constants.get(d).copied().map(Held::Closure),
        _ => None,
    }
}

/// Where a function of the program is, which holds still as its expressions do.
fn at_address(f: &hir::FnDef) -> usize {
    std::ptr::from_ref(f) as usize
}

fn key(e: &hir::Expr) -> usize {
    std::ptr::from_ref(e) as usize
}

/// The locals of a function that hold one function.
type Names = FxHashMap<LocalId, Held>;

fn params(f: &hir::FnDef) -> Names {
    let own = f.params.iter().skip(f.captures.len()).enumerate();
    own.filter(|(_, p)| {
        let l = &f.body.locals[p.local.0 as usize];
        !l.mutable && !l.boxed
    })
    .map(|(i, p)| (p.local, Held::Param(i)))
    .collect()
}

struct Walk<'h, 'k> {
    hir: Whole<'h>,
    constants: &'k FxHashMap<DefId, DefId>,
    out: &'k mut Found,
}

/// The closure `e` makes: a literal, or a function converted to another function type that calls
/// it (a block holding the literal and an adapter) is not one.
fn literal(e: &hir::Expr) -> Option<DefId> {
    match &e.kind {
        K::Closure(d) => Some(*d),
        _ => None,
    }
}

/// The member of a recursive group of closures that `e` is, made by another of them
/// (`Intrinsic::ClosureSibling`).
fn sibling(e: &hir::Expr) -> Option<DefId> {
    match &e.kind {
        K::Call {
            callee: Callee::Intrinsic(Intrinsic::ClosureSibling(d)),
            ..
        } => Some(*d),
        _ => None,
    }
}

/// The closure that the constant `l`, declared without its value, is given by one of the statements
/// `then` of its block: closures written before it use it (velt_sema `forward_consts.rs`), and none
/// calls it earlier.
fn late(l: LocalId, then: &[hir::Stmt], f: &hir::FnDef) -> Option<DefId> {
    if f.body.locals[l.0 as usize].mutable {
        return None;
    }
    then.iter().find_map(|s| match &s.kind {
        S::Expr(hir::Expr {
            kind: K::Assign { place, value },
            ..
        }) if matches!(place.kind, K::Local(x, _) if x == l) => literal(value),
        _ => None,
    })
}

impl Walk<'_, '_> {
    /// What `e` holds: a literal, or a name or module constant holding one.
    fn holds(&self, e: &hir::Expr, names: &Names) -> Option<Held> {
        match &e.kind {
            K::Closure(d) => Some(Held::Closure(*d)),
            K::Local(l, _) => names.get(l).copied(),
            K::Global(d) => self.constants.get(d).copied().map(Held::Closure),
            K::Call {
                callee: Callee::Intrinsic(Intrinsic::Share),
                args,
            } => match args.as_slice() {
                [x] => self.holds(x, names),
                _ => None,
            },
            _ => None,
        }
    }

    fn block(&mut self, b: &hir::Block, f: &hir::FnDef, names: &mut Names) {
        for (i, s) in b.stmts.iter().enumerate() {
            if let S::Let { local, init: None } = &s.kind {
                if let Some(d) = late(*local, &b.stmts[i + 1..], f) {
                    self.out.named.insert(d);
                    names.insert(*local, Held::Closure(d));
                }
            }
            self.stmt(s, f, names);
        }
        if let Some(e) = &b.value {
            self.expr(e, f, names);
        }
    }

    fn stmt(&mut self, s: &hir::Stmt, f: &hir::FnDef, names: &mut Names) {
        match &s.kind {
            S::Let { local, init } => {
                let Some(init) = init else { return };
                let l = &f.body.locals[local.0 as usize];
                if let (Some(d), false, false) = (literal(init), l.mutable, l.boxed) {
                    // (It may call itself.)
                    self.out.named.insert(d);
                    names.insert(*local, Held::Closure(d));
                    return self.closure(d, names);
                }
                // In a member of a recursive group: another member, or itself, by its name.
                if let (Some(d), false, false) = (sibling(init), l.mutable, l.boxed) {
                    names.insert(*local, Held::Closure(d));
                    return;
                }
                self.expr(init, f, names);
                if let (Some(c), false, false) = (self.holds(init, names), l.mutable, l.boxed) {
                    names.insert(*local, c);
                }
            }
            S::LetPat { init, .. } => self.expr(init, f, names),
            S::Expr(init) | S::Return(Some(init)) => self.expr(init, f, names),
            S::Return(None) | S::Break(_) | S::Continue(_) => {}
            S::If { cond, then, els } => {
                self.expr(cond, f, names);
                self.block(then, f, names);
                els.iter().for_each(|b| self.block(b, f, names));
            }
            S::While {
                cond, body, step, ..
            } => {
                self.expr(cond, f, names);
                self.block(body, f, names);
                step.iter().for_each(|e| self.expr(e, f, names));
            }
            S::ForOf { iter, body, .. } => {
                self.expr(iter, f, names);
                self.block(body, f, names);
            }
            S::Try {
                body,
                catch,
                finally,
            } => {
                self.block(body, f, names);
                catch.iter().for_each(|(_, b)| self.block(b, f, names));
                finally.iter().for_each(|b| self.block(b, f, names));
            }
            S::Block(b) => self.block(b, f, names),
        }
    }

    /// The body of the closure `d`. What it captures it knows by the names its creator does, but for its
    /// creator's arguments.
    fn closure(&mut self, d: DefId, names: &Names) {
        let hir::Def::Fn(c) = self.hir.def(d) else {
            return;
        };
        let captured: Names = (c.captures.iter())
            .filter_map(|cap| match names.get(&cap.outer)? {
                h @ Held::Closure(_) => Some((cap.inner, *h)),
                Held::Param(_) => None,
            })
            .collect();
        if !captured.is_empty() {
            let mut own = params(c);
            own.extend(captured);
            self.block(&c.body.block, c, &mut own);
        }
    }

    fn expr(&mut self, e: &hir::Expr, f: &hir::FnDef, names: &mut Names) {
        match &e.kind {
            K::Block(b) => return self.block(b, f, names),
            K::Closure(d) => {
                self.out.values.insert(*d);
                return self.closure(*d, names);
            }
            K::Call {
                callee: Callee::Intrinsic(Intrinsic::ClosureSibling(d)),
                ..
            } => _ = self.out.values.insert(*d),
            K::Local(l, _) => {
                if let Some(Held::Closure(d)) = names.get(l) {
                    self.out.values.insert(*d);
                }
            }
            // The value of a constant declared without it ([`late`]).
            K::Assign { place, value } => {
                if let (K::Local(l, _), Some(d)) = (&place.kind, literal(value)) {
                    if names.get(l) == Some(&Held::Closure(d)) {
                        return self.closure(d, names);
                    }
                }
            }
            K::Call { callee, args } => {
                let callee = match callee {
                    Callee::Indirect(c) => Some(&**c),
                    _ => None,
                };
                for x in callee.into_iter().chain(args) {
                    if let Some(h) = self.holds(x, names) {
                        if let K::Local(l, _) = &x.kind {
                            self.out.vars.insert((at_address(f), *l), h);
                        }
                        self.out.at.entry((at_address(f), x.span)).or_insert(h);
                        self.out.by_expr.insert(key(x), h);
                    }
                }
                let direct = callee
                    .filter(|c| matches!(c.kind, K::Local(..)) && self.holds(c, names).is_some());
                if direct.is_some() {
                    return args.iter().for_each(|x| self.expr(x, f, names));
                }
            }
            _ => {}
        }
        children(e, &mut |x| self.expr(x, f, names));
    }
}

impl super::Cx<'_> {
    /// Does the variable `l` of `d` hold one closure for good ([`KnownCalls::held_by`])?
    pub(super) fn held_for_good(&mut self, d: DefId, l: hir::LocalId) -> bool {
        let f = self.hir.def(d);
        matches!(f, hir::Def::Fn(f) if self.known_calls().held_by(f, l))
    }

    /// The calls of every function that isn't `calm`.
    pub(super) fn all_known_calls(&mut self, calm: &[bool]) -> std::rc::Rc<KnownCalls> {
        let hir = self.hir;
        self.known_calls();
        let Some(known) = self.known_calls.clone() else {
            super::ice("no known calls")
        };
        known.look_everywhere(hir, calm);
        known
    }
}
