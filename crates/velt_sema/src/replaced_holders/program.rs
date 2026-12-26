//! The whole program's effects, and the search for an assignment a right-hand side may run.

use rustc_hash::{FxHashMap, FxHashSet};

use super::implicit::{Implicit, Reach};
use super::{
    adt_kind, field_types, has_params, Effects, Frame, Layer, May, MAX_NESTING, MAX_VISITS,
};
use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::{AdtKind, DefId, TyId, TyKind};

/// Every type nested in the type arguments the program passes and in those of the types it
/// uses.
fn type_args_closure(cx: &Ctx, mut work: Vec<TyId>) -> FxHashSet<TyId> {
    for i in 0..cx.ty.table.len() {
        match cx.ty.kind(TyId(i as u32)) {
            TyKind::Adt(_, args) | TyKind::Dyn(_, args) => work.extend(args),
            _ => {}
        }
    }
    let mut out = FxHashSet::default();
    while let Some(t) = work.pop() {
        if out.insert(t) {
            work.extend(parts(cx, t));
        }
    }
    out
}

/// The types `t` is built from.
fn parts(cx: &Ctx, t: TyId) -> Vec<TyId> {
    match cx.ty.kind(t) {
        TyKind::Adt(_, a) | TyKind::Dyn(_, a) | TyKind::Tuple(a) => a.clone(),
        TyKind::Array(x) | TyKind::Option(x, _) | TyKind::Shared(x) => vec![*x],
        TyKind::Map(a, b) | TyKind::Result(a, b) | TyKind::Promise(a, b) => vec![*a, *b],
        TyKind::FnPtr {
            params,
            ret,
            throws,
            ..
        } => params.iter().copied().chain([*ret, *throws]).collect(),
        _ => vec![],
    }
}

/// A type argument nested deeper than [`MAX_NESTING`], as a type parameter no function has: it
/// stands for every such type, and a type that mentions it is one too.
const DEEP: u32 = 60_000;

/// The same where what a deferred type (`T["value"]`) makes of such a type is not known: any type.
const ANY: u32 = 60_001;

/// The mark [`DEEP`] or [`ANY`] for what `t` is, when it mentions one.
fn marked(cx: &Ctx, t: TyId) -> Option<u32> {
    let (mut found, mut deferred) = (None, false);
    let mut seen = FxHashSet::default();
    let mut work = vec![t];
    while let Some(t) = work.pop() {
        if !seen.insert(t) {
            continue;
        }
        match cx.ty.kind(t) {
            TyKind::Param(ANY) => return Some(ANY),
            TyKind::Param(DEEP) => found = Some(DEEP),
            TyKind::Op(..) => deferred = true,
            _ => {}
        }
        work.extend(inner(cx, t));
    }
    found.map(|m| if deferred { ANY } else { m })
}

/// The types `t` is written with, and those of the fields of an object literal type and of a
/// union's members, whose definitions hold them.
fn inner(cx: &Ctx, t: TyId) -> Vec<TyId> {
    let kind = cx.ty.kind(t);
    let mut out = crate::types::children(kind);
    if let TyKind::Adt(d, _) = kind {
        if adt_kind(cx, *d) == Some(AdtKind::Anon) || cx.union_def(t).is_some() {
            out.extend(field_types(cx, *d));
        }
    }
    out
}

/// A function that may run, with the type arguments it runs with (`None`: not known).
type Run = (DefId, Option<Vec<TyId>>);

/// What a search has come to beside the functions it ran.
#[derive(Default)]
struct Come {
    /// It called a function value: any function used as one may run.
    values: bool,
    /// The methods it called by name (`None`: any).
    names: FxHashSet<Option<String>>,
    /// It resumed a generator.
    resumed: bool,
    /// The types it asked for their hooks.
    hooks: Hooks,
}

/// Several functions as one: whether running them may replace an object is whether what they do
/// together may ([`Program::hits`] asks each effect by itself).
#[derive(Default)]
struct Together {
    /// Their effects, those of a type the function gets as an argument with that type.
    fx: Effects,
    ran: FxHashSet<Run>,
    /// More than [`MAX_VISITS`]: not all of them.
    cut: bool,
}

impl Together {
    fn add(&mut self, cx: &mut Ctx, fx: &Effects, frame: &Option<Vec<TyId>>) {
        self.fx.assigns.extend(&fx.assigns);
        self.fx.fields.extend(&fx.fields);
        self.fx.loose.extend(&fx.loose);
        for (from, to) in [
            (&fx.moved, &mut self.fx.moved),
            (&fx.generic, &mut self.fx.generic),
        ] {
            to.extend(from.iter().map(|&t| match frame {
                Some(args) => cx.subst(t, args),
                None => t,
            }));
        }
    }

    /// The same without what it holds twice.
    fn done(mut self) -> Together {
        for ts in [&mut self.fx.moved, &mut self.fx.generic] {
            ts.sort_unstable_by_key(|t| t.0);
            ts.dedup();
        }
        self
    }
}

/// What [`Program::may_assign`] works out once for all it is asked about.
#[derive(Default)]
pub(super) struct Shared {
    /// What the functions used as values run, and all they call.
    values: std::cell::OnceCell<Together>,
    /// Every function.
    all: std::cell::OnceCell<Together>,
}

/// Every function's effects, and the functions that may run through a function value or a
/// method call.
pub(super) struct Program {
    pub(super) fns: Vec<Option<Effects>>,
    /// Functions used as values anywhere.
    pub(super) values: Vec<DefId>,
    /// Methods (functions with a `this`), by member name.
    pub(super) methods: Vec<(String, DefId)>,
    /// The type arguments the program passes, and every type nested in them or in those of the
    /// types it uses ([`type_args_closure`], computed when first needed).
    pub(super) type_args: (Vec<TyId>, std::cell::OnceCell<FxHashSet<TyId>>),
    /// Types shared values hold inline ([`close_shared`]).
    pub(super) shared: FxHashSet<TyId>,
    /// The code that runs without a call ([`Implicit`]).
    pub(super) im: Implicit,
    /// What a type parameter or a function value may reach ([`Implicit::open`]), once asked for.
    pub(super) open: std::cell::OnceCell<Reach>,
    /// What it works out once for all searches ([`Program::may_assign`]).
    pub(super) once: Shared,
    /// How deep each type asked about is nested ([`Program::nesting`]).
    pub(super) nesting: std::cell::RefCell<FxHashMap<TyId, u32>>,
}

/// What one search ([`Program::may_assign`]) asked for the hooks of ([`Program::hooks_of`]): the
/// types, with whether of a drop, and whether of all that a type parameter may be (of glue, of a
/// drop).
#[derive(Default)]
struct Hooks {
    types: FxHashSet<(TyId, bool)>,
    open: [bool; 2],
}

impl Program {
    /// How deep the deepest part of `t` lies in it (`Box<Box<string>>`: 2), also in the fields of
    /// an object literal type, which is a definition of its own once its type arguments are known.
    fn nesting(&self, cx: &Ctx, t: TyId) -> u32 {
        if let Some(&n) = self.nesting.borrow().get(&t) {
            return n;
        }
        // One that reaches itself adds nothing there.
        self.nesting.borrow_mut().insert(t, 0);
        let n = match cx.ty.kind(t) {
            TyKind::Param(DEEP | ANY) => MAX_NESTING + 1,
            _ => (inner(cx, t).into_iter())
                .map(|p| self.nesting(cx, p) + 1)
                .max()
                .unwrap_or(0),
        };
        self.nesting.borrow_mut().insert(t, n);
        n
    }

    /// The type arguments a called function runs with: those nested deeper than [`MAX_NESTING`]
    /// as [`DEEP`] or [`ANY`].
    fn bounded(&self, cx: &mut Ctx, args: Vec<TyId>) -> Vec<TyId> {
        (args.into_iter())
            .map(|a| match self.nesting(cx, a) > MAX_NESTING {
                true => {
                    let mark = marked(cx, a).unwrap_or(DEEP);
                    cx.ty.intern(TyKind::Param(mark))
                }
                false => a,
            })
            .collect()
    }

    /// May a type that mentions `mark` ([`marked`]) be `t`?
    fn marked_is(&self, cx: &Ctx, mark: u32, t: TyId) -> bool {
        mark == ANY || has_params(cx, t) || self.nesting(cx, t) > MAX_NESTING
    }

    /// Does lowering pin a holder of type `t`: a shared object type it can count?
    pub(super) fn pinned(&self, cx: &Ctx, t: TyId) -> bool {
        self.shared.contains(&t)
            && !has_params(cx, t)
            && matches!(cx.ty.kind(t), TyKind::Adt(d, _) if adt_kind(cx, *d) == Some(AdtKind::Anon))
    }

    /// May running the right-hand side `rhs` (its direct effects) replace one of `path`'s
    /// objects, directly or in what it calls?
    pub(super) fn may_assign(&self, cx: &mut Ctx, rhs: &Effects, tys: &[Layer]) -> May {
        // A variable no other function can reach: only the right-hand side itself assigns it.
        if tys
            .iter()
            .any(|l| l.local.is_some_and(|x| rhs.locals.contains(&x)))
        {
            return May::Yes;
        }
        let tys: Vec<Layer> = tys.iter().filter(|l| l.local.is_none()).copied().collect();
        let tys = &tys[..];
        if tys.is_empty() {
            return May::No;
        }
        if rhs.anything {
            let all = self.once.all.get_or_init(|| {
                let mut all = Together::default();
                (self.fns.iter().flatten()).for_each(|fx| all.add(cx, fx, &None));
                all.done()
            });
            return match self.hits(cx, rhs, &None, tys) || self.hits(cx, &all.fx, &None, tys) {
                true => May::Yes,
                false => May::No,
            };
        }
        // Where the limit is reached, what is found depends on the order: one search, on its own.
        (self.search(cx, rhs, tys, true))
            .or_else(|| self.search(cx, rhs, tys, false))
            .unwrap_or(May::Unknown)
    }

    /// [`Program::may_assign`] in what the right-hand side runs; `None` past [`MAX_VISITS`].
    /// `share`: what any function value runs is searched once for all right-hand sides.
    fn search(&self, cx: &mut Ctx, rhs: &Effects, tys: &[Layer], share: bool) -> Option<May> {
        let mut seen: FxHashSet<Run> = FxHashSet::default();
        let mut work: Vec<(&Effects, Option<Vec<TyId>>)> = vec![(rhs, None)];
        let mut come = Come::default();
        let mut known: Option<&Together> = None;
        while let Some((fx, frame)) = work.pop() {
            crate::check_work::add_replacing_visits(1);
            if self.hits(cx, fx, &frame, tys) {
                return Some(May::Yes);
            }
            let calls_values = fx.indirect && !come.values;
            let mut next = self.next(cx, fx, &frame, &mut come);
            if calls_values && share {
                let values = self.once.values.get_or_init(|| self.run_by_values(cx));
                if values.cut {
                    return None;
                }
                if self.hits(cx, &values.fx, &None, tys) {
                    return Some(May::Yes);
                }
                seen.retain(|run| !values.ran.contains(run));
                known = Some(values);
            } else if calls_values {
                next.extend(self.values.iter().map(|d| (*d, None)));
            }
            for run in next {
                if seen.len() + known.map_or(0, |k| k.ran.len()) >= MAX_VISITS {
                    return None;
                }
                if known.is_some_and(|k| k.ran.contains(&run)) {
                    continue;
                }
                if let Some(Some(callee)) = self.fns.get(run.0 .0 as usize) {
                    if seen.insert(run.clone()) {
                        work.push((callee, run.1));
                    }
                }
            }
        }
        Some(May::No)
    }

    /// What may run once a function value is called: every function used as one, and all they
    /// call.
    fn run_by_values(&self, cx: &mut Ctx) -> Together {
        let mut all = Together::default();
        let mut come = Come {
            values: true,
            ..Come::default()
        };
        let mut next: Vec<Run> = self.values.iter().map(|d| (*d, None)).collect();
        while let Some(run) = next.pop() {
            let Some(Some(fx)) = self.fns.get(run.0 .0 as usize) else {
                continue;
            };
            if all.ran.contains(&run) {
                continue;
            }
            if all.ran.len() >= MAX_VISITS {
                all.cut = true;
                break;
            }
            crate::check_work::add_replacing_visits(1);
            all.add(cx, fx, &run.1);
            next.extend(self.next(cx, fx, &run.1, &mut come));
            all.ran.insert(run);
        }
        all.done()
    }

    /// The functions that running `fx` with type arguments `frame` runs, but for those used as
    /// values ([`Program::run_by_values`]) and those `come` had already.
    fn next(
        &self,
        cx: &mut Ctx,
        fx: &Effects,
        frame: &Option<Vec<TyId>>,
        come: &mut Come,
    ) -> Vec<Run> {
        let mut next: Vec<Run> = Vec::new();
        // The hooks glue and drops call, and the generator bodies a resume runs.
        for (set, dispose) in [(&fx.drops, true), (&fx.glue, false)] {
            for &t in set {
                let found = self.hooks_of(cx, (t, dispose), frame, &mut come.hooks);
                next.extend(found.into_iter().map(|d| (d, None)));
            }
        }
        if fx.resumes && !come.resumed {
            come.resumed = true;
            next.extend(self.im.generators.iter().map(|d| (*d, None)));
        }
        for (d, f) in &fx.calls {
            let f = match f {
                Frame::Inherit => frame.clone(),
                Frame::Known(args) => {
                    let args = match frame {
                        Some(outer) => args.iter().map(|a| cx.subst(*a, outer)).collect(),
                        None => args.clone(),
                    };
                    Some(self.bounded(cx, args))
                }
                Frame::Unknown => None,
            };
            next.push((*d, f));
        }
        come.values |= fx.indirect;
        for m in &fx.methods {
            if come.names.contains(&None) || !come.names.insert(m.clone()) {
                continue;
            }
            let of = (self.methods.iter()).filter(|(n, _)| m.as_ref().is_none_or(|m| m == n));
            next.extend(of.map(|(_, d)| (*d, None)));
        }
        next
    }

    /// The hooks a value of type `t` may run in a function run with type arguments `frame`, but
    /// for those `asked` gave already: each runs whatever it may run once per search.
    fn hooks_of(
        &self,
        cx: &mut Ctx,
        (t, dispose): (TyId, bool),
        frame: &Option<Vec<TyId>>,
        asked: &mut Hooks,
    ) -> Vec<DefId> {
        let t = match frame {
            Some(f) if !f.is_empty() => cx.subst(t, f),
            _ => t,
        };
        if !asked.types.insert((t, dispose)) {
            return vec![];
        }
        let r = self.im.reach(cx, t);
        let mut out = self.im.hooks_of(&r, dispose);
        // A type parameter or a function value: of every type it may stand for or capture.
        if self.im.is_open(&r) && !std::mem::replace(&mut asked.open[dispose as usize], true) {
            let all = (self.open).get_or_init(|| self.im.open(cx, self.type_args_all(cx)));
            out.extend(self.im.hooks_of(all, dispose));
        }
        out
    }

    /// Every type the program passes as a type argument ([`type_args_closure`]).
    fn type_args_all(&self, cx: &Ctx) -> &FxHashSet<TyId> {
        let (passed, all) = &self.type_args;
        all.get_or_init(|| type_args_closure(cx, passed.clone()))
    }

    /// Does `fx`, run with type arguments `frame` (`None`: not known), replace one of `path`'s
    /// objects: assign its field (a whole value of its type, for one not held in a field), or a
    /// generic field that may be it?
    fn hits(&self, cx: &mut Ctx, fx: &Effects, frame: &Option<Vec<TyId>>, path: &[Layer]) -> bool {
        let direct = |l: &Layer| match l.field {
            Some((key, loose)) => fx.fields.contains(&key) || fx.loose.contains(&loose),
            None => fx.assigns.contains(&l.ty),
        };
        let held: Vec<Layer> = path.iter().filter(|l| !l.moved_only).copied().collect();
        if held.iter().any(direct) {
            return true;
        }
        for l in held.iter().filter(|l| l.generic) {
            let assigns: Vec<TyId> = fx.assigns.iter().copied().collect();
            if assigns.into_iter().any(|a| self.instance(cx, l.ty, a, 0)) {
                return true;
            }
        }
        let elements: Vec<Layer> = (path.iter())
            .filter(|l| l.counted && l.field.is_none())
            .copied()
            .collect();
        if self.hits_any(cx, &fx.moved, frame, &elements) {
            return true;
        }
        self.hits_any(cx, &fx.generic, frame, &held)
    }

    /// Is one of `types`, of a function run with type arguments `frame`, the type of one of
    /// `path`'s objects, or may it be?
    fn hits_any(
        &self,
        cx: &mut Ctx,
        types: &[TyId],
        frame: &Option<Vec<TyId>>,
        path: &[Layer],
    ) -> bool {
        if path.is_empty() {
            return false;
        }
        types.iter().any(|&g| {
            let g = match frame {
                Some(args) => cx.subst(g, args),
                None => g,
            };
            if let Some(mark) = marked(cx, g) {
                return path.iter().any(|l| self.marked_is(cx, mark, l.ty));
            }
            if has_params(cx, g) {
                // Of the body itself (a closure's type parameters are its function's).
                path.iter()
                    .any(|l| l.counted && l.ty == g || self.instance(cx, g, l.ty, 0))
            } else {
                // Of a generic function's own type, any instance (a callback that knows it).
                path.iter()
                    .any(|l| l.ty == g || l.counted && l.generic && self.instance(cx, l.ty, g, 0))
            }
        })
    }

    /// Can `p`, a type mentioning type parameters, be `t` once instantiated with types the
    /// program uses as type arguments?
    fn instance(&self, cx: &mut Ctx, p: TyId, t: TyId, depth: u32) -> bool {
        if depth > 8 {
            return true;
        }
        if !has_params(cx, p) {
            return p == t;
        }
        match (cx.ty.kind(p).clone(), cx.ty.kind(t).clone()) {
            (TyKind::Param(_), _) => self.type_args_all(cx).contains(&t),
            (TyKind::Adt(d, a), TyKind::Adt(e, b)) if d == e => self.pairs(cx, &a, &b, depth),
            (TyKind::Adt(d, a), TyKind::Adt(e, b))
                if adt_kind(cx, d) == Some(AdtKind::Anon)
                    && adt_kind(cx, e) == Some(AdtKind::Anon) =>
            {
                // The same shape: generic `{ a: T }` and the concrete `{ a: string }`.
                let (Some(DefInfo::Adt(x)), Some(DefInfo::Adt(y))) =
                    (cx.info.get(d.0 as usize), cx.info.get(e.0 as usize))
                else {
                    return false;
                };
                if x.fields.len() != y.fields.len()
                    || x.fields
                        .iter()
                        .zip(&y.fields)
                        .any(|(f, g)| f.name != g.name)
                {
                    return false;
                }
                let fields: Vec<(TyId, TyId)> = x
                    .fields
                    .iter()
                    .zip(&y.fields)
                    .map(|(f, g)| (f.ty, g.ty))
                    .collect();
                fields.into_iter().all(|(f, g)| {
                    let (f, g) = (cx.subst(f, &a), cx.subst(g, &b));
                    self.instance(cx, f, g, depth + 1)
                })
            }
            (TyKind::Option(x, _), TyKind::Option(y, _)) => self.instance(cx, x, y, depth + 1),
            (TyKind::Tuple(a), TyKind::Tuple(b)) => self.pairs(cx, &a, &b, depth),
            _ => false,
        }
    }

    fn pairs(&self, cx: &mut Ctx, a: &[TyId], b: &[TyId], depth: u32) -> bool {
        a.len() == b.len()
            && a.iter()
                .zip(b)
                .all(|(x, y)| self.instance(cx, *x, *y, depth + 1))
    }
}

/// The types shared values hold inline: a shared object literal type that is never changed in
/// place is copied field by field, sharing what its fields hold.
pub(super) fn close_shared(cx: &mut Ctx, mut work: Vec<TyId>) -> FxHashSet<TyId> {
    let assigned = crate::assigned_fields::assigned_objects(cx);
    let mut out = FxHashSet::default();
    while let Some(t) = work.pop() {
        if !out.insert(t) {
            continue;
        }
        match cx.ty.kind(t).clone() {
            TyKind::Option(x, _) => work.push(x),
            TyKind::Tuple(ts) => work.extend(ts),
            TyKind::Adt(d, args) => {
                let kind = adt_kind(cx, d);
                if kind == Some(AdtKind::Class) || assigned.contains(&d) {
                    continue;
                }
                for f in field_types(cx, d) {
                    let f = cx.subst(f, &args);
                    work.push(f);
                }
            }
            _ => {}
        }
    }
    out
}
