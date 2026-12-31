//! A closure that is called again while it runs (`hook(0)` in the closure `hook` holds) changes
//! what it captured under the call that is running. A variable two closures see lives with that:
//! its value is counted, and a borrow of it is held for a call (lowering's stabilized borrows).
//! A variable only one closure captured has no second name, so nothing would hold what the outer
//! run borrowed (#5571). It gets a cell, as if another closure changed it: the closure's own, which
//! the function that makes the closure has no part in (what else sees the variable is in a cell of
//! it already, `crate::moves`), so the closure can still go to another thread with a value that
//! cannot be copied.
//!
//! A class instance is an object of its own, so where the closure never gives the variable another
//! value, it needs no cell (#6408): its class is counted (`Capture::counted`), which is what holds
//! the parts of it the outer run borrowed.

use std::cell::{OnceCell, RefCell};
use std::rc::Rc;

use rustc_hash::{FxHashMap, FxHashSet};

use crate::ctx::{Ctx, Item};
use crate::defs::FnKind;
use crate::hir::{
    AdtKind, Callee, Def, DefId, Expr, ExprKind as E, FnDef, LocalId, PassMode, TyId, TyKind,
};
use crate::visit_ref::{self, Visit};

use super::fitting::run_by_call;
use super::reentrant_kept::{Notes, Place, Walks};
use super::stores::{primitive, runs_methods, Stores};
use crate::ownership::evidence::closure_reassigns;
use crate::ownership::fn_values::is_fn;

/// What an async C call keeps a pointer in (std/ffi/held_ptr.velt).
const HELD_PTR: &str = velt_common::std_item!(ffi_held_ptr, "HeldPtr");

/// Captures (`Capture::inner`) by closure.
type Captures = FxHashMap<DefId, FxHashSet<LocalId>>;

/// The captures a closure changes under its own outer run.
#[derive(Default)]
pub(super) struct Again {
    /// Those that get a cell of the closure's own.
    pub cells: Captures,
    /// The class instances that are only counted.
    pub counted: Captures,
}

impl Again {
    /// Gives the first a cell and has the others counted.
    pub(super) fn put(&self, cx: &mut Ctx) {
        super::super::cells::box_captures(cx, self.cells.clone());
        super::super::cells::count_captures(cx, &self.counted);
    }

    /// Are they `o`'s, those of the closures in `leave` aside?
    pub(super) fn same_but_for(&self, o: &Again, leave: &FxHashSet<DefId>) -> bool {
        let same = |a: &Captures, b: &Captures| {
            let all = a.iter().filter(|(d, _)| !leave.contains(d));
            let others = b.keys().filter(|d| !leave.contains(d)).count();
            all.clone().count() == others && all.into_iter().all(|(d, ls)| b.get(d) == Some(ls))
        };
        same(&self.cells, &o.cells) && same(&self.counted, &o.counted)
    }

    /// Has closure `d` those it has in `o`?
    pub(super) fn same_of(&self, o: &Again, d: DefId) -> bool {
        self.cells.get(&d) == o.cells.get(&d) && self.counted.get(&d) == o.counted.get(&d)
    }

    /// Those of the closures `fns`.
    pub(super) fn of_only(mut self, fns: &FxHashSet<DefId>) -> Again {
        self.cells.retain(|d, _| fns.contains(d));
        self.counted.retain(|d, _| fns.contains(d));
        self
    }
}

/// The captures of the closures `fns` that a closure changes and that may be called again by the
/// code it runs. `keep`: what the walks went by, for a reload.
pub(super) fn captures(
    cx: &mut Ctx,
    stores: &Stores,
    fns: &[DefId],
    keep: Option<&mut Walks>,
) -> Again {
    let mut found: Vec<(DefId, LocalId, TyId)> = vec![];
    for &d in fns {
        let info = cx.fn_info(d);
        // A closure that stays in its function is not stored: nothing can call it from outside.
        if info.kind != FnKind::Closure || !info.escaping || !cx.runs_code.contains(&d) {
            continue;
        }
        let Some(Def::Fn(f)) = &cx.defs[d.0 as usize] else {
            continue;
        };
        let changes = info.modified_captures | info.written_captures;
        for (i, c) in f.captures.iter().enumerate() {
            let l = &f.body.locals[c.inner.0 as usize];
            let changed = l.mutable || i >= 64 || changes & (1 << i) != 0;
            if c.mode == PassMode::Owned && changed && !l.boxed && !l.weak && l.name != "this" {
                found.push((d, c.inner, l.ty));
            }
        }
    }
    // A number is read where it is used: nothing borrows it.
    found.retain(|(_, _, t)| !cx.is_copy(*t));
    // The object of an interface value is counted: a borrow of what is in it is held. A cell is
    // for one that is replaced (and a method that captures its object could not be set in one,
    // `method_setter`).
    found.retain(|(d, l, t)| {
        !matches!(cx.ty.kind(*t), TyKind::Dyn(..)) || closure_reassigns(cx, *d, *l, 0)
    });
    // The pointer an async C call holds is in a closure the compiler wrote (`collect/c_async.rs`):
    // the library's thread runs it once, or its caller drops it unrun.
    if let Some(Item::Def(held)) = cx.std_def(HELD_PTR) {
        found.retain(|(_, _, t)| !matches!(cx.ty.kind(*t), TyKind::Adt(d, _) if *d == held));
    }
    let mut other: FxHashMap<DefId, bool> = FxHashMap::default();
    let w = World::of(cx, stores, keep.is_some().then(Default::default));
    found.retain(|(d, l, _)| {
        let again = other.entry(*d);
        let again = *again.or_insert_with(|| runs(&w, vec![*d], *d)) && open_use(&w, *d, *l);
        w.walked(*d);
        again
    });
    if let (Some(keep), Some(notes)) = (keep, &w.notes) {
        *keep = Walks::of(&w, notes.take(), w.given.get());
    }
    let mut out = Again::default();
    if found.is_empty() {
        return out;
    }
    let around = around(cx, found.iter().map(|(d, ..)| *d));
    let parents = match &around {
        Some(around) => super::super::cells::enclosing_fns_in(cx, around),
        None => super::super::cells::enclosing_fns(cx),
    };
    // A rest entry runs on its closure's environment, and is made nowhere itself: it follows its
    // closure (`sync_hidden_entries`).
    found.retain(|(d, ..)| parents.contains_key(d));
    let threaded = crate::moves::async_captured_in(cx, around.unwrap_or_else(|| cx.unit_defs()));
    for (d, l, t) in found {
        // Runs on several threads have their own copies of it, wherever on the way in it is
        // captured by them.
        let (mut at, mut outer, mut one) = (d, l, super::super::cells::boxable_local(cx, d, l));
        while let Some(&p) = parents.get(&at) {
            let Some(Def::Fn(f)) = &cx.defs[at.0 as usize] else {
                break;
            };
            let Some(c) = f.captures.iter().find(|c| c.inner == outer) else {
                break;
            };
            (at, outer) = (p, c.outer);
            one &= !threaded.contains(&(at, outer));
        }
        if one {
            let to = match is_class(cx, t) && !closure_reassigns(cx, d, l, 0) {
                true => &mut out.counted,
                false => &mut out.cells,
            };
            to.entry(d).or_default().insert(l);
        }
    }
    out
}

/// The functions the closures `of` are in, one in another, in order, by the table the modes left. `None`: it
/// doesn't have one of them, and every function is to be asked.
fn around(cx: &Ctx, of: impl Iterator<Item = DefId>) -> Option<Vec<usize>> {
    let mut out: Vec<usize> = vec![];
    for mut d in of {
        cx.kept_fns.parents.get(&d)?;
        while let Some(&p) = cx.kept_fns.parents.get(&d) {
            out.push(p.0 as usize);
            d = p;
        }
    }
    out.sort_unstable();
    out.dedup();
    Some(out)
}

/// Is a value of type `t` a class instance?
fn is_class(cx: &Ctx, t: TyId) -> bool {
    match cx.ty.kind(t) {
        TyKind::Adt(d, _) => cx.adt(*d).is_some_and(|a| a.kind == AdtKind::Class),
        _ => false,
    }
}

/// The program, and what its calls give the function params of its named functions.
pub(super) struct World<'a, 'm> {
    pub cx: &'a Ctx<'m>,
    pub stores: &'a Stores,
    given: OnceCell<Given>,
    /// What each body looked at runs ([`World::calls_of`]).
    calls: RefCell<FxHashMap<DefId, Rc<BodyCalls>>>,
    /// The function values a call through a value of each type may run ([`run_by_call`]).
    fitting: RefCell<FxHashMap<TyId, Option<Rc<[DefId]>>>>,
    /// What the walks read, where that is kept.
    notes: Option<RefCell<Notes>>,
}

/// The functions a body runs that are known where they are called, each once; `None` where it runs
/// anything else too.
type BodyCalls = Option<Vec<DefId>>;

/// For each param of a named function that gets function values: those its calls give it, `None`
/// where one gives another than a closure or function written there.
#[derive(Default)]
pub(super) struct Given {
    params: FxHashMap<(DefId, usize), Option<Vec<DefId>>>,
    /// The functions used as values: called from anywhere.
    values: FxHashSet<DefId>,
    /// The fewest arguments a call of each gives: a param past them may hold its default.
    fewest: FxHashMap<DefId, usize>,
    /// The body at hand, and the bodies that say something of each function, where that is asked for.
    at: Option<DefId>,
    by: FxHashMap<DefId, Vec<DefId>>,
}

impl<'a, 'm> World<'a, 'm> {
    /// `notes`: what the walks read is noted there.
    pub(super) fn of(cx: &'a Ctx<'m>, stores: &'a Stores, notes: Option<RefCell<Notes>>) -> Self {
        World {
            cx,
            stores,
            given: OnceCell::new(),
            calls: RefCell::default(),
            fitting: RefCell::default(),
            notes,
        }
    }

    /// A walk comes to function `at`.
    fn reads(&self, at: DefId) {
        if let Some(notes) = &self.notes {
            notes.borrow_mut().now.insert(at);
        }
    }

    /// What was read since the last closure was read for `d`.
    fn walked(&self, d: DefId) {
        if let Some(notes) = &self.notes {
            let mut notes = notes.borrow_mut();
            let read = std::mem::take(&mut notes.now);
            notes.walks.push((d, read));
        }
    }

    /// What `f`, the body of `at`, runs. Many closures reach the same functions: each body is read once.
    fn calls_of(&self, at: DefId, f: &FnDef) -> Rc<BodyCalls> {
        if let Some(known) = self.calls.borrow().get(&at) {
            return known.clone();
        }
        crate::check_work::add_rerun_body();
        let named = self.cx.fn_info(at).kind != FnKind::Closure;
        let mut calls = Calls::of(self, at, f, named);
        visit_ref::block(&f.body.block, &mut calls);
        let Calls {
            other, mut callees, ..
        } = calls;
        callees.sort_unstable();
        callees.dedup();
        let calls = Rc::new((!other).then_some(callees));
        self.calls.borrow_mut().insert(at, calls.clone());
        calls
    }

    /// The function values that a call of `e` may run, by its type; `None` where they are not all known.
    ///
    /// Only the first ask of a type sets `Stores::looked_around`. Whoever asks this while the functions are
    /// checked one by one (`super::check_fns`) has to set it on an answer that is known already, too.
    fn fitting(&self, e: &Expr) -> Option<Rc<[DefId]>> {
        if let Some(known) = self.fitting.borrow().get(&e.ty) {
            return known.clone();
        }
        let fit: Option<Rc<[DefId]>> = run_by_call(self.cx, self.stores, e).map(Rc::from);
        self.fitting.borrow_mut().insert(e.ty, fit.clone());
        fit
    }

    /// The param that variable `e` of `f` (the body of `at`) is, or a capture of one, where its function is
    /// one called by name and never assigns it.
    fn place(&self, at: DefId, f: &FnDef, e: &Expr) -> Option<Place> {
        let l = match &e.kind {
            E::Local(l, _) => *l,
            E::UnwrapSome(x, _) | E::WrapSome(x) => return self.place(at, f, x),
            _ => return None,
        };
        let (d, l) = crate::ownership::kept_fns::root(self.cx, at, f, l)?;
        let Some(Def::Fn(of)) = &self.cx.defs[d.0 as usize] else {
            return None;
        };
        let info = self.cx.fn_info(d);
        let i = of.params.iter().position(|p| p.local == l)?;
        if info.kind != FnKind::Free || info.rest || of.body.locals[l.0 as usize].mutable {
            return None;
        }
        Some((d, i))
    }

    /// The function values variable `e` of `f` (the body of `at`) may hold, where it is such a param and its
    /// function is only called by name.
    fn param_values(&self, at: DefId, f: &FnDef, e: &Expr) -> Option<Vec<DefId>> {
        let (d, i) = self.place(at, f, e)?;
        if let Some(notes) = &self.notes {
            notes.borrow_mut().places.insert((d, i));
        }
        let given = (self.given).get_or_init(|| Given::of(self.cx, self.notes.is_some()));
        let known = !given.values.contains(&d) && given.fewest.get(&d).is_some_and(|n| i < *n);
        match known {
            true => given.params.get(&(d, i)).cloned().flatten(),
            false => None,
        }
    }
}

impl Given {
    /// Read off every call of the program. `by`: with who says what.
    fn of(cx: &Ctx, by: bool) -> Given {
        let mut out = Given::default();
        for i in crate::body::lazy_std::walked(cx, cx.defs.len()) {
            out.at = by.then_some(DefId(i as u32));
            if let Some(Def::Fn(f)) = &cx.defs[i] {
                visit_ref::block(&f.body.block, &mut out);
            }
            let global = cx.global(DefId(i as u32)).and_then(|g| g.init.as_ref());
            if let Some(Def::Global(g)) = &cx.defs[i] {
                visit_ref::expr(&g.init, &mut out);
            } else if let Some(init) = global {
                visit_ref::expr(init, &mut out);
            }
            if let crate::defs::DefInfo::Adt(a) = &cx.info[i] {
                let own = a.fields.iter().filter_map(|f| f.default.as_ref());
                let redefined = a.redefined.iter().filter_map(|r| r.init.as_ref());
                own.chain(redefined)
                    .for_each(|init| visit_ref::expr(init, &mut out));
            }
        }
        out.at = None;
        out
    }

    /// The bodies that say something of the functions of `places`.
    pub(super) fn givers(&self, places: &FxHashSet<Place>) -> FxHashSet<DefId> {
        let by = places.iter().filter_map(|(d, _)| self.by.get(d));
        by.flatten().copied().collect()
    }

    /// What is said of `places`, in order.
    pub(super) fn of_places(&self, places: &FxHashSet<Place>) -> Vec<Said> {
        let mut out = vec![];
        for (d, i) in places {
            let mut values = self.params.get(&(*d, *i)).cloned();
            if let Some(Some(vs)) = &mut values {
                vs.sort_unstable();
            }
            let (is_value, fewest) = (self.values.contains(d), self.fewest.get(d).copied());
            if is_value || fewest.is_some() {
                out.push(((*d, *i), is_value, fewest, values));
            }
        }
        out.sort_unstable();
        out
    }

    fn note(&mut self, of: DefId) {
        if let Some(at) = self.at {
            let by = self.by.entry(of).or_default();
            if by.last() != Some(&at) {
                by.push(at);
            }
        }
    }
}

/// What the calls of a body say of one param: its function is a value, the fewest arguments, and the function
/// values it is given.
type Said = (Place, bool, Option<usize>, Option<Option<Vec<DefId>>>);

impl Visit for Given {
    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            E::FnRef(d, _) => {
                self.note(*d);
                self.values.insert(*d);
            }
            E::Call {
                callee: Callee::Def(d, _),
                args,
            } => {
                self.note(*d);
                let fewest = self.fewest.entry(*d).or_insert(args.len());
                *fewest = args.len().min(*fewest);
                for (i, a) in args.iter().enumerate() {
                    let v = match &a.kind {
                        E::Closure(c) => Some(*c),
                        E::FnRef(g, _) => Some(*g),
                        _ => None,
                    };
                    let known = (self.params.entry((*d, i))).or_insert_with(|| Some(vec![]));
                    match (known.as_mut(), v) {
                        (Some(vs), Some(v)) => vs.push(v),
                        _ => *known = None,
                    }
                }
            }
            _ => {}
        }
    }
}

/// May one of the functions `from` run closure `d`: is it among the functions their bodies call,
/// theirs, and so on? A call of a function value runs one of the program's values that fits the
/// type of the call ([`run_by_call`]). So `own.map((x) => f(x))` with `f: (r: Row) => number` runs no
/// closure over a number, and `own.sort((a, b) => a - b)` only the one written there: a function
/// with a name calls, through a param, what each call of it is given.
fn runs(w: &World, from: Vec<DefId>, d: DefId) -> bool {
    let (cx, stores) = (w.cx, w.stores);
    let mut seen: FxHashSet<DefId> = from.iter().copied().collect();
    let mut work = from;
    while let Some(at) = work.pop() {
        w.reads(at);
        if !cx.runs_code.contains(&at) && !cx.reaches_writes.contains(&at) {
            continue;
        }
        let (true, Some(Def::Fn(f))) = (stores.runs_of(at).is_some(), &cx.defs[at.0 as usize])
        else {
            return true;
        };
        match &*w.calls_of(at, f) {
            Some(callees) if callees.binary_search(&d).is_err() => {
                work.extend(callees.iter().filter(|c| seen.insert(**c)));
            }
            _ => return true,
        }
    }
    false
}

/// Is a use of variable `l` in closure `d` still open where `d` may run again? Not one that is
/// over before: `l` as an argument of a call that runs no `d` (`seen.get(n)`, `seen.set(n, r)`,
/// whose results are values of their own), a number read out of it, or another value for it. A
/// cache is only used so.
fn open_use(w: &World, d: DefId, l: LocalId) -> bool {
    let Some(Def::Fn(f)) = &w.cx.defs[d.0 as usize] else {
        return true;
    };
    let mut uses = Uses {
        w,
        cx: w.cx,
        f,
        d,
        l,
        over: FxHashSet::default(),
        open: false,
    };
    visit_ref::block(&f.body.block, &mut uses);
    uses.open
}

struct Uses<'a, 'm> {
    w: &'a World<'a, 'm>,
    cx: &'a Ctx<'m>,
    f: &'a FnDef,
    d: DefId,
    l: LocalId,
    /// The uses found to be over.
    over: FxHashSet<*const Expr>,
    open: bool,
}

impl Uses<'_, '_> {
    /// Is `e` a number or the like, read where it is used? Text may be bound where it is.
    fn read(&self, e: &Expr) -> bool {
        primitive(self.cx, e.ty) && !matches!(self.cx.ty.kind(e.ty), TyKind::Str)
    }

    /// May evaluating `e` run the closure again?
    fn runs(&self, e: &Expr) -> bool {
        let mut calls = Calls::of(self.w, self.d, self.f, false);
        visit_ref::expr(e, &mut calls);
        calls.other || calls.callees.contains(&self.d) || runs(self.w, calls.callees, self.d)
    }
}

impl Visit for Uses<'_, '_> {
    fn expr(&mut self, e: &Expr) {
        let of = |x: &Expr| matches!(x.kind, E::Local(l, _) if l == self.l);
        match &e.kind {
            E::Local(l, _) if *l == self.l => {
                self.open |= !self.over.contains(&(e as *const Expr));
            }
            E::Closure(c) => {
                self.open |= match &self.cx.defs[c.0 as usize] {
                    Some(Def::Fn(g)) => g.captures.iter().any(|k| k.outer == self.l),
                    _ => true,
                };
            }
            E::Call { args, .. } if args.iter().any(of) && !self.runs(e) => {
                let own = args.iter().filter(|a| of(a));
                self.over.extend(own.map(|a| a as *const Expr));
            }
            // The variable gets another value once that is there: nothing is borrowed.
            E::Assign { place, .. } if of(place) => {
                self.over.insert(&**place as *const Expr);
            }
            E::Field { base, .. } if of(base) && self.read(e) => {
                self.over.insert(&**base as *const Expr);
            }
            E::Index { base, index, .. } if of(base) && self.read(e) && !self.runs(index) => {
                self.over.insert(&**base as *const Expr);
            }
            _ => {}
        }
    }
}

/// What a body runs: functions known where they are called, and whether anything else.
pub(super) struct Calls<'a, 'm> {
    w: &'a World<'a, 'm>,
    cx: &'a Ctx<'m>,
    /// The function whose body it is.
    at: DefId,
    f: &'a FnDef,
    named: bool,
    pub other: bool,
    pub callees: Vec<DefId>,
    /// The types of the function values it runs, and the params they are, instead of those that fit.
    pub asked: Option<Vec<(TyId, Option<Place>)>>,
}

impl<'a, 'm> Calls<'a, 'm> {
    pub fn of(w: &'a World<'a, 'm>, at: DefId, f: &'a FnDef, named: bool) -> Self {
        Calls {
            w,
            cx: w.cx,
            at,
            f,
            named,
            other: false,
            callees: vec![],
            asked: None,
        }
    }

    /// Is the function value `e` one the function was given, by a call that says which?
    fn given(&self, e: &Expr) -> bool {
        match &e.kind {
            E::Local(l, _) => self.named && self.f.params.iter().any(|p| p.local == *l),
            E::UnwrapSome(x, _) | E::WrapSome(x) => self.given(x),
            _ => false,
        }
    }

    /// A call of code not known where it is called.
    fn unknown(&mut self, callee: &Callee) {
        match callee {
            Callee::Indirect(c) if self.given(c) => {}
            Callee::Indirect(c) => self.value(c),
            _ => self.other = true,
        }
    }

    /// The function value `e` is run: what the calls of a function give its param `e`, or one of
    /// those of the program that fit its type.
    fn value(&mut self, e: &Expr) {
        if let Some(asked) = &mut self.asked {
            return asked.push((e.ty, self.w.place(self.at, self.f, e)));
        }
        match self.w.fitting(e) {
            Some(fit) => match self.w.param_values(self.at, self.f, e) {
                Some(given) => self.callees.extend(given),
                None => self.callees.extend(fit.iter()),
            },
            None => self.other = true,
        }
    }

    /// The function values among `args`: a closure or function named there is a callee
    /// ([`Visit::expr`] finds it), and so is one a block makes.
    fn args(&mut self, args: &[Expr]) {
        for a in args {
            let known = match &a.kind {
                E::Closure(_) | E::FnRef(..) | E::Block(_) | E::Lit(_) => true,
                _ => self.given(a),
            };
            if is_fn(self.cx, a.ty) && !known {
                self.value(a);
            }
        }
    }
}

impl Visit for Calls<'_, '_> {
    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            E::Await(_) => self.other = true,
            E::Closure(d) | E::FnRef(d, _) => self.callees.push(*d),
            E::New { def, args, .. } => {
                self.callees.extend(self.cx.adt(*def).and_then(|a| a.ctor));
                self.args(args);
            }
            E::Call {
                callee: Callee::Intrinsic(i),
                args,
            } => self.other |= args.iter().any(|a| runs_methods(self.cx, *i, a)),
            E::Call { callee, args } => {
                match self.w.stores.callees(self.cx, callee, args) {
                    Some(cs) => self.callees.extend(cs),
                    None => self.unknown(callee),
                }
                self.args(args);
            }
            _ => {}
        }
    }
}
