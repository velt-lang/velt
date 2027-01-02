//! The [`Facts`] of every body and initializer for `check_locked_access` (module_state.rs), and a
//! finished unit's ([`StateFacts`], `crate::units`): its bodies never change, so a later unit's
//! check takes their facts in place of reading them again. What a call through a slot may run
//! depends on the classes of the whole program (a later unit's overrides and implementations
//! too), so a body's facts keep its edges as written ([`Edge`]) and each check resolves them
//! ([`expand`]).

use rustc_hash::{FxHashMap, FxHashSet};

use super::any_uses::{note_any_uses, AnyUses, GivenFns, SeenAs};
use super::finer::Finer;
use super::locked_props;
use crate::ctx::{Ctx, DefTable};
use crate::defs::DefInfo;
use crate::hir::{self, DefId, ExprKind as E, PassMode, TyId, TyKind, UseMode};
use crate::ownership::locked::hidden::Hidden;
use crate::units::Stage;

/// What one body does with module state: its own first use, and the code it may run (calls,
/// closures it makes, functions it takes as values, the methods a dynamic call may pick, the
/// initializers a `new` or a constant read evaluates); and the types of the values it handles,
/// whose class hooks it may run without a call (`replaced_holders::implicit`).
#[derive(Clone)]
pub(super) struct Facts {
    pub(super) direct: Option<String>,
    pub(super) vars: Vec<DefId>, // every module state variable it uses (`script_locals`)
    pub(super) made: Vec<DefId>, // the closures and functions it makes as values (same)
    pub(super) values: bool,     // it calls a function value whose body is not known (same)
    pub(super) edges: Vec<DefId>,
    pub(super) tys: FxHashSet<TyId>,
    /// Those of them whose value may end here, which runs its dispose: a local's, a result's, one
    /// moved or replaced, and those a closure made here captured, which end with it. Not one only read
    /// where it is: whoever holds it does after this body too (a captured variable, a borrowed param
    /// and their parts).
    pub(super) ends: FxHashSet<TyId>,
    /// The types of the values it gives to an intrinsic, the standard library or a call through
    /// a slot, which may list, print or read what they hold (locked_props.rs `Views`).
    pub(super) given: FxHashSet<TyId>,
    /// It resumes a generator: any generator body may run.
    pub(super) resumes: bool,
    /// It may reach a function's properties by itself (locked_props.rs).
    pub(super) props: bool,
    /// The interface slots it calls through: their implementations are its edges only when module state
    /// is checked; the walk for properties goes through each slot once (locked_props.rs).
    pub(super) slots: Vec<(DefId, u32)>,
    /// Its edges as written, in the order written, until [`expand`] makes them `edges`.
    pub(super) written: Vec<Edge>,
}

/// An edge of a body as written: a definition it runs, or the methods a call through a slot may
/// run.
#[derive(Clone, Copy)]
pub(super) enum Edge {
    Def(DefId),
    /// A virtual call through slot `.1` of class `.0`.
    Virtual(DefId, u32),
    /// A call through slot `.1` of interface `.0` ([`Facts::slots`]).
    Iface(DefId, u32),
}

/// A finished unit's facts (`units::Summaries`): its bodies' and initializers' facts with their
/// edges as written, by definition, each decoded when a check reads it (a program has a small
/// part of std), the callbacks of its `with` calls, those of bodies and those of
/// initializers. And of its packages, what the program's check asks again: their `with` calls (what
/// one runs may be the program's: `String(x)` of an object whose `toString` uses module state), what
/// their bodies do with an `any`, and the functions they store in fields.
#[derive(Clone, Default)]
pub(crate) struct StateFacts {
    facts: DefTable<Option<Facts>>,
    fn_callbacks: Vec<DefId>,
    init_callbacks: Vec<DefId>,
    withs: Vec<With>,
    uses: Vec<(DefId, AnyUses)>,
    given: GivenFns,
}

/// A `with` call outside the standard library: the callback, where, the method.
pub(super) type With = (hir::Expr, velt_common::Span, Method);

/// The method that takes a lock.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Method {
    With,
    Read,
    Write,
}

impl std::fmt::Display for Method {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(match self {
            Method::With => "with",
            Method::Read => "read",
            Method::Write => "write",
        })
    }
}

impl StateFacts {
    /// Those of the definitions the program has of the unit (`lazy_std::walked`), told before.
    fn of_program<'a>(cx: &'a Ctx) -> impl Iterator<Item = (DefId, Facts)> + 'a {
        let all = &cx.unit_sums.state_facts.facts;
        (crate::body::lazy_std::walked(cx, all.len()).into_iter())
            .filter_map(|i| Some((DefId(i as u32), all.get(i)?.clone()?)))
    }

    /// The callbacks of the program's part of the unit: those of bodies, those of initializers.
    fn callbacks(cx: &Ctx) -> (Vec<DefId>, Vec<DefId>) {
        let has = |of: &[DefId]| {
            (of.iter().copied())
                .filter(|&d| crate::body::lazy_std::walks(cx, d))
                .collect()
        };
        let all = &cx.unit_sums.state_facts;
        (has(&all.fn_callbacks), has(&all.init_callbacks))
    }
}

/// The facts of every body and initializer, with the edges resolved.
pub(super) struct Scanned {
    pub(super) facts: FxHashMap<DefId, Facts>,
    /// The `with` calls outside the standard library: callback, where, the method.
    pub(super) withs: Vec<With>,
    /// The callbacks of every `with`, `read` and `write` (locked_props.rs).
    pub(super) callbacks: Vec<DefId>,
    pub(super) proxies: locked_props::Proxies,
    pub(super) seen_as: SeenAs,
}

type Found = (Scanned, locked_props::Dispatch);

/// The facts of the bodies and initializers: a finished unit's from its summary, the unit's own
/// read here. std's stage keeps its facts for the app's. `None` when there is nothing to check: no
/// callback and no function C calls.
pub(super) fn scan(cx: &mut Ctx) -> Option<Found> {
    scan_of(cx, false, None)
}

/// [`scan`] of a check that asks for the facts themselves.
pub(super) fn scan_all(cx: &mut Ctx) -> Scanned {
    (scan_of(cx, true, None).expect("ICE: facts asked for were left out")).0
}

/// [`scan`]; `every`: also when there is nothing to check; `finer`: by what it knows too.
pub(super) fn scan_of(cx: &mut Ctx, every: bool, finer: Option<&Finer>) -> Option<Found> {
    let app = cx.units_stage == Stage::App;
    let mut facts: FxHashMap<DefId, Facts> = FxHashMap::default();
    let (mut callbacks, mut init_callbacks) = match app {
        true => StateFacts::callbacks(cx),
        false => Default::default(),
    };
    let (mut withs, mut of_packages, mut given) = match app {
        true => {
            let kept = &cx.unit_sums.state_facts;
            (kept.withs.clone(), kept.uses.clone(), kept.given.clone())
        }
        false => Default::default(),
    };
    let fns: Vec<DefId> = cx.unit_fns();
    super::count_work(fns.len());
    let mut proxies = locked_props::Proxies::default();
    let hidden = Hidden::default();
    // What the program's bodies do with an `any`, and what one may run of an object.
    let mut uses: Vec<(DefId, AnyUses)> = vec![];
    for (d, mut u) in of_packages.drain(..) {
        u.name_again(cx, &hidden);
        uses.push((d, u));
    }
    let of_std = cx.makes_unit();
    for &d in &fns {
        let std = cx.modules[cx.fn_info(d).module].is_std;
        let Some(f) = cx.defs.lend(d) else {
            continue;
        };
        let mut v = FactsOf::new(cx, std, &hidden);
        if !std {
            v.facts.tys.extend(f.body.locals.iter().map(|l| l.ty));
            let held = held_outside(&f);
            let own = (f.body.locals.iter().enumerate())
                .filter(|(i, _)| !held.contains(&hir::LocalId(*i as u32)));
            v.facts.ends.extend(own.map(|(_, l)| l.ty));
        }
        crate::visit_ref::block(&f.body.block, &mut v);
        if !std {
            if of_std {
                of_packages.push((d, v.uses.clone()));
            }
            uses.push((d, v.uses));
            given.add(v.given);
        }
        let (fd, ws) = (v.facts, v.withs);
        callbacks.extend(v.callbacks);
        proxies.add(v.proxies);
        cx.defs.give(d, f);
        if !std {
            withs.extend(ws);
        }
        facts.insert(d, fd);
    }
    // Initializers evaluated where they are used (a constant's at each read, an object type's
    // field initializers at each `new` or literal): each a node of its own, under the
    // constant's or the type's `DefId`.
    let from = if app { cx.unit_base as usize } else { 0 };
    for i in from..cx.info.len() {
        if let DefInfo::Adt(a) = &cx.info[i] {
            if !cx.modules[a.module].is_std {
                for f in &a.fields {
                    let init = f.default.iter();
                    init.for_each(|x| given.note(cx, &f.name, x));
                }
            }
        }
        let (module, inits): (usize, Vec<hir::Expr>) = match &cx.info[i] {
            DefInfo::Global(g) if !g.stored => (g.module, g.init.iter().cloned().collect()),
            DefInfo::Adt(a) => (
                a.module,
                a.fields
                    .iter()
                    .filter_map(|f| f.default.clone())
                    .chain(a.redefined.iter().filter_map(|r| r.init.clone()))
                    .collect(),
            ),
            _ => continue,
        };
        if inits.is_empty() {
            continue;
        }
        let std = cx.modules.get(module).is_some_and(|m| m.is_std);
        let mut v = FactsOf::new(cx, std, &hidden);
        for x in &inits {
            crate::visit_ref::expr(x, &mut v);
        }
        if !std {
            let d = DefId(i as u32);
            if of_std {
                of_packages.push((d, v.uses.clone()));
            }
            uses.push((d, v.uses));
            given.add(v.given);
        }
        let (fd, ws) = (v.facts, v.withs);
        init_callbacks.extend(v.callbacks);
        proxies.add(v.proxies);
        if !std {
            withs.extend(ws);
        }
        facts.insert(DefId(i as u32), fd);
    }
    let nothing = withs.is_empty() && callbacks.is_empty() && init_callbacks.is_empty();
    debug_assert!(nothing || cx.locks_held || app, "ICE: a lock held unsaid");
    if nothing && !every && !super::c_calls(cx) && !of_std {
        return None;
    }
    if app {
        // The unit's: one of its functions checked again for the program has its facts already.
        StateFacts::of_program(cx).for_each(|(d, f)| _ = facts.entry(d).or_insert(f));
    }
    // Before what an `any` may run is noted: the program's check notes it again, by its own classes.
    if of_std {
        let by_def = (0..cx.info.len()).map(|i| facts.get(&DefId(i as u32)).cloned());
        cx.unit_sums.state_facts = StateFacts {
            facts: by_def.collect::<Vec<_>>().into(),
            fn_callbacks: callbacks.clone(),
            init_callbacks: init_callbacks.clone(),
            withs: withs.clone(),
            uses: of_packages,
            given: given.clone(),
        };
    }
    let seen_as = note_any_uses(cx, (&hidden, finer), (uses, given), &mut facts);
    callbacks.extend(init_callbacks);
    let state = super::has_state(cx);
    let dispatch = locked_props::Dispatch::new(cx);
    for f in facts.values_mut() {
        expand(cx, &dispatch, state, f);
    }
    let scanned = Scanned {
        facts,
        withs,
        callbacks,
        proxies,
        seen_as,
    };
    Some((scanned, dispatch))
}

/// Make `f`'s written edges its edges, with the methods each call through a slot may run (an
/// interface's when the program has module `state`).
fn expand(cx: &Ctx, dispatch: &locked_props::Dispatch, state: bool, f: &mut Facts) {
    for e in std::mem::take(&mut f.written) {
        match e {
            Edge::Def(d) => f.edges.push(d),
            Edge::Virtual(class, slot) => f.edges.extend(dispatch.virtual_methods(class, slot)),
            Edge::Iface(iface, slot) if state => {
                f.edges.extend(dispatch.iface_methods(cx, iface, slot))
            }
            Edge::Iface(..) => {}
        }
    }
}

/// The variables of `f` whose value whoever calls or made it holds until it returns: what it captured,
/// and the parameters it borrows.
fn held_outside(f: &hir::FnDef) -> FxHashSet<hir::LocalId> {
    let borrowed = f.params[f.captures.len()..].iter();
    (f.captures.iter().map(|c| c.inner))
        .chain(
            borrowed
                .filter(|p| p.mode != PassMode::Owned)
                .map(|p| p.local),
        )
        .collect()
}

/// May code that is only lent a value of type `t` end something the value holds: is one of std's
/// classes in it, `Map` and `Set` aside, or something whose class isn't known?
fn changes_behind_a_borrow(cx: &Ctx, t: TyId, seen: &mut FxHashSet<TyId>) -> bool {
    if !seen.insert(t) {
        return false;
    }
    if cx.dynamic(t).is_some() {
        return true;
    }
    let mut any_of = |ts: &[TyId]| ts.iter().any(|&t| changes_behind_a_borrow(cx, t, seen));
    match cx.ty.kind(t) {
        TyKind::Dyn(..) | TyKind::Param(_) => true,
        TyKind::Array(x) | TyKind::Option(x, _) | TyKind::Shared(x) => any_of(&[*x]),
        TyKind::Map(k, v) | TyKind::Promise(k, v) | TyKind::Result(k, v) => any_of(&[*k, *v]),
        TyKind::Tuple(xs) => any_of(xs),
        TyKind::Adt(d, args) => {
            let held = match &cx.info[d.0 as usize] {
                DefInfo::Adt(a) if cx.modules[a.module].is_std => {
                    !["Map", "Set"].iter().any(|n| cx.prelude_adt(n) == Some(*d))
                }
                DefInfo::Adt(a) => a.fields.iter().any(|f| any_of(&[f.ty])),
                DefInfo::Enum(e) => {
                    let of = e.variants.iter().flat_map(|v| &v.payload);
                    of.copied().any(|t| any_of(&[t]))
                }
                _ => true,
            };
            held || any_of(args)
        }
        _ => false,
    }
}

/// Is a value of type `t` a number, a text or the like?
fn holds_nothing(cx: &Ctx, t: TyId) -> bool {
    use TyKind::{Bool, Float, Int, Literal, Str, Symbol, Unit};
    matches!(
        cx.ty.kind(t),
        Int(_) | Float(_) | Bool | Str | Unit | Literal(_) | Symbol
    )
}

/// Is `e` a place that is read where it is, whose value stays there? (A copy of anything but a number
/// or the like is another reference, which ends here.)
fn only_read(cx: &Ctx, e: &hir::Expr) -> bool {
    match &e.kind {
        E::Local(_, m)
        | E::Field { mode: m, .. }
        | E::Index { mode: m, .. }
        | E::UnwrapSome(_, m)
        | E::UnwrapVariant { mode: m, .. } => {
            *m == UseMode::Borrow || *m == UseMode::Copy && holds_nothing(cx, e.ty)
        }
        E::Downcast(x) | E::Upcast(x) => only_read(cx, x),
        _ => false,
    }
}

/// Is `e` a closure or a named function written in place (an optional parameter's `Some`, or
/// either branch of a conditional): a function value whose body the visit sees?
fn written_fn(e: &hir::Expr) -> bool {
    match &e.kind {
        E::Closure(_) | E::FnRef(..) => true,
        E::WrapSome(x) | E::Upcast(x) => written_fn(x),
        E::If { then, els, .. } => written_fn(then) && written_fn(els),
        E::Block(b) if b.stmts.is_empty() => b.value.as_deref().is_some_and(written_fn),
        _ => false,
    }
}

/// Collects a body's [`Facts`] and the callbacks of its `with` calls.
pub(super) struct FactsOf<'a, 'm> {
    cx: &'a Ctx<'m>,
    std: bool,
    hidden: &'a Hidden,
    /// What it does with an `any`.
    pub(super) uses: AnyUses,
    /// The functions it stores in fields.
    pub(super) given: GivenFns,
    pub(super) facts: Facts,
    pub(super) withs: Vec<With>,
    /// The callbacks of every `with`, `read` and `write` written as a closure or a named
    /// function, also the standard library's (locked_props.rs).
    pub(super) callbacks: Vec<DefId>,
    pub(super) proxies: locked_props::Proxies,
}

impl<'a, 'm> FactsOf<'a, 'm> {
    pub(super) fn new(cx: &'a Ctx<'m>, std: bool, hidden: &'a Hidden) -> Self {
        FactsOf {
            cx,
            std,
            hidden,
            uses: AnyUses::default(),
            given: GivenFns::default(),
            facts: Facts {
                direct: None,
                vars: vec![],
                made: vec![],
                values: false,
                edges: vec![],
                tys: FxHashSet::default(),
                ends: FxHashSet::default(),
                given: FxHashSet::default(),
                resumes: false,
                props: false,
                slots: vec![],
                written: vec![],
            },
            withs: vec![],
            callbacks: vec![],
            proxies: Default::default(),
        }
    }

    fn unknown(&mut self, what: &str) {
        // The standard library only calls the function values it is given: those are made, or
        // taken as values, by the code that passes them, where they count (`passed`).
        if !self.std {
            self.facts.props = true;
            self.facts.values = true;
            if self.facts.direct.is_none() {
                self.facts.direct = Some(what.into());
            }
        }
    }

    /// Arguments of a call into the standard library or an intrinsic: one that is or holds an
    /// `any` may have its members read, written or listed there (locked_props.rs).
    fn dynamic_args(&mut self, args: &[hir::Expr]) {
        if !self.facts.props {
            let cx = self.cx;
            self.facts.props = args.iter().any(|a| locked_props::holds_dynamic(cx, a.ty));
        }
        if !self.std && !self.facts.props {
            self.facts.given.extend(args.iter().map(|a| a.ty));
        }
    }

    /// The arguments of a call into code this analysis does not follow (the standard library,
    /// an intrinsic, or a method a dynamic call picks, which may be std's): a function value it
    /// is handed may run, and only a closure or a named function written there is known.
    fn passed(&mut self, args: &[hir::Expr]) {
        for a in args {
            if !written_fn(a) {
                self.fn_values_in(a.ty, 0);
            }
        }
    }

    /// The function values a value of type `t` holds by itself (not behind an object): a
    /// closure's type names its body, any other is not known.
    fn fn_values_in(&mut self, t: TyId, depth: u32) {
        if depth > 8 {
            return;
        }
        match self.cx.ty.kind(t) {
            TyKind::Closure(c) => self.facts.written.push(Edge::Def(*c)),
            TyKind::FnPtr { .. } => self.unknown(
                "passes a function value whose body is not known here to code that may call it",
            ),
            TyKind::Option(x, _) | TyKind::Array(x) | TyKind::Shared(x) => {
                self.fn_values_in(*x, depth + 1)
            }
            TyKind::Tuple(xs) => {
                for &x in xs {
                    self.fn_values_in(x, depth + 1);
                }
            }
            _ => {}
        }
    }

    /// Is `d` (a function or an object type) the standard library's?
    fn is_std_def(&self, d: DefId) -> bool {
        let module = match self.cx.info.get(d.0 as usize) {
            Some(DefInfo::Fn(f)) => f.module,
            Some(DefInfo::Adt(a)) => a.module,
            _ => return true,
        };
        self.cx.modules.get(module).is_none_or(|m| m.is_std)
    }

    /// Is the body `callee` runs one of the program's, which this check reads?
    fn is_read(&self, callee: &hir::Callee) -> bool {
        matches!(callee, hir::Callee::Def(d, _) if !self.is_std_def(*d))
    }

    /// Notes what may end in a call of code that isn't read here, though it only borrows `args`: what an
    /// object of std's holds, which may change itself behind a borrow (`ConcurrentMap.delete`), and what
    /// one of a class not known here does. An array, a `Map` or a `Set` takes what changes it as such.
    fn unread(&mut self, args: &[hir::Expr]) {
        for t in args.iter().map(|a| a.ty) {
            if self.facts.ends.contains(&t) {
                continue;
            }
            let mut known = self.hidden.changes_lent.borrow_mut();
            // By the type asked about alone: of those met on the way, one that leads back to another isn't
            // settled.
            let ends = *(known.entry(t))
                .or_insert_with(|| changes_behind_a_borrow(self.cx, t, &mut FxHashSet::default()));
            if ends {
                self.facts.ends.insert(t);
            }
        }
    }

    /// The methods a call through slot `slot` of interface `iface` may run.
    fn iface_methods(&mut self, iface: DefId, slot: u32) {
        self.facts.slots.push((iface, slot));
        self.facts.written.push(Edge::Iface(iface, slot));
    }

    /// The methods a virtual call through slot `slot` of class `class` may run (also subclasses').
    fn virtual_methods(&mut self, class: DefId, slot: u32) {
        self.facts.written.push(Edge::Virtual(class, slot));
    }
}

impl crate::visit_ref::Visit for FactsOf<'_, '_> {
    fn expr(&mut self, e: &hir::Expr) {
        if !self.std {
            self.facts.tys.insert(e.ty);
            if !only_read(self.cx, e) {
                self.facts.ends.insert(e.ty);
            }
            match &e.kind {
                E::Assign { place, .. } | E::CompoundAssign { place, .. } => {
                    self.facts.ends.insert(place.ty);
                }
                E::Call { callee, args } if !self.is_read(callee) => self.unread(args),
                E::New { def, args, .. } if self.is_std_def(*def) => self.unread(args),
                E::Closure(c) => {
                    if let Some(Some(hir::Def::Fn(c))) = self.cx.defs.get(c.0 as usize) {
                        let kept = c.captures.iter().filter(|k| k.mode == PassMode::Owned);
                        let locals = &c.body.locals;
                        let tys = kept.map(|k| locals[k.inner.0 as usize].ty);
                        self.facts.ends.extend(tys);
                    }
                }
                _ => {}
            }
            self.proxies.note(e);
            self.uses.note(self.cx, self.hidden, e);
            self.given.note_in(self.cx, e);
        }
        match &e.kind {
            E::Global(d) => match self.cx.global(*d) {
                Some(g) if g.stored => {
                    if self.facts.direct.is_none() {
                        self.facts.direct = Some(format!("uses `{}`", g.name));
                    }
                    self.facts.vars.push(*d);
                }
                // A constant's initializer runs at each read.
                Some(g)
                    if g.init
                        .as_ref()
                        .is_some_and(|x| !matches!(x.kind, E::Lit(_))) =>
                {
                    self.facts.written.push(Edge::Def(*d))
                }
                _ => {}
            },
            E::Closure(c) | E::FnRef(c, _) => {
                self.facts.written.push(Edge::Def(*c));
                self.facts.made.push(*c);
            }
            E::New { def, args, .. } => {
                let ctor = self.cx.adt(*def).and_then(|a| a.ctor);
                self.facts.written.extend(ctor.map(Edge::Def));
                // Its field initializers.
                self.facts.written.push(Edge::Def(*def));
                if ctor.is_none_or(|c| self.is_std_def(c)) {
                    self.passed(args);
                    if !ctor.is_some_and(|c| locked_props::has_body(self.cx, c)) {
                        self.dynamic_args(args);
                    }
                }
            }
            E::AdtLit { def, .. } => self.facts.written.push(Edge::Def(*def)),
            E::Call { callee, args } => match callee {
                hir::Callee::Def(f, _) => {
                    self.facts.written.push(Edge::Def(*f));
                    if self.is_std_def(*f) {
                        self.passed(args);
                        // A body the walk follows decides by itself (its edge); a runtime
                        // extern may list or print what it gets.
                        if !locked_props::has_body(self.cx, *f) {
                            self.dynamic_args(args);
                        } else if !self.std {
                            // A generic one (`JSON.stringify`) is walked once for every type:
                            // what it lists is told by the arguments. A method's receiver isn't
                            // one: `m.get(k)` reads nothing of the values.
                            let own = matches!(self.cx.info.get(f.0 as usize),
                                Some(DefInfo::Fn(i)) if i.this.is_some());
                            let given = args.iter().skip(own as usize).map(|a| a.ty);
                            self.facts.given.extend(given);
                        }
                    }
                }
                hir::Callee::Indirect(_) => self.unknown("calls a function value"),
                hir::Callee::Virtual { slot } => {
                    self.passed(args);
                    self.dynamic_args(args);
                    match args.first().and_then(|a| self.cx.class_of(a.ty)) {
                        Some((c, _)) => self.virtual_methods(c, *slot),
                        None => self.unknown("calls a function value"),
                    }
                }
                hir::Callee::Dyn { slot, .. } => {
                    self.passed(args);
                    self.dynamic_args(args);
                    let recv = args.first().map(|a| self.cx.ty.kind(a.ty).clone());
                    match recv {
                        Some(TyKind::Dyn(i, _)) => self.iface_methods(i, *slot),
                        _ => self.unknown("calls a function value"),
                    }
                }
                hir::Callee::ParamMethod { iface, slot, .. } => {
                    self.passed(args);
                    self.dynamic_args(args);
                    self.iface_methods(*iface, *slot)
                }
                hir::Callee::Intrinsic(
                    i @ (hir::Intrinsic::MutexWith | hir::Intrinsic::LockRead),
                ) => {
                    if let [m, cb] = args.as_slice() {
                        self.passed(std::slice::from_ref(m));
                        let method = match (i, self.cx.is_rwlock(m.ty)) {
                            (hir::Intrinsic::LockRead, _) => Method::Read,
                            (_, true) => Method::Write,
                            _ => Method::With,
                        };
                        self.withs.push((cb.clone(), cb.span, method));
                        match &cb.kind {
                            E::Closure(c) | E::FnRef(c, _) => self.callbacks.push(*c),
                            // Lowering takes the module lock for it: the code around it may
                            // not hold a `Mutex` then (locked_props.rs).
                            _ => {
                                self.facts.props = true;
                            }
                        }
                    }
                }
                hir::Callee::Intrinsic(i) => {
                    self.facts.resumes |= crate::replaced_holders::implicit::resumes(*i);
                    self.passed(args);
                    self.dynamic_args(args);
                }
            },
            _ => {}
        }
    }
}

impl Facts {
    /// It calls a function value whose body is not known.
    pub(super) fn call_unknown(&mut self) {
        (self.props, self.values) = (true, true);
        if self.direct.is_none() {
            self.direct = Some("calls a function value".into());
        }
    }

    pub(super) fn runs(&mut self, fns: impl IntoIterator<Item = DefId>) {
        self.written.extend(fns.into_iter().map(Edge::Def));
    }

    /// The facts of the reach graph's one node for "a generator body" (`check_locked_access`,
    /// #4046): a body that resumes a generator has an edge to it, and it has one to every
    /// generator, so the graph's edges stay linear in the number of generators.
    pub(super) fn any_generator(generators: Vec<DefId>) -> Facts {
        Facts {
            direct: None,
            vars: vec![],
            made: vec![],
            values: false,
            edges: generators,
            tys: FxHashSet::default(),
            ends: FxHashSet::default(),
            given: FxHashSet::default(),
            resumes: false,
            props: false,
            slots: vec![],
            written: vec![],
        }
    }
}

// The encoding of a finished unit (`units::codec`): every field and variant, so a new one fails
// to build.
crate::units::codec::structs! {
    StateFacts {
        facts, fn_callbacks, init_callbacks, withs, uses, given,
    }
    Facts {
        direct, vars, made, values, edges, tys, ends, given, resumes, props, slots, written,
    }
}
crate::units::codec::enums! {
    Method { 0 => With, 1 => Read, 2 => Write }
    @fielded Edge {
        0 => Def(f0),
        1 => Virtual(f0, f1),
        2 => Iface(f0, f1),
    }
}

/// `Edge` is listed `@fielded`: it ends from zeros, so damaged input ends in it.
#[cfg(test)]
#[test]
fn an_edge_ends_on_damaged_input() {
    assert!(crate::units::codec::ends_from_zeros::<Edge>());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::defs::AdtInfo;
    use crate::hir::{AdtKind, ImplDef};

    fn class(name: &str, base: Option<TyId>, vtable: Vec<DefId>) -> DefInfo<'static> {
        DefInfo::Adt(Box::new(AdtInfo {
            name: name.into(),
            qual_name: name.into(),
            kind: AdtKind::Class,
            module: 0,
            span: velt_common::Span::new(velt_common::FileId(0), 0, 0),
            generics: Default::default(),
            fields: vec![],
            own_fields_start: 0,
            redefined: vec![],
            base,
            methods: Default::default(),
            ctor: None,
            own_ctor: None,
            vtable,
            vslots: Default::default(),
            implements: vec![],
            has_dispose: false,
            statics: Default::default(),
            c_struct: false,
            c_type: false,
            decl: Default::default(),
        }))
    }

    /// A finished unit's body keeps a call through a slot as written; a later check resolves it
    /// against the whole program's classes: a class `B` that overrides `A`'s slot and an
    /// implementation of the interface, both unknown when the body was read, are its edges, in
    /// the order written. An interface's implementations count only when module state is
    /// checked (`Facts::slots`).
    #[test]
    fn a_kept_call_through_a_slot_reaches_a_later_units_override_and_implementation() {
        let (a, b, iface) = (DefId(0), DefId(1), DefId(2));
        let (callee, a_m, b_m, impl_m) = (DefId(10), DefId(11), DefId(12), DefId(13));
        let mut cx = Ctx::new(&[], 0);
        let a_ty = cx.ty.intern(TyKind::Adt(a, vec![]));
        cx.info.push(class("A", None, vec![a_m]));
        cx.info.push(class("B", Some(a_ty), vec![b_m]));
        cx.impls.push(ImplDef {
            ty: a_ty,
            generics: 0,
            iface,
            iface_args: vec![],
            methods: vec![impl_m],
        });
        let written = vec![
            Edge::Def(callee),
            Edge::Virtual(a, 0),
            Edge::Iface(iface, 0),
        ];
        let mut f = FactsOf::new(&cx, true, &Hidden::default()).facts;
        f.written = written.clone();
        let dispatch = locked_props::Dispatch::new(&cx);
        assert_eq!(dispatch.virtual_methods(b, 0), vec![b_m]);
        expand(&cx, &dispatch, false, &mut f);
        assert_eq!(f.edges, vec![callee, a_m, b_m]);
        assert!(f.written.is_empty());

        let mut f = FactsOf::new(&cx, true, &Hidden::default()).facts;
        f.written = written;
        expand(&cx, &dispatch, true, &mut f);
        assert_eq!(f.edges, vec![callee, a_m, b_m, impl_m]);
    }
}
