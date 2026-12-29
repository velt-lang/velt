//! Which `with`, `read` and `write` callbacks may reach a function's properties held as `any`
//! (#924; `hir::Program::lock_free_callbacks`). A declared function's properties are module
//! state std keeps (std/lang/hooks/fn_props.velt), and a callback cannot wait for the module lock
//! while it holds a `Mutex`: lowering takes the module lock before the lock of every call whose
//! callback may reach them (std/lang/hooks/sched_module.velt `withStart`). This finds the others,
//! which never do, so their calls cost what they cost before.
//!
//! A body may reach a function's properties when it reads, writes, deletes, tests or lists a
//! member of a value that is or holds `any` / `unknown` (an intrinsic, or a runtime extern, with
//! such an argument: `Object.keys`, `JSON.stringify`, printing), handles a type a `Proxy` may be
//! behind ([`Proxies`]), calls a function value whose body is not known, or runs a `with` whose
//! callback is held in a value (lowering takes the module lock for that one); and so does every
//! body that may run one of those, along the edges of module_state.rs's walk (calls, closures it
//! makes, hooks). A callback containing a `with` whose callback may reach them is one too,
//! through the edge to that callback: the inner call never waits for the module lock while the
//! outer `Mutex` is held. A record or an array an `any` was converted to may be a view of a
//! function too, or of an array of them ([`Views`]).

use std::cell::RefCell;

use rustc_hash::{FxHashMap, FxHashSet};

use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::defs::{BodyState, FnKind};
use crate::hir::{self, DefId, ExprKind as E, TyId, TyKind};

thread_local! {
    /// The answers of [`holds_dynamic`] in this pass ([`reset`]).
    static MEMO: RefCell<FxHashMap<TyId, bool>> = RefCell::new(FxHashMap::default());
    /// Those of [`may_hold_record`].
    static RECORDS: RefCell<FxHashMap<TyId, bool>> = RefCell::new(FxHashMap::default());
}

/// Forget the answers of [`holds_dynamic`] and [`may_hold_record`]: another program's types.
pub(crate) fn reset() {
    MEMO.with(|m| m.borrow_mut().clear());
    RECORDS.with(|m| m.borrow_mut().clear());
}

/// May a value of type `t` be or hold a record (or be of any type: a type parameter)?
fn may_hold_record(cx: &Ctx, t: TyId) -> bool {
    if let Some(known) = RECORDS.with(|m| m.borrow().get(&t).copied()) {
        return known;
    }
    let (mut todo, mut seen) = (vec![t], FxHashSet::default());
    let mut found = false;
    while let Some(x) = todo.pop() {
        if !seen.insert(x) {
            continue;
        }
        let known = RECORDS.with(|m| m.borrow().get(&x).copied());
        let any = matches!(cx.ty.kind(x), TyKind::Param(_) | TyKind::Op(..));
        found = known.unwrap_or(any || crate::body::lazy_std::record_args(cx, x).is_some());
        if found {
            break;
        }
        // (What an `any` holds is converted first, by itself.)
        if known.is_none() && cx.dynamic(x).is_none() {
            todo.extend(parts(cx, x));
        }
    }
    RECORDS.with(|m| {
        let mut m = m.borrow_mut();
        match found {
            true => _ = m.insert(t, true),
            // None of those reached is or holds one either.
            false => m.extend(seen.into_iter().map(|x| (x, false))),
        }
    });
    found
}

/// May type `t` be or hold a record whose values may hold records in turn (or be of any type)? In a view of
/// one a read converts the value it finds to a record.
pub(crate) fn record_of_records(cx: &Ctx, t: TyId) -> bool {
    let (mut todo, mut seen) = (vec![t], FxHashSet::default());
    while let Some(x) = todo.pop() {
        if !seen.insert(x) {
            continue;
        }
        if matches!(cx.ty.kind(x), TyKind::Param(_) | TyKind::Op(..)) {
            return true;
        }
        match crate::body::lazy_std::record_args(cx, x) {
            Some((_, v)) if may_hold_record(cx, v) => return true,
            Some(_) => {}
            None if cx.dynamic(x).is_some() => {}
            None => todo.extend(parts(cx, x)),
        }
    }
    false
}

/// The types of the values a value of type `t` holds: elements, map keys and values, fields, a union's
/// members, and for an interface the types that implement it.
fn parts(cx: &Ctx, t: TyId) -> Vec<TyId> {
    match cx.ty.kind(t).clone() {
        TyKind::Array(x) | TyKind::Option(x, _) | TyKind::Shared(x) | TyKind::Promise(x, _) => {
            vec![x]
        }
        TyKind::Map(k, v) | TyKind::Result(k, v) => vec![k, v],
        TyKind::Tuple(xs) => xs,
        TyKind::Adt(d, args) => (cx.adt(d).into_iter())
            .flat_map(|a| a.fields.iter().map(|f| f.ty))
            .chain(
                (cx.enum_info(d).into_iter())
                    .flat_map(|e| e.variants.iter().flat_map(|v| v.payload.iter().copied())),
            )
            // A field of a generic type names its parameter: `args` has the type.
            .filter(|&f| !matches!(cx.ty.kind(f), TyKind::Param(_)))
            .chain(args)
            .collect(),
        TyKind::Dyn(i, args) => (cx.impls.iter())
            .filter(|x| x.iface == i)
            .map(|x| x.ty)
            .chain(args)
            .collect(),
        _ => vec![],
    }
}

/// Does a value of type `t` hold an `any` / `unknown` by itself or through its parts? A type
/// parameter does not count: the runtime reaches a function's properties only through a value
/// typed `any` (generic code converts a `T` to `any` before it lists or prints it), and a generic
/// standard library body is analysed once for every `T`.
pub(crate) fn holds_dynamic(cx: &Ctx, t: TyId) -> bool {
    match cx.ty.kind(t) {
        TyKind::Int(_) | TyKind::Float(_) | TyKind::Bool | TyKind::Str | TyKind::Unit => {
            return false;
        }
        TyKind::Closure(_) | TyKind::FnPtr { .. } | TyKind::Literal(_) | TyKind::Param(_) => {
            return false;
        }
        _ => {}
    }
    if let Some(h) = MEMO.with(|m| m.borrow().get(&t).copied()) {
        return h;
    }
    let mut seen = FxHashSet::default();
    let h = holds(cx, t, &mut seen);
    MEMO.with(|m| m.borrow_mut().insert(t, h));
    h
}

fn holds(cx: &Ctx, t: TyId, seen: &mut FxHashSet<TyId>) -> bool {
    if !seen.insert(t) {
        return false;
    }
    if cx.dynamic(t).is_some() {
        return true;
    }
    match cx.ty.kind(t).clone() {
        TyKind::Array(x) | TyKind::Option(x, _) | TyKind::Shared(x) | TyKind::Promise(x, _) => {
            holds(cx, x, seen)
        }
        TyKind::Map(k, v) | TyKind::Result(k, v) => holds(cx, k, seen) || holds(cx, v, seen),
        TyKind::Tuple(xs) => xs.iter().any(|&x| holds(cx, x, seen)),
        // An error holds nothing of a dynamic type in a program that gives none a `cause`; std's own
        // stage doesn't know the program.
        TyKind::Adt(d, _) if !cx.makes_unit() && crate::names_cause::holds_no_cause(cx, d) => false,
        TyKind::Adt(d, args) => {
            if args.iter().any(|&a| holds(cx, a, seen)) {
                return true;
            }
            let fields: Vec<TyId> = cx
                .adt(d)
                .map_or(vec![], |a| a.fields.iter().map(|f| f.ty).collect());
            fields.into_iter().any(|f| holds(cx, f, seen))
        }
        // An interface value is an object of a type implementing it: dynamic when one of those
        // holds an `any` (std's `MapIterator` holds a `MapWalk`, whose walks hold a map). With
        // no implementation listed, any class may be one.
        TyKind::Dyn(i, args) => {
            if args.iter().any(|&a| holds(cx, a, seen)) {
                return true;
            }
            let imps: Vec<TyId> = (cx.impls.iter())
                .filter(|x| x.iface == i && cx.loads_impl(x))
                .map(|x| x.ty)
                .collect();
            imps.is_empty() || imps.into_iter().any(|x| holds(cx, x, seen))
        }
        _ => false,
    }
}

/// A node of the walk: a body, or an interface slot standing for its implementations.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Node {
    Body(DefId),
    Slot(DefId, u32),
}

/// What each body does: whether it reaches a function's properties by itself, what it may run,
/// and the interface slots it calls through.
pub(crate) type Graph<'f> = FxHashMap<DefId, (bool, &'f [DefId], &'f [(DefId, u32)])>;

/// The callbacks in `callbacks` whose bodies never reach a function's properties (backwards
/// from the bodies that do, along the edges and through the slots).
pub(crate) fn lock_free(
    cx: &Ctx,
    dispatch: &Dispatch,
    graph: &Graph,
    callbacks: &[DefId],
) -> FxHashSet<DefId> {
    let mut callers: FxHashMap<Node, Vec<Node>> = FxHashMap::default();
    let mut slots: FxHashSet<(DefId, u32)> = FxHashSet::default();
    let mut reach: FxHashSet<Node> = FxHashSet::default();
    let mut todo = vec![];
    for (&d, &(props, edges, called)) in graph {
        for &e in edges {
            callers
                .entry(Node::Body(e))
                .or_default()
                .push(Node::Body(d));
        }
        for &(i, k) in called {
            callers
                .entry(Node::Slot(i, k))
                .or_default()
                .push(Node::Body(d));
            slots.insert((i, k));
        }
        if props && reach.insert(Node::Body(d)) {
            todo.push(Node::Body(d));
        }
    }
    for (i, k) in slots {
        for m in dispatch.iface_methods(cx, i, k) {
            callers
                .entry(Node::Body(m))
                .or_default()
                .push(Node::Slot(i, k));
        }
    }
    while let Some(d) = todo.pop() {
        for &c in callers.get(&d).map(Vec::as_slice).unwrap_or(&[]) {
            if reach.insert(c) {
                todo.push(c);
            }
        }
    }
    (callbacks.iter().copied())
        .filter(|c| graph.contains_key(c) && !reach.contains(&Node::Body(*c)))
        .collect()
}

/// The methods calls through a table may run, indexed once per pass (module_state.rs follows
/// them for every call): per class and slot, the class's own method and every subclass's; per
/// interface, its implementations.
pub(crate) struct Dispatch {
    virtuals: FxHashMap<(DefId, u32), Vec<DefId>>,
    impls: FxHashMap<DefId, Vec<usize>>,
}

impl Dispatch {
    pub(crate) fn new(cx: &Ctx) -> Dispatch {
        let mut virtuals: FxHashMap<(DefId, u32), Vec<DefId>> = FxHashMap::default();
        // The classes of the modules the program has (`lazy_std::defs_of`: by units, std's unit
        // holds every std class, and reading one decodes it).
        for i in crate::body::lazy_std::defs_of(cx, crate::units::kind::ADT) {
            // Slots a vtable the program extended only pads are none (`Ctx::vtable_entries`).
            let entries = cx.vtable_entries(DefId(i as u32));
            let own = entries
                .iter()
                .enumerate()
                .filter_map(|(s, m)| Some((s, (*m)?)));
            for (slot, m) in own {
                let mut cur = Some(DefId(i as u32));
                let mut depth = 0;
                while let Some(c) = cur {
                    virtuals.entry((c, slot as u32)).or_default().push(m);
                    depth += 1;
                    cur = match cx.adt(c).and_then(|a| a.base) {
                        Some(b) if depth < 64 => cx.class_of(b).map(|(d, _)| d),
                        _ => None,
                    };
                }
            }
        }
        let mut impls: FxHashMap<DefId, Vec<usize>> = FxHashMap::default();
        for (i, imp) in (cx.impls.iter().enumerate()).filter(|(_, x)| cx.loads_impl(x)) {
            impls.entry(imp.iface).or_default().push(i);
        }
        Dispatch { virtuals, impls }
    }

    pub(crate) fn virtual_methods(&self, class: DefId, slot: u32) -> Vec<DefId> {
        self.virtuals
            .get(&(class, slot))
            .cloned()
            .unwrap_or_default()
    }

    pub(crate) fn iface_methods(&self, cx: &Ctx, iface: DefId, slot: u32) -> Vec<DefId> {
        let imps = self.impls.get(&iface).map(Vec::as_slice).unwrap_or(&[]);
        (imps.iter())
            .filter_map(|&i| cx.impls[i].methods.get(slot as usize).copied())
            .collect()
    }
}

/// Does the walk follow `f`'s body (a function with one, not a runtime extern)?
pub(crate) fn has_body(cx: &Ctx, f: DefId) -> bool {
    matches!(cx.info.get(f.0 as usize), Some(DefInfo::Fn(i))
        if i.kind != FnKind::Extern && i.state == BodyState::Done)
}

/// What makes a typed value a proxy (velt_vir `proxy_typed.rs`): in a program that loads
/// `Proxy`, an `any` converted to an object type (`AnyTo`, in the program's own code) may hold
/// one, and so may an object type a value converted to `any` holds (a write through the `any`
/// converts what it stores to the slot's type); reading or writing a field of it runs a trap,
/// which sema sees as a field access. So a body handling such a type, or one a value of it is
/// upcast to, may reach a function's properties.
#[derive(Default)]
pub(crate) struct Proxies {
    targets: Vec<TyId>,
    /// The types of the values the program converts to `any`: a write through the `any` (a
    /// field or index set, `push`, `Reflect.set`) converts what it stores to the type of the
    /// slot, so the object types they hold are targets too.
    dynamic: Vec<TyId>,
    casts: Vec<(TyId, TyId)>,
}

impl Proxies {
    /// Note what `e` (in the program's own code) adds.
    pub(crate) fn note(&mut self, e: &hir::Expr) {
        match &e.kind {
            E::Call {
                callee: hir::Callee::Intrinsic(hir::Intrinsic::AnyTo),
                ..
            } => self.targets.push(e.ty),
            E::Upcast(x) if x.ty != e.ty => self.casts.push((x.ty, e.ty)),
            E::ToDyn { expr, .. } => self.dynamic.push(expr.ty),
            _ => {}
        }
    }

    /// Calls `f` with each thing noted: a type an `any` is converted to, one converted to `any`, or a
    /// type and the one it is cast to.
    pub(crate) fn each(&self, f: &mut dyn FnMut(Option<TyId>, Option<TyId>)) {
        self.targets.iter().for_each(|t| f(None, Some(*t)));
        self.dynamic.iter().for_each(|t| f(Some(*t), None));
        (self.casts.iter()).for_each(|(a, b)| f(Some(*a), Some(*b)));
    }

    /// The types the program converts an `any` to.
    pub(crate) fn targets(&self) -> &[TyId] {
        &self.targets
    }

    pub(crate) fn add(&mut self, o: Proxies) {
        self.targets.extend(o.targets);
        self.dynamic.extend(o.dynamic);
        self.casts.extend(o.casts);
    }

    /// Mark the bodies (their types, those of the values they give to code that may list them, and
    /// whether they reach a function's properties) that handle a view of a function ([`Views`]).
    pub(crate) fn reach_views<'f>(
        &self,
        cx: &Ctx,
        bodies: impl Iterator<Item = (&'f FxHashSet<TyId>, &'f FxHashSet<TyId>, &'f mut bool)>,
    ) {
        let views = Views::of(cx, self);
        if !views.records && !views.lists {
            return;
        }
        // Whether a value of each type given away holds a view: many bodies give the same types.
        let mut holds: FxHashMap<TyId, bool> = FxHashMap::default();
        for (tys, given, props) in bodies {
            *props = *props
                || tys.iter().any(|&t| views.is(cx, t))
                || given.iter().any(|&t| {
                    *(holds.entry(t))
                        .or_insert_with(|| views.within(cx, t, &mut FxHashSet::default()))
                });
        }
    }

    /// Mark the bodies (their types and whether they reach a function's properties) that handle
    /// a type that may hold a proxy.
    pub(crate) fn reach<'f>(
        &self,
        cx: &Ctx,
        bodies: impl Iterator<Item = (&'f FxHashSet<TyId>, &'f mut bool)>,
    ) {
        // A program that loads `Proxy` may make one.
        if !cx.loads_adt("Proxy") {
            return;
        }
        let mut p = Proxiable::default();
        for &t in &self.targets {
            p.add(cx, t);
        }
        let mut seen = FxHashSet::default();
        for &t in &self.dynamic {
            slots(cx, t, &mut p, &mut seen);
        }
        loop {
            let before = (p.roots.len(), p.types.len(), p.all);
            for &(from, to) in &self.casts {
                if p.holds(cx, from) {
                    p.add(cx, to);
                }
            }
            if (p.roots.len(), p.types.len(), p.all) == before {
                break;
            }
        }
        for (tys, props) in bodies {
            if !*props && tys.iter().any(|&t| p.holds(cx, t)) {
                *props = true;
            }
        }
    }
}

/// The views a program may make of a function: an `any` converted to a record is a view of what it
/// holds, whose keys are a function's properties (velt_vir record_view.rs), and one converted to an
/// array or a tuple converts each element when it is read, a function to an object type by reading
/// its properties. The conversion is written (`AnyTo`), or done by a write through an `any` to a
/// slot of a value the program converted to `any`. So a body handling such a type, or giving a
/// value that holds one to code that may list it, may reach a function's properties.
#[derive(Default, Clone, Copy)]
struct Views {
    records: bool,
    lists: bool,
}

impl Views {
    fn of(cx: &Ctx, proxies: &Proxies) -> Views {
        let mut v = Views::default();
        let mut seen = FxHashSet::default();
        for &t in proxies.targets.iter().chain(&proxies.dynamic) {
            v.add(cx, t, &mut seen);
        }
        v
    }

    fn add(&mut self, cx: &Ctx, t: TyId, seen: &mut FxHashSet<TyId>) {
        // A conversion in a generic body: to any type.
        if matches!(cx.ty.kind(t), TyKind::Param(_) | TyKind::Op(..)) {
            *self = Views {
                records: true,
                lists: true,
            };
        }
        if (self.records && self.lists) || !seen.insert(t) {
            return;
        }
        self.records |= is_record(cx, t);
        self.lists |= is_object_list(cx, t);
        for x in parts(cx, t) {
            self.add(cx, x, seen);
        }
    }

    /// Is a value of type `t` one of these, itself or behind a `T | null`?
    fn is(self, cx: &Ctx, t: TyId) -> bool {
        match cx.ty.kind(t) {
            TyKind::Option(x, _) | TyKind::Shared(x) => self.is(cx, *x),
            _ => self.records && is_record(cx, t) || self.lists && is_object_list(cx, t),
        }
    }

    /// Does a value of type `t` hold one, at any depth?
    fn within(self, cx: &Ctx, t: TyId, seen: &mut FxHashSet<TyId>) -> bool {
        seen.insert(t)
            && (self.is(cx, t) || (parts(cx, t).into_iter()).any(|x| self.within(cx, x, seen)))
    }
}

fn is_record(cx: &Ctx, t: TyId) -> bool {
    crate::body::lazy_std::record_args(cx, t).is_some()
}

/// An array or a tuple with elements a function converts to: records and object types, not
/// classes (a function is an instance of none). A list in it is asked about by itself, at the
/// expression that reads it: looked into here, a tuple of two of the last tuple doubled the walk
/// at each level.
fn is_object_list(cx: &Ctx, t: TyId) -> bool {
    match cx.ty.kind(t) {
        TyKind::Array(x) => views_function(cx, *x),
        TyKind::Tuple(xs) => xs.iter().any(|&x| views_function(cx, x)),
        _ => false,
    }
}

fn views_function(cx: &Ctx, t: TyId) -> bool {
    match cx.ty.kind(t) {
        TyKind::Option(x, _) => views_function(cx, *x),
        TyKind::Adt(..) => is_record(cx, t) || cx.class_of(t).is_none(),
        TyKind::Dyn(..) | TyKind::Param(_) | TyKind::Op(..) => true,
        _ => false,
    }
}

/// The types that may hold a proxy: class hierarchies (by root) and other object types; `all`
/// when a conversion's target is generic (any object type, then).
#[derive(Default)]
struct Proxiable {
    roots: FxHashSet<DefId>,
    types: FxHashSet<TyId>,
    all: bool,
}

impl Proxiable {
    fn add(&mut self, cx: &Ctx, t: TyId) {
        match cx.ty.kind(t) {
            TyKind::Option(x, _) | TyKind::Array(x) => self.add(cx, *x),
            TyKind::Param(_) | TyKind::Op(..) => self.all = true,
            TyKind::Adt(_, args) => {
                if args
                    .iter()
                    .any(|&a| matches!(cx.ty.kind(a), TyKind::Param(_)))
                {
                    self.all = true;
                }
                match cx.class_of(t) {
                    Some((d, _)) => {
                        self.roots.insert(root(cx, d));
                    }
                    None => {
                        self.types.insert(t);
                    }
                }
            }
            _ => {}
        }
    }

    fn holds(&self, cx: &Ctx, t: TyId) -> bool {
        match cx.ty.kind(t) {
            TyKind::Option(x, _) | TyKind::Array(x) => self.holds(cx, *x),
            TyKind::Adt(..) if self.all => true,
            TyKind::Adt(..) => match cx.class_of(t) {
                Some((d, _)) => self.roots.contains(&root(cx, d)),
                None => self.types.contains(&t),
            },
            _ => false,
        }
    }
}

/// The root of the class hierarchy `d` is in.
fn root(cx: &Ctx, mut d: DefId) -> DefId {
    for _ in 0..64 {
        match cx.adt(d).and_then(|a| a.base).and_then(|b| cx.class_of(b)) {
            Some((b, _)) => d = b,
            None => break,
        }
    }
    d
}

/// The object types a value of type `t` holds in a slot a write through an `any` may store a
/// converted proxy into (its fields, elements and map values, transitively), made targets.
fn slots(cx: &Ctx, t: TyId, p: &mut Proxiable, seen: &mut FxHashSet<TyId>) {
    if !seen.insert(t) {
        return;
    }
    match cx.ty.kind(t).clone() {
        TyKind::Array(x) | TyKind::Option(x, _) | TyKind::Shared(x) => {
            p.add(cx, x);
            slots(cx, x, p, seen);
        }
        TyKind::Map(k, v) => {
            for x in [k, v] {
                p.add(cx, x);
                slots(cx, x, p, seen);
            }
        }
        TyKind::Tuple(xs) => {
            for x in xs {
                p.add(cx, x);
                slots(cx, x, p, seen);
            }
        }
        TyKind::Adt(d, args) => {
            let fields: Vec<TyId> = cx
                .adt(d)
                .map_or(vec![], |a| a.fields.iter().map(|f| f.ty).collect());
            for x in fields.into_iter().chain(args) {
                p.add(cx, x);
                slots(cx, x, p, seen);
            }
        }
        TyKind::Dyn(i, _) if cx.dynamic(t).is_none() => {
            let imps: Vec<TyId> = (cx.impls.iter())
                .filter(|x| x.iface == i && cx.loads_impl(x))
                .map(|x| x.ty)
                .collect();
            for x in imps {
                slots(cx, x, p, seen);
            }
        }
        _ => {}
    }
}
