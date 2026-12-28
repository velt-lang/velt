//! Making the table: what a check of all of std found of its functions ([`super`]'s rules).

use std::sync::Mutex;

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::Span;

use super::file::{
    Record, CLOSED, CLOSED_BEYOND, KEEPS_THIS, NEW, PLAIN, SKIPS, SKIPS_BEYOND, SLOT,
};
use super::given::Given;
use super::{modes_text, tag, Made};
use crate::ctx::Ctx;
use crate::defs::{DeclaredThrows, DefInfo, FnKind, ThrowSrc};
use crate::hir::{
    self, AdtKind, Callee, Def, DefId, Expr, ExprKind as E, Intrinsic, Stmt, StmtKind, TyId, TyKind,
};
use crate::visit_ref::{self, Visit};

/// The module that lists the prelude's, those every program loads (std/prelude/index.velt).
pub(super) const PRELUDE: &str = "std/prelude";

/// What the last check asked for it found (`CheckOptions::make_std_known`). One such check at a
/// time per process (the driver's).
static MADE: Mutex<Option<Made>> = Mutex::new(None);

/// What the check with `CheckOptions::make_std_known` that just ran found of std's functions.
pub fn take_made() -> Option<Made> {
    MADE.lock().unwrap_or_else(|e| e.into_inner()).take()
}

/// What a function's check shows of it.
#[derive(Clone, Default)]
struct Seen {
    /// The functions it runs: those it calls and its closures.
    runs: Vec<DefId>,
    /// The classes whose methods it calls.
    classes: Vec<DefId>,
    /// Code of the program can be in what it runs.
    open: bool,
    /// Its body matters to a program whatever it throws: something it is given holds code, or it
    /// may use module state, which a callback under a lock can't (`module_state`).
    looks: bool,
    /// The same, in what it calls too: it starts a task, calls through an `any`, or calls a
    /// function whose code is generated for the types it is called with, which only its body says
    /// (`Response.json<T>` calls `JSON.parse<T>`, that the generated `parseJsonTop<T>`).
    starts: bool,
    /// The same: something in it is an `any`, a record or an object of an object type. What such an
    /// object does is the program's to say: with a trap, an accessor, a missing prototype or a
    /// property it defines. Or it is a generator: with `throw()` in the program, a `yield` may
    /// throw (`body::generators`).
    wide: bool,
    /// The modules of what it runs, and of what that runs.
    ran: Modules,
    /// The function values it is given, and gives.
    given: Given,
}

impl Seen {
    /// Is which code runs in it a program's to say, or its caller's?
    fn guessed(&self) -> bool {
        self.open || self.given.calls()
    }
}

/// A set of modules, a bit each.
#[derive(Clone, Default)]
struct Modules(Vec<u64>);

impl Modules {
    fn insert(&mut self, m: usize) {
        if self.0.len() <= m / 64 {
            self.0.resize(m / 64 + 1, 0);
        }
        self.0[m / 64] |= 1 << (m % 64);
    }

    fn has(&self, m: usize) -> bool {
        self.0.get(m / 64).is_some_and(|w| w >> (m % 64) & 1 != 0)
    }

    /// Adds `o`; whether that brought a new one.
    fn add(&mut self, o: &Modules) -> bool {
        if self.0.len() < o.0.len() {
            self.0.resize(o.0.len(), 0);
        }
        let mut grew = false;
        for (w, o) in self.0.iter_mut().zip(&o.0) {
            grew |= o & !*w != 0;
            *w |= o;
        }
        grew
    }

    fn iter(&self) -> impl Iterator<Item = usize> + '_ {
        (0..self.0.len() * 64).filter(|&m| self.has(m))
    }
}

/// Keeps what the check of all of std `cx` found of the functions `fns`, once their errors are
/// inferred: the last round's stands.
pub(crate) fn make(cx: &mut Ctx, fns: &[DefId]) {
    let (made, _) = found(cx, fns);
    *MADE.lock().unwrap_or_else(|e| e.into_inner()) = Some(made);
}

/// [`make`] for std's unit, which keeps it (`units::Summaries::known`).
pub(crate) fn make_unit(cx: &mut Ctx, fns: &[DefId]) {
    if crate::units::over() {
        let of_std = std::mem::take(&mut cx.unit_sums.known);
        cx.unit_sums.known = of_std.with_packages(cx);
        return;
    }
    let (made, records) = found(cx, fns);
    cx.unit_sums.known = super::UnitKnown::of(cx, &records, |id| made.names_of(id));
}

/// The table of `fns`, and the record in it of each.
fn found(cx: &mut Ctx, fns: &[DefId]) -> (Made, Vec<(DefId, Record)>) {
    let mut seen: FxHashMap<DefId, Seen> = FxHashMap::default();
    let mut holds = HoldsCode::default();
    let operators = crate::throws::operator_methods(cx);
    let state = crate::module_state::reaching(cx);
    for &d in fns {
        let mut s = look(cx, d, &operators, &mut holds);
        s.looks |= state.contains(&d);
        seen.insert(d, s);
    }
    let mut within = seen.clone();
    spread(cx, fns, &mut seen);
    let beyond = run_beyond_imports(cx, &seen, &mut within);
    spread(cx, fns, &mut within);
    // A class stands for what its constructor makes.
    let result = |&d: &DefId| match cx.fn_info(d) {
        f if f.kind == FnKind::Ctor => f.owner.unwrap_or(d),
        _ => d,
    };
    let new = crate::fresh_returns::fresh_functions(cx, fns.iter().map(result));
    let new: FxHashSet<DefId> = (fns.iter().copied())
        .filter(|d| new.contains(&result(d)))
        .collect();
    let mut made = Made::default();
    let mut by_def = vec![];
    let mut of_module: FxHashMap<usize, Vec<Record>> = FxHashMap::default();
    for &d in fns {
        if cx.fn_info(d).kind == FnKind::Closure {
            continue;
        }
        if let Some((module, r)) = function(cx, d, (&seen, &within, &new), &mut made) {
            of_module.entry(module).or_default().push(r);
            by_def.push((d, r));
        }
    }
    for i in 0..cx.info.len() {
        slots(cx, DefId(i as u32), &mut made, &mut of_module);
    }
    for (i, m) in cx.modules.iter().enumerate().filter(|(_, m)| m.is_std) {
        let records = of_module.remove(&i).unwrap_or_default();
        let beyond = beyond.get(&i).into_iter().flat_map(Modules::iter);
        let beyond = beyond.map(|b| cx.modules[b].path.clone()).collect();
        made.modules.push((m.path.clone(), m.file, records, beyond));
        let to = (cx.import_targets[i].values()).map(|&t| cx.modules[t].path.clone());
        made.imports.insert(m.path.clone(), to.collect());
    }
    (made, by_def)
}

/// What the check of `d` alone shows.
fn look(cx: &mut Ctx, d: DefId, operators: &FxHashSet<DefId>, holds: &mut HoldsCode) -> Seen {
    let mut s = Seen {
        // One a program that loads `velt/ops` has in a group, too.
        open: cx.throw_groups().group_of(d).is_some() || operators.contains(&d),
        ..Seen::default()
    };
    // Calls through a function value, which the walk of the body sees too.
    let mut through = vec![];
    let own = cx.fn_info(d).throw_srcs.clone();
    let mut todo: Vec<(ThrowSrc, bool)> = own.into_iter().map(|s| (s, true)).collect();
    let mut expanded: FxHashSet<DefId> = FxHashSet::default();
    while let Some((src, own)) = todo.pop() {
        match src {
            // An error that is no plain class (one of a type parameter's) depends on the call.
            ThrowSrc::Direct(t, _) => s.open |= class_names(cx, Some(t)).is_none(),
            ThrowSrc::Call(g, ..) => s.runs.push(g),
            ThrowSrc::Defaults(c, args, at) => {
                if expanded.insert(c) {
                    let srcs = crate::throws::defaults_srcs(cx, c, &args, at);
                    todo.extend(srcs.into_iter().map(|s| (s, false)));
                }
            }
            ThrowSrc::Indirect(_, _, at) | ThrowSrc::Through(_, at) if own => through.push(at),
            ThrowSrc::Slot { .. }
            | ThrowSrc::Indirect(..)
            | ThrowSrc::Through(..)
            | ThrowSrc::AnyCall(_) => s.open = true,
        }
    }
    if let Some(Def::Fn(f)) = &cx.defs[d.0 as usize] {
        s.given = Given::of(cx, d, f);
        let mut body = Body {
            s: &mut s,
            cx,
            f,
            wide: &mut holds.wide,
            calls: FxHashSet::default(),
        };
        visit_ref::block(&f.body.block, &mut body);
        let calls = body.calls;
        s.open |= through.iter().any(|at| !calls.contains(at));
    } else {
        s.open |= !through.is_empty();
    }
    for &g in &s.runs {
        let owner = cx.try_fn(g).filter(|f| f.kind == FnKind::Method);
        s.classes.extend(owner.and_then(|f| f.owner));
    }
    s.starts |= s.runs.iter().any(|&g| cx.generator_of(g).is_some());
    // One that isn't there has no body to compare.
    s.open |= s.runs.iter().any(|&g| cx.try_fn(g).is_none());
    let modules = s.runs.iter().filter_map(|&g| cx.try_fn(g));
    let mut ran = Modules::default();
    modules.for_each(|f| ran.insert(f.module));
    s.ran = ran;
    let f = cx.fn_info(d);
    s.wide |= f.is_generator;
    s.classes
        .extend(f.owner.filter(|_| f.kind == FnKind::Method));
    s.classes
        .retain(|&c| cx.adt(c).is_some_and(|a| a.kind == AdtKind::Class));
    let mut given: Vec<TyId> = f.params.iter().map(|p| p.ty).collect();
    given.extend(f.this.as_ref().map(|t| t.ty));
    s.looks = given.into_iter().any(|t| holds.code(cx, t));
    s
}

/// The walk of a body for what its throw sources don't say.
struct Body<'a, 'm> {
    s: &'a mut Seen,
    cx: &'a Ctx<'m>,
    f: &'a hir::FnDef,
    /// [`is_wide`] of the types looked at.
    wide: &'a mut FxHashMap<TyId, bool>,
    /// Where it calls function values.
    calls: FxHashSet<Span>,
}

impl Visit for Body<'_, '_> {
    fn stmt(&mut self, s: &Stmt) {
        self.s.given.stmt(s, self.f);
        if let StmtKind::ForOf { iter, .. } = &s.kind {
            // Anything else is walked by its iterator, which may be the program's.
            let own = matches!(
                self.cx.ty.kind(iter.ty),
                TyKind::Array(_) | TyKind::Str | TyKind::Map(..)
            );
            self.s.open |= !own;
        }
    }

    fn expr(&mut self, e: &Expr) {
        if !self.s.wide {
            let cx = self.cx;
            self.s.wide = *(self.wide.entry(e.ty)).or_insert_with(|| is_wide(cx, e.ty));
        }
        match &e.kind {
            E::Call { callee, args } => match callee {
                Callee::Def(g, _) => {
                    self.s.runs.push(*g);
                    self.s.given.gives(*g, args);
                }
                Callee::Indirect(x) => {
                    self.calls.insert(e.span);
                    self.s.open |= self.s.given.call(x);
                }
                Callee::Intrinsic(i) => {
                    use Intrinsic as I;
                    // A task, or whatever function an `any` holds (what that throws is a
                    // source of its own where it counts, `throws::any_calls`).
                    self.s.starts |= matches!(
                        i,
                        I::Transfer
                            | I::Spawn
                            | I::SpawnHandled
                            | I::AnyCall
                            | I::AnyApply
                            | I::AnyApplyThis
                    );
                }
                _ => self.s.open = true,
            },
            // (One that is named is called where it is given, or by who has it.)
            E::Closure(g) | E::FnRef(g, _) => {
                self.s.runs.push(*g);
                self.s.given.makes(*g);
            }
            // A promise made elsewhere may be the program's.
            E::Await(x) => {
                let direct = matches!(
                    &x.kind,
                    E::Call {
                        callee: Callee::Def(..),
                        ..
                    }
                );
                self.s.open |= !direct;
            }
            _ => {}
        }
    }
}

/// Per module, the modules that code its closed functions run is of, or that such a module
/// imports, but for those its own imports, or the imports of the prelude's index, which every
/// program loads, lead to: a hook of the language, a prelude module loaded on use. A check that
/// has the function may not have them, and couldn't tell that one is another unless it asks for the
/// contents of its file ([`super::StdKnown::beyond`]). `within` is for a check that doesn't: there a
/// function that runs code of such a module is open and looked at.
fn run_beyond_imports(
    cx: &Ctx,
    seen: &FxHashMap<DefId, Seen>,
    within: &mut FxHashMap<DefId, Seen>,
) -> FxHashMap<usize, Modules> {
    let prelude = cx.modules.iter().position(|m| m.path == PRELUDE);
    let mut reach: FxHashMap<usize, Modules> = FxHashMap::default();
    let mut reached = |from: usize| {
        let found = reach.entry(from).or_insert_with(|| {
            let (mut out, mut todo) = (Modules::default(), vec![from]);
            todo.extend(prelude);
            while let Some(m) = todo.pop() {
                if !out.has(m) {
                    out.insert(m);
                    todo.extend(cx.import_targets[m].values().copied());
                }
            }
            out
        });
        found.clone()
    };
    for (d, s) in within.iter_mut() {
        let own = reached(cx.fn_info(*d).module);
        let outside = |g: &DefId| cx.try_fn(*g).is_none_or(|f| !own.has(f.module));
        if s.runs.iter().any(outside) {
            (s.open, s.starts) = (true, true);
        }
    }
    let mut ran: FxHashMap<usize, Modules> = FxHashMap::default();
    for (d, s) in seen.iter().filter(|(_, s)| !s.guessed()) {
        ran.entry(cx.fn_info(*d).module).or_default().add(&s.ran);
    }
    (ran.into_iter())
        .map(|(from, ran)| {
            let own = reached(from);
            let mut beyond = Modules::default();
            for m in ran.iter().filter(|&m| !own.has(m)) {
                reached(m)
                    .iter()
                    .filter(|&x| !own.has(x))
                    .for_each(|x| beyond.insert(x));
            }
            (from, beyond)
        })
        .collect()
}

/// Spread along the calls what holds for a function when it holds for one it runs, and gather
/// the classes whose methods the calls reach and the modules their code is of.
fn spread(cx: &Ctx, fns: &[DefId], seen: &mut FxHashMap<DefId, Seen>) {
    loop {
        let mut grew = false;
        for d in fns {
            // A `throws` clause of the callee's says what it throws, whatever it runs. (A closure
            // without one has the one error type, which says nothing: `live_walk::walk_code`.)
            let says = |g: &DefId| {
                let said =
                    |c: &DeclaredThrows| c.written.is_some() || c.ty != cx.ty.table.one_error;
                (cx.try_fn(*g).and_then(|f| f.declared_throws.as_ref())).is_some_and(said)
            };
            let runs = seen[d].runs.clone();
            let open = |g: &DefId| !says(g) && seen.get(g).is_some_and(|s| s.open);
            let (open, starts, wide) = (
                runs.iter().any(open),
                runs.iter().any(|g| seen.get(g).is_some_and(|s| s.starts)),
                runs.iter().any(|g| seen.get(g).is_none_or(|s| s.wide)),
            );
            let mut classes: Vec<DefId> = (runs.iter().filter(|g| *g != d))
                .filter_map(|g| seen.get(g))
                .flat_map(|s| s.classes.iter().copied())
                .filter(|c| !seen[d].classes.contains(c))
                .collect();
            classes.sort_by_key(|c| c.0);
            classes.dedup();
            let mut ran = Modules::default();
            for s in runs.iter().filter_map(|g| seen.get(g)) {
                ran.add(&s.ran);
            }
            let mut given = std::mem::take(&mut seen.get_mut(d).expect("ICE: seen").given);
            let before = given.size();
            let of = |g: DefId| {
                seen.get(&g)
                    .filter(|_| g != *d && !says(&g))
                    .map(|s| &s.given)
            };
            let open = given.spread(*d, &runs, of) || open;
            grew |= given.size() != before;
            let Some(s) = seen.get_mut(d) else {
                continue;
            };
            s.given = given;
            grew |= s.ran.add(&ran);
            grew |= open && !s.open || starts && !s.starts || !classes.is_empty();
            grew |= wide && !s.wide;
            s.wide |= wide;
            s.open |= open;
            s.starts |= starts;
            s.classes.extend(classes);
        }
        if !grew {
            return;
        }
    }
}

/// The record of `d`, and its module; `None` when its errors have no names.
fn function(
    cx: &mut Ctx,
    d: DefId,
    (seen, within, new): (
        &FxHashMap<DefId, Seen>,
        &FxHashMap<DefId, Seen>,
        &FxHashSet<DefId>,
    ),
    made: &mut Made,
) -> Option<(usize, Record)> {
    let throws = cx.fn_throws(d);
    let throws = made.set(class_names(cx, throws)?)?;
    let (s, w) = (seen.get(&d)?, within.get(&d)?);
    let classes = match s.guessed() {
        true => vec![],
        false => (s.classes.iter())
            .filter_map(|&c| qualified(cx, c))
            .collect(),
    };
    let classes = made.set(classes)?;
    let f = cx.fn_info(d);
    let modes = u16::try_from(made.names.id(modes_text(f))).ok()?;
    let flags = |s: &Seen, closed: u16, skips: u16| match (s.guessed(), s.looks || s.starts) {
        (true, _) => 0,
        (false, true) => closed,
        (false, false) => closed | skips,
    };
    let mut flags = flags(w, CLOSED, SKIPS) | flags(s, CLOSED_BEYOND, SKIPS_BEYOND);
    // What the passes that look at the program's bodies ask of the bodies those call.
    if flags & (SKIPS | SKIPS_BEYOND) != 0 {
        let keeps = f.kind == FnKind::Method && crate::fresh_returns::method_keeps_this(cx, d);
        flags |= if new.contains(&d) { NEW } else { 0 };
        flags |= if keeps { KEEPS_THIS } else { 0 };
        let f = cx.fn_info(d);
        let given_plain = f.this.is_none()
            && f.generics.names.is_empty()
            && f.params.iter().all(|p| is_plain(cx, p.ty));
        flags |= if given_plain && !s.wide { PLAIN } else { 0 };
    }
    let f = cx.fn_info(d);
    let record = Record {
        position: f.name_span.lo,
        tag: tag(&f.name),
        throws,
        classes,
        modes,
        flags,
    };
    Some((f.module, record))
}

/// The records of the slots of interface `d` that throw: first guesses for a call through one.
fn slots(cx: &mut Ctx, d: DefId, made: &mut Made, of_module: &mut FxHashMap<usize, Vec<Record>>) {
    let DefInfo::Iface(i) = &cx.info[d.0 as usize] else {
        return;
    };
    let (module, position, n) = (i.module, i.span.lo, i.methods.len() as u32);
    for slot in 0..n {
        let throws = crate::throws::slot_throws(cx, d, slot);
        let names = class_names(cx, throws).filter(|n| !n.is_empty());
        let (Some(throws), Some(classes)) = (names.and_then(|n| made.set(n)), made.set(vec![]))
        else {
            continue;
        };
        of_module.entry(module).or_default().push(Record {
            position,
            tag: slot,
            throws,
            classes,
            modes: 0,
            flags: SLOT,
        });
    }
}

/// The qualified names of the classes in error type `t`; `None` when a member is no class of
/// std's without type arguments.
fn class_names(cx: &mut Ctx, t: Option<TyId>) -> Option<Vec<String>> {
    let members = t.map(|t| cx.error_members(t)).unwrap_or_default();
    (members.into_iter())
        .map(|m| match cx.ty.kind(m) {
            TyKind::Adt(d, args) if args.is_empty() => qualified(cx, *d),
            _ => None,
        })
        .collect()
}

/// The name a check finds std class `d` by (`Ctx::std_def`).
fn qualified(cx: &Ctx, d: DefId) -> Option<String> {
    let a = cx.adt(d)?;
    let name = a.qual_name.clone();
    let found = cx.std_def(&name);
    matches!(found, Some(crate::ctx::Item::Def(x)) if x == d).then_some(name)
}

/// Is a value of type `t` a text, a number or a boolean, or nothing?
fn is_plain(cx: &Ctx, t: TyId) -> bool {
    match cx.ty.kind(t) {
        TyKind::Int(_) | TyKind::Float(_) | TyKind::Bool | TyKind::Str => true,
        TyKind::Option(x, _) => is_plain(cx, *x),
        _ => false,
    }
}

/// Is `t` an `any`, `unknown` or `object`, a record or an object type, or made of one?
fn is_wide(cx: &Ctx, t: TyId) -> bool {
    let object = |t: TyId| match cx.ty.kind(t) {
        TyKind::Adt(d, _) => {
            cx.prelude_adt("Record") == Some(*d)
                || cx.adt(*d).is_some_and(|a| a.kind == AdtKind::Anon)
        }
        _ => false,
    };
    let (mut seen, mut todo) = (FxHashSet::default(), vec![t]);
    while let Some(t) = todo.pop() {
        if !seen.insert(t) {
            continue;
        }
        if cx.dynamic(t).is_some() || object(t) || cx.brand_base(t).is_some() {
            return true;
        }
        todo.extend(crate::types::children(cx.ty.kind(t)));
    }
    false
}

/// Which types' values can hold code or a promise of the program: a function value, a value of
/// an interface, a type parameter's or an `any`, a promise.
#[derive(Default)]
struct HoldsCode {
    /// Per type, and whether it is within a field ([`parts`]).
    known: FxHashMap<Within, bool>,
    /// [`is_wide`] of the types of expressions.
    wide: FxHashMap<TyId, bool>,
}

/// A type, and whether it is one that a field of a class, a struct or an enum is written with.
type Within = (TyId, bool);

impl HoldsCode {
    fn code(&mut self, cx: &Ctx, t: TyId) -> bool {
        let t = (t, false);
        if let Some(&known) = self.known.get(&t) {
            return known;
        }
        let (mut seen, mut todo) = (FxHashSet::default(), vec![t]);
        let mut found = false;
        while let Some(t) = todo.pop() {
            if !seen.insert(t) {
                continue;
            }
            match self.known.get(&t) {
                Some(true) => found = true,
                Some(false) => continue,
                None => found |= !parts(cx, t, &mut todo),
            }
            if found {
                self.known.insert(t, true);
                break;
            }
        }
        // Nothing reached holds any, so none of what was reached does.
        if !found {
            self.known.extend(seen.into_iter().map(|t| (t, false)));
        }
        self.known.insert(t, found);
        found
    }
}

/// Adds the types a value of type `t` is made of to `out`; false when it can be code itself. A
/// type parameter in a field stands for an argument of the type that has the field
/// (`Atomic<f64>`'s `T`), which is one of the parts already; any other is the function's own.
fn parts(cx: &Ctx, (t, field): Within, out: &mut Vec<Within>) -> bool {
    match cx.ty.kind(t) {
        TyKind::Param(_) => return field,
        TyKind::Dyn(..)
        | TyKind::FnPtr { .. }
        | TyKind::Closure(_)
        | TyKind::Promise(..)
        | TyKind::Op(..) => return false,
        TyKind::Array(x) | TyKind::Option(x, _) | TyKind::Shared(x) | TyKind::Ptr(x) => {
            out.push((*x, field))
        }
        TyKind::Map(a, b) | TyKind::Result(a, b) => out.extend([(*a, field), (*b, field)]),
        TyKind::Tuple(xs) => out.extend(xs.iter().map(|&x| (x, field))),
        TyKind::Adt(d, args) => {
            out.extend(args.iter().map(|&x| (x, field)));
            match &cx.info[d.0 as usize] {
                DefInfo::Adt(a) => {
                    out.extend(a.fields.iter().map(|f| (f.ty, true)));
                    out.extend(a.base.map(|b| (b, true)));
                }
                DefInfo::Enum(e) => {
                    let payloads = e.variants.iter().flat_map(|v| &v.payload);
                    out.extend(payloads.map(|&t| (t, true)));
                }
                _ => return false,
            }
        }
        _ => {}
    }
    true
}
