//! What a function may replace below what it is given (`touch(q)` with `q.c.s = "b"` replaces
//! `q.c.s`, nothing above it): a part of another param read before a call of one stays valid
//! when the call replaces nothing on the way to it, so it needs no share (`let_borrow.rs`).

use std::hash::BuildHasher;
use std::rc::Rc;

use rustc_hash::{FxHashMap, FxHashSet};

use super::uses::Proj;
use crate::ctx::Ctx;
use crate::defs::FnKind;
use crate::hir::{
    Callee, Def, DefId, Expr, ExprKind as E, FnDef, Intrinsic, LocalId, StmtKind as S, TyKind,
    UseMode,
};
use crate::ownership::by_program::{may_be_another, may_override};
use crate::visit_ref::{self, Visit};

/// A path from a param to a place below it.
pub(super) type Path = Vec<Proj>;

/// For each function whose stores are known: the paths, from any of its params (its captures
/// too), of the places it may replace: assign a value that is not Copy to, change in place, or
/// move out of, itself or through the functions it calls. A place none of them is on the way
/// to stays where it is while the function runs. A function not here may replace anything.
#[derive(Default)]
pub(super) struct Stores {
    pub(super) of: FxHashMap<DefId, Vec<Path>>,
    /// The methods a virtual call of each class's slot may run (the class's and its subclasses').
    pub(super) virtuals: FxHashMap<(DefId, u32), Vec<DefId>>,
    /// What each function runs, for `runs_code::written_by`.
    pub(super) runs: FxHashMap<DefId, Runs>,
    /// The program's function values: its closures, and the functions used as one. A call through
    /// a function value not known here runs one of them (`keeps.rs`).
    pub(super) values: Vec<DefId>,
    /// The closures among them that are only passed to calls (`FnInfo::escaping`), so none is
    /// ever read from where it was stored. Only bodies of functions say so: one in a module
    /// constant's initializer (`const o = mk((q) => …)`) may be stored without being marked.
    pub(super) passed: FxHashSet<DefId>,
    /// The bodies of each generated function (`runs_code::generated_bodies`), whose own is empty.
    pub(super) generated: FxHashMap<DefId, Vec<DefId>>,
    /// What each body says by itself, all the above is made of, as one number (`super::again`).
    pub said: FxHashMap<DefId, u64>,
    /// A question went to all function values of the program, or all its hooks, and not to those a body
    /// names (`super::again`).
    pub looked_around: std::cell::Cell<bool>,
    /// Those of the program this one is an edit of, and the functions asked again since: what each function
    /// says is here for these alone, and all that is one for the program is there (`super::stores_again`).
    pub(super) kept: Option<Rc<Stores>>,
    pub(super) own: FxHashSet<DefId>,
}

/// More paths than this, or a longer path, is cut to a shorter one (which covers more).
pub(super) const MAX_PATHS: usize = 16;
const MAX_LEN: usize = 8;

impl Stores {
    /// The paths a call with `callee` and `args` may replace below each of its arguments, when
    /// every function it may run is known.
    pub fn of_call(&self, cx: &Ctx, callee: &Callee, args: &[Expr]) -> Option<Vec<Path>> {
        let mut paths = vec![];
        for d in self.callees(cx, callee, args)? {
            for p in self.of_fn(d)? {
                add(&mut paths, p.clone());
            }
        }
        Some(paths)
    }

    /// The paths function `d` may replace below its params, when known.
    pub fn of_fn(&self, d: DefId) -> Option<&[Path]> {
        self.at(d).of.get(&d).map(|p| p.as_slice())
    }

    /// Where what function `d` says is.
    fn at(&self, d: DefId) -> &Stores {
        match &self.kept {
            Some(kept) if !self.own.contains(&d) => kept,
            _ => self,
        }
    }

    /// Where what is one for the program is.
    fn program(&self) -> &Stores {
        self.kept.as_deref().unwrap_or(self)
    }

    /// What function `d` runs.
    pub fn runs_of(&self, d: DefId) -> Option<&Runs> {
        self.at(d).runs.get(&d)
    }

    /// The program's function values.
    pub fn values(&self) -> &[DefId] {
        &self.program().values
    }

    /// Is closure `d` only passed to calls?
    pub fn is_passed(&self, d: DefId) -> bool {
        self.at(d).passed.contains(&d)
    }

    /// The bodies of the generated function `d`.
    pub fn bodies(&self, d: DefId) -> Option<&Vec<DefId>> {
        self.program().generated.get(&d)
    }

    /// May function `d` run code not known where it is called (`runs_code.rs`)?
    pub fn runs_code_fn(cx: &Ctx, d: DefId) -> bool {
        // A function of std's a check by units leaves out (`lazy_std::walks`) is not known.
        cx.runs_code.contains(&d) || !crate::body::lazy_std::walks(cx, d)
    }

    /// May a call with `callee` run code not known where it is written (`runs_code.rs`)?
    pub fn runs_code(&self, cx: &Ctx, callee: &Callee, args: &[Expr]) -> bool {
        match self.callees(cx, callee, args) {
            Some(cs) => cs.iter().any(|d| Self::runs_code_fn(cx, *d)),
            None => true,
        }
    }

    /// The functions a call may run: a known function or closure, or each method a virtual
    /// call may choose.
    pub(super) fn callees(&self, cx: &Ctx, callee: &Callee, args: &[Expr]) -> Option<Vec<DefId>> {
        match callee {
            Callee::Def(d, _) if may_override(cx, *d) => None,
            Callee::Def(d, _) => Some(vec![*d]),
            Callee::Indirect(c) => match c.kind {
                E::Closure(d) | E::FnRef(d, _) => Some(vec![d]),
                E::Global(g) => crate::ownership::evidence::global_closure(cx, g).map(|d| vec![d]),
                _ => None,
            },
            // A program's class may override it too.
            Callee::Virtual { .. } if cx.makes_unit() => None,
            Callee::Virtual { slot } => {
                let (class, _) = cx.class_of(args.first()?.ty)?;
                let all = &self.program().virtuals;
                all.get(&(class, *slot)).cloned()
            }
            _ => None,
        }
    }
}

/// [`Stores`] of every function of the program.
pub(super) fn param_stores(cx: &mut Ctx) -> Stores {
    cx.hooked_classes = super::runs_code::hooked_classes(cx);
    let mut stores = Stores {
        of: FxHashMap::default(),
        virtuals: virtuals(cx),
        runs: FxHashMap::default(),
        values: cx.fn_values.iter().map(|v| v.0).collect(),
        passed: FxHashSet::default(),
        generated: super::runs_code::generated_bodies(cx),
        said: FxHashMap::default(),
        ..Stores::default()
    };
    let mut calls: FxHashMap<DefId, Vec<Call>> = FxHashMap::default();
    // What each body tells `runs_code.rs`, found by the same walk.
    let mut runs: Vec<(DefId, Runs)> = vec![];
    // In a check by units, std's code the program has (`lazy_std::walks`): no other std
    // function is called, and one not here may replace anything.
    crate::body::lazy_std::prepare_walk(cx);
    for i in 0..cx.defs.len() {
        if !crate::body::lazy_std::walks(cx, DefId(i as u32)) {
            continue;
        }
        let Some(f) = cx.defs.lend(DefId(i as u32)) else {
            continue;
        };
        let scanned = says(cx, &stores, (DefId(i as u32), &f));
        cx.defs.give(DefId(i as u32), f);
        stores
            .said
            .insert(DefId(i as u32), said(cx, DefId(i as u32), &scanned));
        let (found, r, closures) = scanned;
        runs.push((DefId(i as u32), r));
        (stores.passed).extend(closures.into_iter().filter(|c| !cx.fn_info(*c).escaping));
        if cx.fn_info(DefId(i as u32)).kind == FnKind::Closure {
            stores.values.push(DefId(i as u32));
        }
        if let Some((own, cs)) = found {
            stores.of.insert(DefId(i as u32), own);
            calls.insert(DefId(i as u32), cs);
        }
    }
    // What a function replaces through a call: what the callee replaces below each argument.
    // A function calling one that may replace anything may too. A function is looked at again
    // only when one it calls changed, so a chain of 150,000 calls takes one pass, not one per
    // link.
    let mut callers: FxHashMap<DefId, Vec<DefId>> = FxHashMap::default();
    for (d, cs) in &calls {
        for c in cs {
            for callee in &c.callees {
                callers.entry(*callee).or_default().push(*d);
            }
        }
    }
    let mut work: Vec<DefId> = calls.keys().copied().collect();
    // In one order, however the map came to be: where paths are cut short (`add`), it could show.
    work.sort_unstable();
    let mut queued: FxHashSet<DefId> = work.iter().copied().collect();
    while let Some(d) = work.pop() {
        queued.remove(&d);
        let Some(mut paths) = stores.of.get(&d).cloned() else {
            continue;
        };
        let mut known = true;
        let mut changed = false;
        'calls: for c in &calls[&d] {
            for callee in &c.callees {
                let Some(below) = stores.of.get(callee) else {
                    known = false;
                    break 'calls;
                };
                for at in &c.at {
                    for p in below {
                        let mut whole = at.clone().unwrap_or_default();
                        if at.is_some() {
                            whole.extend(p);
                        }
                        changed |= add(&mut paths, whole);
                    }
                }
            }
        }
        match known {
            true if !changed => continue,
            true => {
                stores.of.insert(d, paths);
            }
            false => {
                stores.of.remove(&d);
            }
        }
        for u in callers.get(&d).into_iter().flatten() {
            if queued.insert(*u) {
                work.push(*u);
            }
        }
    }
    (cx.runs_code, cx.reaches_writes) = super::runs_code::runs_code(cx, &runs, &stores.generated);
    stores.runs = runs.into_iter().collect();
    stores.values.sort_unstable();
    stores.values.dedup();
    for (g, bodies) in &stores.generated {
        let (runs, callees) = (false, bodies.clone());
        stores.runs.insert(*g, Runs { runs, callees });
    }
    stores
}

/// What the body of `d` says by itself: what it replaces and its calls, what it runs, the closures it
/// makes.
pub(super) fn says(
    cx: &mut Ctx,
    stores: &Stores,
    (d, f): (DefId, &FnDef),
) -> (Own, Runs, Vec<DefId>) {
    let (mut found, mut runs, closures) = scan(cx, stores, (d, f));
    // Its body in a program may do more.
    if may_be_another(cx, d) {
        (found, runs.runs) = (None, true);
    }
    (found, runs, closures)
}

/// That, with what else of `d` the answers for the program are made of, as one number.
fn said(cx: &Ctx, d: DefId, (own, runs, closures): &(Own, Runs, Vec<DefId>)) -> u64 {
    let passed = closures.iter().map(|c| (*c, cx.fn_info(*c).escaping));
    let closure = cx.fn_info(d).kind == FnKind::Closure;
    let writes = super::runs_code::writes_borrowed(cx, d);
    let all = (own, runs, passed.collect::<Vec<_>>(), closure, writes);
    rustc_hash::FxBuildHasher.hash_one(&all)
}

/// Does the body of each of `of` say what it said when `stores` was made?
pub(super) fn say_the_same(cx: &mut Ctx, stores: &Stores, of: &[DefId]) -> bool {
    of.iter().all(|&d| {
        let Some(f) = cx.defs.lend(d) else {
            return !stores.said.contains_key(&d);
        };
        let scanned = says(cx, stores, (d, &f));
        cx.defs.give(d, f);
        stores.said.get(&d) == Some(&said(cx, d, &scanned))
    })
}

/// What a body says about running code not known where it is called (`runs_code.rs`): it does
/// itself (`runs`), or through one of `callees` (the functions it calls, constructs, or makes a
/// value of, which what it gives them to may call).
#[derive(Hash)]
pub(super) struct Runs {
    pub runs: bool,
    pub callees: Vec<DefId>,
}

/// A call in a body: the functions it may run, and where its arguments (and a called closure's
/// captures) are below the caller's params (`None`: somewhere unknown).
#[derive(Hash)]
pub(super) struct Call {
    pub callees: Vec<DefId>,
    pub at: Vec<Option<Path>>,
}

/// Add `p` to `paths` unless a path there already covers it (is a prefix of it); keep at most
/// [`MAX_PATHS`] (beyond that, the empty path, which covers everything). True when it changed.
pub(super) fn add(paths: &mut Vec<Path>, mut p: Path) -> bool {
    p.truncate(MAX_LEN);
    if paths.iter().any(|q| p.starts_with(q)) {
        return false;
    }
    paths.retain(|q| !q.starts_with(&p));
    paths.push(p);
    if paths.len() > MAX_PATHS {
        *paths = vec![vec![]];
    }
    true
}

/// For each class and slot, the methods of the class and of its subclasses there.
fn virtuals(cx: &Ctx) -> FxHashMap<(DefId, u32), Vec<DefId>> {
    let mut out: FxHashMap<(DefId, u32), Vec<DefId>> = FxHashMap::default();
    // The classes of the modules the program has (`lazy_std::defs_of`: by units, std's unit holds
    // every module, and reading a definition decodes it).
    for i in crate::body::lazy_std::defs_of(cx, crate::units::kind::ADT) {
        let d = DefId(i as u32);
        let Some(table) = cx.adt(d).and(cx.vtable_of(d)) else {
            continue;
        };
        // `d`'s methods run for a call on `d` and on each class above it.
        let mut cur = Some(d);
        for _ in 0..64 {
            let Some(c) = cur else {
                break;
            };
            let n = cx.vtable_of(c).map_or(0, |t| t.len());
            for (slot, m) in table.iter().enumerate().take(n) {
                let e = out.entry((c, slot as u32)).or_default();
                if !e.contains(m) {
                    e.push(*m);
                }
            }
            cur = (cx.adt(c).and_then(|a| a.base))
                .and_then(|b| cx.class_of(b))
                .map(|(b, _)| b);
        }
    }
    out
}

/// May intrinsic `i` run a method of the program on its argument `a`: a conversion to text, a
/// loose comparison or a print of a value that may be an object (its `toString`, `valueOf` or
/// inspect hook: `console.log(q)`, `util.inspect(q)`), a call of code it is given
/// (`intrinsic_code.rs`), or any operation on an `any` or `unknown` (its getters, methods and
/// conversions)?
pub(super) fn runs_methods(cx: &Ctx, i: Intrinsic, a: &Expr) -> bool {
    if primitive(cx, a.ty) {
        return false;
    }
    use super::intrinsic_code::{runs_program_code, Code};
    runs_program_code(i) != Code::None || matches!(cx.ty.kind(a.ty), TyKind::Dyn(..))
}

/// Can a value of type `t` hold no object (a number, a boolean, a string, ...)?
pub(super) fn primitive(cx: &Ctx, t: crate::hir::TyId) -> bool {
    matches!(
        cx.ty.kind(t),
        TyKind::Int(_)
            | TyKind::Float(_)
            | TyKind::Bool
            | TyKind::Str
            | TyKind::Unit
            | TyKind::Never
            | TyKind::Literal(_)
            | TyKind::Symbol
            | TyKind::Simd(_)
            | TyKind::Ptr(_)
    )
}

/// Is `e` a place (a local, or a part of one)?
fn is_place(e: &Expr) -> bool {
    matches!(
        e.kind,
        E::Local(..)
            | E::Field { .. }
            | E::Index { .. }
            | E::UnwrapSome(..)
            | E::UnwrapVariant { .. }
            | E::Downcast(_)
    )
}

/// Where a place is.
enum Root {
    /// Below a param of the function (or a capture).
    Param(Path),
    /// In a value the function made itself.
    Fresh,
    /// Anywhere: a local that may refer into a param, or not a place.
    Unknown,
}

/// What a body replaces and its calls ([`scan`]); `None` when it may replace anything.
pub(super) type Own = Option<(Vec<Path>, Vec<Call>)>;

/// What `f`'s own body replaces, and its calls; `None` when it may replace anything (it awaits,
/// constructs, or calls a function not known where the call is written). And, from the same
/// walk, what the body tells `runs_code.rs` ([`Runs`]), and the closures it makes.
fn scan(cx: &mut Ctx, stores: &Stores, (of, f): (DefId, &FnDef)) -> (Own, Runs, Vec<DefId>) {
    struct Scan<'a, 'm> {
        cx: &'a mut Ctx<'m>,
        of: DefId,
        stores: &'a Stores,
        params: FxHashSet<LocalId>,
        /// Locals never assigned again, holding a value the function made.
        fresh: FxHashSet<LocalId>,
        locals: &'a [crate::hir::LocalDef],
        /// The nodes already accounted for (an assigned place, the bases of a changed place).
        skip: FxHashSet<*const Expr>,
        paths: Vec<Path>,
        calls: Vec<Call>,
        known: bool,
        /// `runs_code.rs`'s answer, recorded at every node until it is known to run code.
        runs: Runs,
        closures: Vec<DefId>,
    }
    impl Scan<'_, '_> {
        /// `runs_code.rs`'s look at `e`: code run here, or the functions it may run.
        fn note_runs(&mut self, e: &Expr) {
            match &e.kind {
                E::Await(_) => self.runs.runs = true,
                // A closure or function made a value here may be called by what it is given to.
                E::Closure(d) | E::FnRef(d, _) => self.runs.callees.push(*d),
                E::New { def, .. } => {
                    let ctor = self.cx.adt(*def).and_then(|a| a.ctor);
                    self.runs.callees.extend(ctor);
                }
                E::Call {
                    callee: Callee::Intrinsic(i),
                    args,
                } => self.runs.runs = args.iter().any(|a| runs_methods(self.cx, *i, a)),
                E::Call { callee, args } => match self.stores.callees(self.cx, callee, args) {
                    Some(cs) => self.runs.callees.extend(cs),
                    None => self.runs.runs = true,
                },
                _ => {}
            }
        }
        fn root(&self, e: &Expr) -> Root {
            match &e.kind {
                E::Local(l, _) if self.params.contains(l) => Root::Param(vec![]),
                E::Local(l, _) if self.fresh.contains(l) => Root::Fresh,
                E::Field { base, index, .. } => self.below(base, Proj::Field(*index)),
                E::Index { base, .. } => self.below(base, Proj::Index),
                E::UnwrapSome(base, _)
                | E::UnwrapVariant { expr: base, .. }
                | E::Downcast(base)
                | E::Upcast(base) => self.root(base),
                _ => Root::Unknown,
            }
        }

        fn below(&self, base: &Expr, step: Proj) -> Root {
            match self.root(base) {
                Root::Param(mut p) => {
                    p.push(step);
                    Root::Param(p)
                }
                r => r,
            }
        }

        /// The place `e` may be replaced.
        fn replaced(&mut self, e: &Expr) {
            match self.root(e) {
                Root::Param(p) => {
                    add(&mut self.paths, p);
                }
                Root::Fresh => {}
                Root::Unknown => {
                    add(&mut self.paths, vec![]);
                }
            }
            self.skip_bases(e);
        }

        fn skip_bases(&mut self, e: &Expr) {
            let mut p = e;
            loop {
                self.skip.insert(p as *const Expr);
                p = match &p.kind {
                    E::Field { base, .. }
                    | E::Index { base, .. }
                    | E::UnwrapSome(base, _)
                    | E::UnwrapVariant { expr: base, .. }
                    | E::Downcast(base) => base,
                    _ => break,
                };
            }
        }

        /// Where argument `a` is, for a callee that may replace something below it.
        fn at(&mut self, a: &Expr) -> Option<Option<Path>> {
            let t = a.ty;
            if self.cx.is_copy(t) || matches!(self.cx.ty.kind(t), TyKind::Str) {
                return None;
            }
            match self.root(a) {
                Root::Param(p) => Some(Some(p)),
                Root::Fresh => None,
                Root::Unknown => Some(None),
            }
        }
    }
    impl Visit for Scan<'_, '_> {
        fn stmt(&mut self, s: &crate::hir::Stmt) {
            if let S::Let {
                local,
                init: Some(init),
            } = &s.kind
            {
                let made = matches!(
                    init.kind,
                    E::New { .. } | E::AdtLit { .. } | E::ArrayLit(_) | E::Tuple(_) | E::Lit(_)
                );
                let def = &self.locals[local.0 as usize];
                if made && !def.mutable && !def.boxed {
                    self.fresh.insert(*local);
                }
            }
        }

        fn expr(&mut self, e: &Expr) {
            if let E::Closure(d) = e.kind {
                self.closures.push(d);
            }
            if !self.runs.runs {
                self.note_runs(e);
            }
            if !self.known || self.skip.contains(&(e as *const Expr)) {
                return;
            }
            match &e.kind {
                E::Assign { place, .. } | E::CompoundAssign { place, .. } => {
                    let own_local =
                        matches!(place.kind, E::Local(l, _) if !self.params.contains(&l));
                    if own_local || self.cx.is_copy(place.ty) {
                        self.skip_bases(place);
                    } else {
                        self.replaced(place);
                    }
                }
                E::Local(l, UseMode::Move) if !self.params.contains(l) => {}
                E::Local(_, UseMode::BorrowMut | UseMode::Move)
                | E::Field {
                    mode: UseMode::BorrowMut | UseMode::Move,
                    ..
                }
                | E::Index {
                    mode: UseMode::BorrowMut | UseMode::Move,
                    ..
                }
                | E::UnwrapSome(_, UseMode::BorrowMut | UseMode::Move)
                | E::UnwrapVariant {
                    mode: UseMode::BorrowMut | UseMode::Move,
                    ..
                } => self.replaced(e),
                E::Await(_) | E::New { .. } => self.known = false,
                E::Call { callee, args } => {
                    if let Callee::Intrinsic(i) = callee {
                        // An intrinsic changes no object itself; one that changes its argument
                        // takes it `BorrowMut` (above). One that may run a method of the program
                        // on an argument (`${q}` with `q: T`, `String(q)`, `q == r`, any
                        // operation on an `any`) runs code not known here: the function may
                        // replace anything, and its callers treat it as unknown.
                        if args.iter().any(|a| runs_methods(self.cx, *i, a)) {
                            self.known = false;
                        }
                        return;
                    }
                    let Some(callees) = self.stores.callees(self.cx, callee, args) else {
                        self.known = false;
                        return;
                    };
                    let mut at = vec![];
                    for a in args {
                        let mut x = a;
                        while let E::Upcast(y)
                        | E::WrapSome(y)
                        | E::ToDyn { expr: y, .. }
                        | E::Cast(y) = &x.kind
                        {
                            x = y;
                        }
                        // The callee takes over a moved argument, and may drop it. What it
                        // changes in one it borrows is what it replaces below its param.
                        let moved = matches!(
                            x.kind,
                            E::Local(_, UseMode::Move)
                                | E::Field {
                                    mode: UseMode::Move,
                                    ..
                                }
                                | E::Index {
                                    mode: UseMode::Move,
                                    ..
                                }
                                | E::UnwrapSome(_, UseMode::Move)
                                | E::UnwrapVariant {
                                    mode: UseMode::Move,
                                    ..
                                }
                        );
                        let own = matches!(x.kind, E::Local(l, _) if !self.params.contains(&l));
                        match moved && !own {
                            true => self.replaced(x),
                            false => {
                                if is_place(x) {
                                    self.skip_bases(x);
                                }
                                at.extend(self.at(x));
                            }
                        }
                    }
                    // A called closure replaces below what it captured too.
                    // (Its own are its params, which the arguments stand for.)
                    for c in callees.iter().filter(|c| **c != self.of) {
                        let caps: Vec<LocalId> = match &self.cx.defs[c.0 as usize] {
                            Some(Def::Fn(g)) => g.captures.iter().map(|k| k.outer).collect(),
                            _ => vec![],
                        };
                        for o in caps {
                            match () {
                                _ if self.params.contains(&o) => at.push(Some(vec![])),
                                _ if self.fresh.contains(&o) => {}
                                _ => at.push(None),
                            }
                        }
                    }
                    self.calls.push(Call { callees, at });
                }
                _ => {}
            }
        }
    }
    let mut s = Scan {
        cx,
        of,
        stores,
        params: f.params.iter().map(|p| p.local).collect(),
        fresh: FxHashSet::default(),
        locals: &f.body.locals,
        skip: FxHashSet::default(),
        paths: vec![],
        calls: vec![],
        known: true,
        runs: Runs {
            runs: false,
            callees: vec![],
        },
        closures: vec![],
    };
    visit_ref::block(&f.body.block, &mut s);
    // Before it copies its captures a collection of the cycle collector may run any dispose, as at a
    // `new` (velt_vir `cycle_safepoint_copying`).
    let known = s.known && !crate::transfer_starts::copies_captures(f);
    let own = known.then_some((s.paths, s.calls));
    (own, s.runs, s.closures)
}
