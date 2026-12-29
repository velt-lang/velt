//! Two arguments of one call where one holds the other: `g(b.o, b)`, `b.o.m(b)`, `f(b, b)`,
//! `b.o.xs.forEach((x) => S(b))`. Both are borrows, so the checks of this module let them through,
//! and a callee that only reads its params is right to. But code the call runs without naming it
//! (a hook converting a value, a function value: `runs_code.rs`) may replace a part on the way
//! from the outer argument to the inner one (`toString() { this.o = new C(); }`), or below the
//! inner one, and free what the inner one points to while the callee still reads it (#4579).
//!
//! Such an inner argument is a share of its value instead, as JavaScript hands the callee the
//! object itself: its type is counted from then on, and so is everything reached through it in
//! the callee (velt_vir `stabilize.rs`), which is what keeps a counted object's parts alive.
//! Objects that are not counted form a tree, each held by one owner, so two names for one of
//! them come only from two arguments of one call (inside the callee, from two params; a part of
//! one param against that param itself is `let_borrow.rs`' check): the call is where the share
//! goes, and what the callee does with its params needs no rule of its own.
//!
//! Only where code the caller does not see may replace something there: the call may run such
//! code ([`Stores::runs_code`]), and such code may replace a field on the way from the outer
//! argument to the inner one, or one the inner value may hold ([`Replaced`]). Where what it
//! replaces is not known field by field, the classes it may reach count instead. A program with no
//! hook or function value that replaces anything has none.

use std::cell::{OnceCell, RefCell};

use rustc_hash::{FxHashMap, FxHashSet};

use crate::ctx::Ctx;
use crate::hir::{Block, Callee, DefId, Expr, ExprKind as E, PassMode, TyId, TyKind, UseMode};
use crate::visit::{self, VisitMut};
use crate::visit_ref::{self, Visit};

use super::fitting;
use super::iteration::contains;
use super::keeps;
use super::keeps_types::Args;
use super::reads;
use super::runs_code::{self, CodeWritten};
use super::stores::{primitive, runs_methods, Path, Stores};
use super::uses::{Access, Collector, Place, Proj, Use};
use super::ArgUses;
use crate::ownership::soft::make_share;

/// What code not known where it runs may replace: the hooks and function values that change
/// what they are given (`runs_code::code_written_by`) and replace something there (their stores,
/// `stores.rs`, are not empty), and which types may hold it.
pub(super) struct Replaced {
    /// Some such code may replace something.
    any: bool,
    /// It may replace every part of everything: in the check of a unit, before the function values of
    /// a program are known (`crate::units`). Then values are held in more places than a whole check
    /// holds them, never in fewer.
    all: bool,
    /// The fields replaced by those whose every replaced path is known.
    fields: Fields,
    /// For the others, the classes they may reach (`code_written`'s walk from what they change),
    /// whose parts all count.
    classes: FxHashSet<DefId>,
    /// The classes right below each class.
    below: FxHashMap<DefId, Vec<DefId>>,
    holds: RefCell<FxHashMap<TyId, bool>>,
}

/// Whether a function writes its `this`, the params it writes as a value, those it changes, and the
/// paths it replaces, where they are known.
pub(super) type Adds = (bool, Vec<TyId>, Vec<TyId>, Option<Vec<Path>>);

/// The places such code replaces, by type.
#[derive(Default, PartialEq)]
struct Fields {
    /// Field `index` of a class or struct (the one that declares it, `field_root`).
    fields: FxHashSet<(DefId, u32)>,
    /// An element of an array.
    elems: bool,
    /// An element of a tuple.
    tuples: bool,
}

/// The same answers.
impl PartialEq for Replaced {
    fn eq(&self, o: &Self) -> bool {
        let of = |r: &Self| (r.any, r.all);
        of(self) == of(o)
            && self.fields == o.fields
            && self.classes == o.classes
            && self.below == o.below
    }
}

impl Replaced {
    pub(super) fn of(cx: &Ctx, stores: &Stores) -> Replaced {
        if cx.makes_unit() {
            return Replaced {
                any: true,
                all: true,
                fields: Fields::default(),
                classes: FxHashSet::default(),
                below: FxHashMap::default(),
                holds: RefCell::default(),
            };
        }
        let writers = RefCell::new(vec![]);
        super::runs_code::code_written_by(cx, |d| {
            if stores.of_fn(d).is_none_or(|p| !p.is_empty()) {
                writers.borrow_mut().push(d);
            }
            false
        });
        let mut fields = Fields::default();
        let unknown: FxHashSet<DefId> = (writers.into_inner().into_iter())
            .filter(|&d| !read_writer(cx, stores, d, &mut fields))
            .collect();
        let classes = match unknown.is_empty() {
            true => FxHashSet::default(),
            false => super::runs_code::code_written_by(cx, |d| unknown.contains(&d)),
        };
        let any = !classes.is_empty() || !fields.fields.is_empty() || fields.elems || fields.tuples;
        let mut below: FxHashMap<DefId, Vec<DefId>> = FxHashMap::default();
        if any {
            // The classes of the modules the program has (`lazy_std::defs_of`: by units, std's
            // unit holds every module, and reading a definition decodes it).
            let classes = crate::body::lazy_std::defs_of(cx, crate::units::kind::ADT);
            for d in classes.into_iter().map(|i| DefId(i as u32)) {
                let base = (cx.adt(d).and_then(|a| a.base)).and_then(|b| cx.class_of(b));
                if let Some((b, _)) = base {
                    below.entry(b).or_default().push(d);
                }
            }
        }
        Replaced {
            any,
            all: false,
            fields,
            classes,
            below,
            holds: RefCell::default(),
        }
    }

    /// What function `d`, no hook, adds to these answers, where it may: it is a value of the
    /// program, and replaces something of what it writes.
    pub(super) fn added(cx: &Ctx, stores: &Stores, d: DefId) -> Option<Adds> {
        let Some(crate::hir::Def::Fn(f)) = &cx.defs[d.0 as usize] else {
            return None;
        };
        let this = (cx.fn_info(d).this.as_ref()).is_some_and(|t| t.mode == PassMode::BorrowMut);
        let written = super::runs_code::params_written(cx, d, f);
        let mut paths = stores.of_fn(d).map(<[Path]>::to_vec);
        if stores.values.binary_search(&d).is_err()
            || written.is_empty() && !this
            || paths.as_ref().is_some_and(|p| p.is_empty())
        {
            return None;
        }
        paths.iter_mut().for_each(|p| p.sort_unstable());
        Some((this, written, written_params(cx, d, f), paths))
    }

    /// May such code replace field `index` of a value of type `base` (an object on the way)?
    fn field(&self, cx: &Ctx, base: TyId, index: u32) -> bool {
        let f = &self.fields;
        if self.all {
            return true;
        }
        match cx.ty.kind(strip(cx, base)) {
            TyKind::Adt(d, _) if cx.adt(*d).is_some() => {
                f.fields.contains(&(field_root(cx, *d, index), index))
            }
            TyKind::Tuple(_) => f.tuples,
            _ => true,
        }
    }

    /// May such code replace an element of an array on the way?
    fn elem(&self) -> bool {
        self.all || self.fields.elems
    }

    /// Is `t` (an object on the way) of a class whose parts all count (`classes`), or of a type
    /// that may hold one?
    fn is_replaced(&self, cx: &Ctx, t: TyId) -> bool {
        match cx.ty.kind(t) {
            TyKind::Adt(d, _) if cx.adt(*d).is_some() => self.all || self.classes.contains(d),
            TyKind::Option(x, _) => self.is_replaced(cx, *x),
            TyKind::Array(_) | TyKind::Tuple(_) | TyKind::Map(..) => false,
            _ => self.holds(cx, t),
        }
    }

    /// Does class or struct `d` have a part such code may replace?
    fn class_hit(&self, cx: &Ctx, d: DefId) -> bool {
        let n = cx.adt(d).map_or(0, |a| a.fields.len()) as u32;
        self.all
            || self.classes.contains(&d)
            || (0..n).any(|i| (self.fields.fields).contains(&(field_root(cx, d, i), i)))
    }

    /// May a value of type `t` hold a part such code may replace, at any depth?
    ///
    /// Where it doesn't, neither does any type met on the way. Where it does, nothing is known of one
    /// that was left at a type it leads back to: it is asked by itself.
    fn holds(&self, cx: &Ctx, t: TyId) -> bool {
        let mut seen = FxHashSet::default();
        let h = self.holds_from(cx, t, &mut seen);
        let mut known = self.holds.borrow_mut();
        match h {
            true => _ = known.insert(t, true),
            false => known.extend(seen.into_iter().map(|t| (t, false))),
        }
        h
    }

    /// [`Self::holds`], but for what the types in `seen` hold: they are being looked at.
    fn holds_from(&self, cx: &Ctx, t: TyId, seen: &mut FxHashSet<TyId>) -> bool {
        if let Some(&h) = self.holds.borrow().get(&t) {
            return h;
        }
        seen.insert(t) && self.holds_uncached(cx, t, seen)
    }

    fn holds_uncached(&self, cx: &Ctx, t: TyId, seen: &mut FxHashSet<TyId>) -> bool {
        let mut any = |ts: &mut dyn Iterator<Item = TyId>| {
            let mut hit = false;
            for x in ts {
                hit = hit || self.holds_from(cx, x, seen);
            }
            hit
        };
        match cx.ty.kind(t) {
            TyKind::Adt(d, args) => {
                if any(&mut args.iter().copied()) {
                    return true;
                }
                if let Some(e) = cx.enum_info(*d) {
                    return any(&mut e.variants.iter().flat_map(|v| v.payload.iter().copied()));
                }
                let Some(a) = cx.adt(*d) else {
                    return true;
                };
                // An object typed as a class may be of any class below it.
                self.class_hit(cx, *d)
                    || any(&mut a.fields.iter().map(|f| f.ty))
                    || self.subclass_holds(cx, *d, seen)
            }
            TyKind::Array(x) => self.elem() || self.holds_from(cx, *x, seen),
            TyKind::Tuple(xs) => self.all || self.fields.tuples || any(&mut xs.iter().copied()),
            TyKind::Option(x, _) | TyKind::Shared(x) | TyKind::Ptr(x) | TyKind::Promise(x, _) => {
                self.holds_from(cx, *x, seen)
            }
            TyKind::Map(a, b) | TyKind::Result(a, b) => any(&mut [*a, *b].into_iter()),
            // An interface, `any`, a type parameter or an open type may be anything.
            TyKind::Dyn(..) | TyKind::Param(_) | TyKind::Op(..) => true,
            _ => false,
        }
    }

    fn subclass_holds(&self, cx: &Ctx, d: DefId, types: &mut FxHashSet<TyId>) -> bool {
        let mut work: Vec<DefId> = self.below.get(&d).cloned().unwrap_or_default();
        let mut seen = FxHashSet::default();
        while let Some(c) = work.pop() {
            if !seen.insert(c) {
                continue;
            }
            if self.class_hit(cx, c) {
                return true;
            }
            let fields = cx.adt(c).into_iter().flat_map(|a| a.fields.iter());
            if fields.map(|f| f.ty).any(|t| self.holds_from(cx, t, types)) {
                return true;
            }
            work.extend(self.below.get(&c).into_iter().flatten().copied());
        }
        false
    }
}

/// Record in `out` the fields writer `d` (a hook or a function value) replaces, from the paths
/// `stores.rs` records below what it changes, each read from the type of one of those; false when
/// it replaces something no path names (a function not known, a place not below a param), or a
/// path is read from no such type (a type parameter on the way): its classes count then.
fn read_writer(cx: &Ctx, stores: &Stores, d: DefId, out: &mut Fields) -> bool {
    let Some(paths) = stores.of_fn(d) else {
        return false;
    };
    let Some(crate::hir::Def::Fn(f)) = &cx.defs[d.0 as usize] else {
        return false;
    };
    let written = written_params(cx, d, f);
    let mut found = Fields::default();
    for path in paths {
        if path.is_empty() {
            return false;
        }
        let mut read = false;
        for &t in &written {
            read |= read_path(cx, t, path, &mut found);
        }
        if !read {
            return false;
        }
    }
    out.fields.extend(found.fields);
    out.elems |= found.elems;
    out.tuples |= found.tuples;
    true
}

/// The types of the params, captures and `this` that function `d` (`f`) changes: those a path it
/// replaces can start from (one it only reads, or takes over, cannot be changed under a caller).
fn written_params(cx: &Ctx, d: DefId, f: &crate::hir::FnDef) -> Vec<TyId> {
    let info = cx.fn_info(d);
    let modes = &info.params;
    let first = f.params.len().saturating_sub(modes.len());
    let this = usize::from(f.self_ty.is_some());
    let caps = first.saturating_sub(this);
    (f.params.iter().enumerate())
        .filter(|(k, p)| {
            let mode = match *k {
                k if k < caps => f.captures.get(k).map(|c| c.mode),
                k if k < first => info.this.as_ref().map(|t| t.mode),
                k => modes.get(k - first).map(|m| m.mode),
            };
            mode == Some(PassMode::BorrowMut)
                || f.body
                    .locals
                    .get(p.local.0 as usize)
                    .is_some_and(|l| l.mutable)
        })
        .map(|(_, p)| p.ty)
        .collect()
}

/// Record in `out` what `path` replaces below a value of type `t`, when every step is a field of a
/// class, struct or tuple, or an array's element.
fn read_path(cx: &Ctx, t: TyId, path: &[Proj], out: &mut Fields) -> bool {
    let mut found = Fields::default();
    let mut cur = t;
    for step in path {
        cur = strip(cx, cur);
        cur = match (cx.ty.kind(cur), step) {
            (TyKind::Adt(d, _), Proj::Field(i)) => {
                let Some(f) = cx.adt(*d).and_then(|a| a.fields.get(*i as usize)) else {
                    return false;
                };
                found.fields.insert((field_root(cx, *d, *i), *i));
                f.ty
            }
            (TyKind::Array(e), Proj::Index | Proj::Elem(_)) => {
                found.elems = true;
                *e
            }
            (TyKind::Tuple(ts), Proj::Field(i)) => {
                let Some(&x) = ts.get(*i as usize) else {
                    return false;
                };
                found.tuples = true;
                x
            }
            _ => return false,
        };
    }
    out.fields.extend(found.fields);
    out.elems |= found.elems;
    out.tuples |= found.tuples;
    true
}

/// `t` past `| null` and `shared`.
fn strip(cx: &Ctx, t: TyId) -> TyId {
    match cx.ty.kind(t) {
        TyKind::Option(x, _) | TyKind::Shared(x) => strip(cx, *x),
        _ => t,
    }
}

/// The class that declares field `index` of class or struct `d` (a base class's fields come first).
fn field_root(cx: &Ctx, d: DefId, index: u32) -> DefId {
    let mut root = d;
    for _ in 0..64 {
        let base = (cx.adt(root).and_then(|a| a.base)).and_then(|b| cx.class_of(b));
        match base {
            Some((b, _)) if cx.adt(b).is_some_and(|a| (index as usize) < a.fields.len()) => {
                root = b
            }
            _ => break,
        }
    }
    root
}

/// May a call with `callee` (or, for `new`, of class `new_of`'s constructor) run code not known
/// where it is written, given `args`?
pub(super) fn call_runs_code(
    cx: &Ctx,
    stores: &Stores,
    callee: Option<&Callee>,
    new_of: Option<DefId>,
    args: &[Expr],
) -> bool {
    match callee {
        Some(Callee::Intrinsic(i)) => args.iter().any(|a| runs_methods(cx, *i, a)),
        Some(c) => stores.runs_code(cx, c, args),
        None => (new_of.and_then(|d| cx.adt(d)).and_then(|a| a.ctor))
            .is_some_and(|c| Stores::runs_code_fn(cx, c)),
    }
}

/// Share each argument of `args` (its uses at `uses[i + first]`) that another argument of the call
/// holds, where code the call runs may replace a part on the way to it (module docs), and redo its
/// uses. Of two arguments that are one place (`f(b, b)`), the later one.
pub(super) fn share_overlapping(
    col: &Collector<'_, '_>,
    args: &mut [Expr],
    uses: &mut ArgUses,
    first: usize,
    replaced: &Replaced,
) {
    if !replaced.any {
        return;
    }
    for (i, a) in args.iter_mut().enumerate() {
        let k = i + first;
        let Some(inner) = inner_place(a) else {
            continue;
        };
        let Some((p, UseMode::Borrow)) = col.place_of(inner) else {
            continue;
        };
        if !by_reference(col.cx, inner.ty) {
            continue;
        }
        // The outer arguments: a borrow of a place that holds this one (a closure's capture
        // too). Two moves or writes are the other checks' to report.
        let outer = |j: usize, w: &Use| {
            j != k
                && w.access == Access::Shared
                && contains(&w.place, &p)
                && (w.place.proj.len() < p.proj.len() || j < k)
        };
        let depths: Vec<usize> = (uses.iter().enumerate())
            .flat_map(|(j, (direct, _))| direct.iter().map(move |w| (j, w)))
            .filter(|(j, w)| outer(*j, w))
            .map(|(_, w)| w.place.proj.len())
            .collect();
        let Some(&depth) = depths.iter().min() else {
            continue;
        };
        if !on_the_way(col.cx, replaced, inner, p.proj.len(), depth) {
            continue;
        }
        make_share(inner);
        let (mut direct, mut nested) = (vec![], vec![]);
        col.direct(a, &mut direct, &mut nested);
        uses[k] = (direct, nested);
    }
}

/// Share each argument of `args` that is one object or array with another argument, or is in it,
/// or with what a closure argument captures, where the code that runs meanwhile may write it
/// through that other name while it only borrows it (#5472): `b.forEach((x) => { add(b); … })`
/// with `const add = (q) => { q.push(…); }`, and `f(xs, xs)` whose callback changes the one param
/// while it walks the other. No mode shows such a write, so the checks of this module let the
/// call through. `Ctx::reaches_writes` and `written` know it, by type and call graph. The same
/// where the code may keep it (`kept = b`), and anything may change it by that name.
///
/// With the share the type is counted, everywhere: an element stays alive for the call it is
/// passed to, and std's methods look at the length again (`mayAlias`).
pub(super) fn share_written(
    col: &Collector<'_, '_>,
    callee: Option<&Callee>,
    new_of: Option<DefId>,
    args: &mut [Expr],
    uses: &mut ArgUses,
    first: usize,
    written: &CodeWritten,
) {
    let cx = col.cx;
    let reaches = |d: DefId| cx.reaches_writes.contains(&d) || Stores::runs_code_fn(cx, d);
    // The functions the call may run; none for code not known here.
    let callees = match callee {
        Some(Callee::Intrinsic(i)) => match args.iter().any(|a| runs_methods(cx, *i, a)) {
            true => None,
            false => return,
        },
        Some(c) => col.stores.callees(cx, c, args),
        None => match new_of.and_then(|d| cx.adt(d)).and_then(|a| a.ctor) {
            Some(c) => Some(vec![c]),
            None => return,
        },
    };
    // A call of a function value runs one of the program's that fits its type.
    let by_value: OnceCell<Option<Vec<DefId>>> = OnceCell::new();
    let run_by_value = || match callee {
        Some(Callee::Indirect(f)) => fitting::run_by_call(cx, col.stores, f),
        _ => None,
    };
    let inside = args
        .iter()
        .map(|a| captured_inside(col, a))
        .collect::<Vec<_>>();
    let reached = (callees.as_ref()).is_none_or(|ds| ds.iter().any(|d| reaches(*d)));
    for (i, a) in args.iter_mut().enumerate() {
        let k = i + first;
        let Some(inner) = inner_place(a) else {
            continue;
        };
        let Some((p, mode @ (UseMode::Borrow | UseMode::BorrowMut))) = col.place_of(inner) else {
            continue;
        };
        // Text or a value held in the other one (an array's element) goes when that is written.
        let object = is_object(cx, inner.ty);
        let held = mode == UseMode::Borrow
            && (!primitive(cx, inner.ty) || matches!(cx.ty.kind(inner.ty), TyKind::Str));
        if !object && !held {
            continue;
        }
        let same = |j: usize, w: &Use| {
            let inside = w.place.proj.len() < p.proj.len();
            j != k
                && w.access == Access::Shared
                && contains(&w.place, &p)
                && (object || inside)
                && match w.capture {
                    Some((c, outer)) => !reads::only_reads(cx, col.stores, c, outer),
                    None => inside || j < k,
                }
        };
        // Each other name for it, and what may write through that one.
        let inside = inside.iter().enumerate();
        let hit = (uses.iter().enumerate())
            .map(|(j, (direct, _))| (j, direct, true))
            .chain(inside.map(|(j, ws)| (j + first, ws, false)))
            .flat_map(|(j, ws, checked)| ws.iter().map(move |w| (j, w, checked)))
            .filter(|(j, w, _)| same(*j, w))
            .any(|(j, w, checked)| {
                let steps = p.proj.len() - w.place.proj.len();
                let by = |d: &DefId| match runs_code::written_by(cx, col.stores, *d) {
                    Some(own) => written_on_the_way(cx, &own, inner, steps),
                    None => true,
                };
                let writes = match (w.capture, &callees) {
                    _ if !reached || !written_on_the_way(cx, written, inner, steps) => false,
                    (Some((c, _)), _) => reaches(c) && by(&c),
                    (None, Some(ds)) => ds.iter().any(by),
                    (None, None) => {
                        let values = by_value.get_or_init(run_by_value);
                        values.as_ref().is_none_or(|ds| ds.iter().any(by))
                    }
                };
                // The params the two are given to: a constructor's follow `this`.
                let param = |k: usize| Some(k.checked_sub(first)? + usize::from(new_of.is_some()));
                // What the call changes itself is refused beside another holder of it, where the
                // check for that sees one (`checked`).
                writes
                    || (mode == UseMode::Borrow || !checked)
                        && kept(
                            col,
                            (callee, callees.as_deref()),
                            w,
                            [param(j), param(k)],
                            inner,
                            steps,
                        )
            });
        if !hit {
            continue;
        }
        make_share(inner);
        let (mut direct, mut nested) = (vec![], vec![]);
        col.direct(a, &mut direct, &mut nested);
        uses[k] = (direct, nested);
    }
}

/// What the closures inside argument `a` capture, where it is no closure itself: the compiler
/// calls one from another where the callee's function type is not the closure's own
/// (`flatMap((x) => { n++; … return [x]; })`: `{ let f = <closure>; (x, i) => f(x) }`).
fn captured_inside(col: &Collector<'_, '_>, a: &Expr) -> Vec<Use> {
    struct Closures<'c, 'a, 'm>(&'c Collector<'a, 'm>, Vec<Use>);
    impl Visit for Closures<'_, '_, '_> {
        fn expr(&mut self, e: &Expr) {
            if let E::Closure(d) = e.kind {
                self.0.captures(d, e.span, false, &mut self.1);
            }
        }
    }
    let mut v = Closures(col, vec![]);
    if matches!(a.kind, E::Block(_)) {
        visit_ref::expr(a, &mut v);
    }
    v.1
}

/// May the call keep the object of use `w`, or one on the way from it to its argument `inner`,
/// `steps` steps down (`keeps.rs`)? `params`: what the two are given to. Of two names for one
/// object, either may be the one kept.
fn kept(
    col: &Collector<'_, '_>,
    (callee, callees): (Option<&Callee>, Option<&[DefId]>),
    w: &Use,
    params: [Option<usize>; 2],
    inner: &Expr,
    steps: usize,
) -> bool {
    let mut walk = keeps::Walk::new(col.cx, col.stores, types_on_the_way(inner, steps));
    walk.settled(|walk| match (w.capture, callees) {
        (Some((c, outer)), _) => walk.closure_keeps(c, outer, &Args::OWN),
        (None, Some(ds)) => {
            let tys = callee.map_or_else(Args::unknown, |c| {
                keeps::callee_types(col.cx, &Args::OWN, c)
            });
            (params.iter().take(if steps == 0 { 2 } else { 1 }))
                .any(|p| p.is_some_and(|p| walk.callees(ds, p, &tys).keeps))
        }
        // What it runs is not known; `written` says what it may change.
        (None, None) => false,
    })
}

/// The types of the place `e` and the objects it is in, `steps` steps up; `None` where a step is
/// not seen (a variable bound to a part of another).
fn types_on_the_way(e: &Expr, mut steps: usize) -> Option<Vec<TyId>> {
    let (mut x, mut out) = (e, vec![e.ty]);
    loop {
        x = match &x.kind {
            E::Field { base, .. } | E::Index { base, .. } if steps > 0 => {
                steps -= 1;
                base
            }
            E::UnwrapSome(base, _)
            | E::UnwrapVariant { expr: base, .. }
            | E::Downcast(base)
            | E::Upcast(base) => base,
            _ => return (steps == 0).then_some(out),
        };
        out.push(x.ty);
    }
}

/// Is a value of type `t` one JavaScript holds by reference: an object, an array or a tuple, or
/// one or nothing? Not a declared `struct`, which is a value.
fn is_object(cx: &Ctx, t: TyId) -> bool {
    match cx.ty.kind(t) {
        TyKind::Option(x, _) => is_object(cx, *x),
        TyKind::Tuple(_) => true,
        _ => super::by_identity(cx, t),
    }
}

/// May the value of place `e`, or an object it is in, `steps` steps up, be written?
fn written_on_the_way(cx: &Ctx, written: &CodeWritten, e: &Expr, steps: usize) -> bool {
    let (mut x, mut steps) = (e, steps);
    loop {
        if written.may_write(cx, x.ty) {
            return true;
        }
        x = match &x.kind {
            E::Field { base, .. } | E::Index { base, .. } if steps > 0 => {
                steps -= 1;
                base
            }
            E::UnwrapSome(base, _)
            | E::UnwrapVariant { expr: base, .. }
            | E::Downcast(base)
            | E::Upcast(base) => base,
            // A variable bound to a part of another: a step not seen.
            _ => return steps > 0,
        };
    }
}

/// Does the body of a `for...of` over the place `iter` (at `p`) call code that may replace a part
/// on the way to the array, given a place that holds it (`for (const x of b.o.xs) g(x, b)`, with
/// a hook of `b` that sets `this.o.xs`)? The loop then holds the array itself, as it does when the
/// array goes to a function value (`let_borrow::handed_to_function_value`).
pub(super) fn loop_handed(
    col: &Collector<'_, '_>,
    body: &mut Block,
    p: &Place,
    iter: &Expr,
    replaced: &Replaced,
) -> bool {
    struct Calls<'c, 'a, 'm> {
        col: &'c Collector<'a, 'm>,
        p: &'c Place,
        iter: &'c Expr,
        replaced: &'c Replaced,
        hit: bool,
    }
    impl VisitMut for Calls<'_, '_, '_> {
        fn expr(&mut self, e: &mut Expr) {
            let (callee, new_of, args) = match &mut e.kind {
                E::Call { callee, args } => (Some(&*callee), None, args),
                E::New { def, args, .. } => (None, Some(*def), args),
                _ => return,
            };
            let cx = self.col.cx;
            if self.hit || !call_runs_code(cx, self.col.stores, callee, new_of, args) {
                return;
            }
            let held = callee.and_then(|c| self.col.held_call(c));
            let mut uses = vec![];
            if let Some(c) = held {
                self.col.captures(c, e.span, false, &mut uses);
            }
            for a in args.iter_mut() {
                let mut nested = vec![];
                self.col.direct(a, &mut uses, &mut nested);
            }
            let steps = self.p.proj.len();
            self.hit = uses.iter().any(|w| {
                w.access == Access::Shared
                    && contains(&w.place, self.p)
                    && on_the_way(cx, self.replaced, self.iter, steps, w.place.proj.len())
            });
        }
    }
    if !replaced.any {
        return false;
    }
    let mut v = Calls {
        col,
        p,
        iter,
        replaced,
        hit: false,
    };
    visit::block(body, &mut v);
    v.hit
}

/// The place argument `a` passes, through the conversions to its param's type.
fn inner_place(a: &mut Expr) -> Option<&mut Expr> {
    match a.kind {
        E::Upcast(_) | E::WrapSome(_) | E::ToDyn { .. } | E::Cast(_) => {}
        _ => return Some(a),
    }
    match &mut a.kind {
        E::Upcast(x) | E::WrapSome(x) | E::ToDyn { expr: x, .. } | E::Cast(x) => inner_place(x),
        _ => None,
    }
}

/// May code not known here replace an object on the way from the place `depth` steps below the
/// root of the place `e` (`steps` steps below it) to `e`, both included, or a part of `e`? True
/// when a step is not seen (a variable bound to a part of another).
fn on_the_way(cx: &Ctx, replaced: &Replaced, e: &Expr, steps: usize, depth: usize) -> bool {
    if replaced.holds(cx, e.ty) {
        return true;
    }
    let mut x = e;
    let mut steps = steps;
    loop {
        if replaced.is_replaced(cx, x.ty) {
            return true;
        }
        if steps <= depth {
            return false;
        }
        x = match &x.kind {
            E::Field { base, index, .. } => {
                if replaced.field(cx, base.ty, *index) {
                    return true;
                }
                steps -= 1;
                base
            }
            E::Index { base, .. } => {
                if replaced.elem() {
                    return true;
                }
                steps -= 1;
                base
            }
            E::UnwrapSome(base, _)
            | E::UnwrapVariant { expr: base, .. }
            | E::Downcast(base)
            | E::Upcast(base) => base,
            _ => return true,
        };
    }
}

/// Is a value of type `t` an object JavaScript holds by reference (`conflict::by_reference`), or
/// one or nothing?
fn by_reference(cx: &Ctx, t: TyId) -> bool {
    match cx.ty.kind(t) {
        TyKind::Option(x, _) => by_reference(cx, *x),
        _ => super::conflict::by_reference(cx, t),
    }
}
