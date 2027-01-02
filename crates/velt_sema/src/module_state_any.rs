//! What the code of the program may run of an object that it has as an `any`, for the check of what
//! a lock's callback reaches (module_state.rs, #7588). The code names little of it: `Number(x)` runs
//! a `valueOf`, `JSON.stringify(x)` a `toJSON` and every getter, `x[k]` the getter that `k` names at
//! run time, a value that is dropped its `[Symbol.dispose]`.
//!
//! Which objects an `any` may hold is not followed: one gets there through a type parameter, a
//! getter's result or a closure's too. So each method and accessor of the program by such a name
//! counts, and each function stored in a field of that name (`{ valueOf: () => … }`), where a body
//! has a dynamic value at all. Only those that use module state make a difference.

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::Span;

use super::facts::{Edge, Facts};
use super::finer::Finer;
use super::made;
use crate::ctx::Ctx;
use crate::error_message::error_class;
use crate::hir::{Callee, DefId, Expr, ExprKind as E, Intrinsic as I, TyId, TyKind};
use crate::ownership::locked::hidden::{written, Hidden};

/// What runs without a name in the code: for being a number, a text or JSON, listed, printed,
/// iterated or dropped.
const UNSAID: [&str; 9] = [
    "valueOf",
    "toString",
    "[Symbol.toPrimitive]",
    "toJSON",
    crate::hooks::INSPECT,
    "[Symbol.dispose]",
    "[Symbol.asyncDispose]",
    "[Symbol.iterator]",
    "[Symbol.asyncIterator]",
];

/// Is `d` a method that runs without a name in the code ([`UNSAID`])?
pub(super) fn runs_unsaid(cx: &Ctx, d: DefId) -> bool {
    let of = |n: &str, f: &str| f.strip_suffix(n).is_some_and(|class| class.ends_with('.'));
    cx.try_fn(d)
        .is_some_and(|f| UNSAID.iter().any(|n| of(n, &f.name)))
}

/// Does one of the calls `written` in a body name such a method?
fn names_unsaid(cx: &Ctx, written: &[Edge]) -> bool {
    written.iter().any(|e| match *e {
        Edge::Def(d) => runs_unsaid(cx, d),
        Edge::Virtual(class, slot) => (cx.vslots_of(class).into_iter().flatten())
            .any(|(n, s)| *s == slot && UNSAID.contains(&n.as_str())),
        Edge::Iface(iface, slot) => (cx.iface(iface))
            .and_then(|i| i.methods.get(slot as usize))
            .is_some_and(|m| UNSAID.contains(&m.name.as_str())),
    })
}

/// How a body of the program uses what an `any` holds.
#[derive(Clone, Default)]
pub(super) struct AnyUses {
    /// The accessors and methods it names (`x.size`, `x.go()`).
    members: Vec<DefId>,
    /// The same as written, of a package's body in std's stage: the program's classes may have
    /// members by those names too ([`AnyUses::name_again`]).
    named: Vec<(I, Vec<Expr>)>,
    /// The members it calls by name: a field may hold the function.
    called: Vec<String>,
    /// It reads, writes or calls a member by a key known only at run time.
    reads: bool,
    writes: bool,
    calls: bool,
    /// It calls an `any` (`x()`).
    applies: bool,
    /// The types it converts an `any` to, and where: a value of an object type is the object the `any`
    /// held.
    views: Vec<(TyId, Span)>,
    /// The types of what it prints or gives std's functions, which may list or print it.
    to_std: FxHashSet<TyId>,
}

impl AnyUses {
    /// In the program's check, of a body of a package in std's unit: what it names there.
    pub(super) fn name_again(&mut self, cx: &Ctx, hidden: &Hidden) {
        for (i, args) in std::mem::take(&mut self.named) {
            self.members.extend(hidden.members(cx, i, &args));
        }
    }

    /// Notes what `e` does.
    pub(super) fn note(&mut self, cx: &Ctx, hidden: &Hidden, e: &Expr) {
        let E::Call { callee, args } = &e.kind else {
            return;
        };
        let i = match callee {
            Callee::Intrinsic(i) => *i,
            Callee::Def(f, _) if cx.modules[cx.fn_info(*f).module].is_std => {
                return self.to_std.extend(args.iter().map(|a| a.ty));
            }
            _ => return,
        };
        self.members.extend(hidden.members(cx, i, args));
        if cx.makes_unit() && Hidden::reads_member(i) {
            self.named.push((i, args.clone()));
        }
        let key = args.get(1).and_then(written);
        match (i, key) {
            (I::AnyGet | I::AnyIndex, None) => self.reads = true,
            (I::AnySet | I::AnySetIndex, None) => self.writes = true,
            (I::AnyCall, None) => (self.reads, self.calls) = (true, true),
            (I::AnyCall, Some(name)) => self.called.push(name.to_string()),
            (I::AnyApply | I::AnyApplyThis, _) => self.applies = true,
            // Not of the object lowering makes of a list of its fields, for a spread of a typed one that
            // may be a proxy (`crate::spread_sources`): it is a new one.
            (I::AnyTo, _) if args.first().is_some_and(|a| is_list(cx, a.ty)) => {}
            (I::AnyTo, _) => self.views.push((e.ty, e.span)),
            (I::Print | I::PrintErr, _) => self.to_std.extend(args.iter().map(|a| a.ty)),
            _ => {}
        }
    }
}

/// The functions the program stores in fields, by the fields' names.
#[derive(Clone, Default)]
pub(super) struct GivenFns {
    by_field: FxHashMap<String, Given>,
}

#[derive(Clone, Default)]
struct Given {
    fns: Vec<DefId>,
    /// One whose body is not known where it is stored.
    unknown: bool,
}

impl AnyUses {
    /// Calls `f` with each type an `any` is converted to: what the body's uses say of the program.
    pub(super) fn each_view(&self, f: &mut dyn FnMut(TyId)) {
        self.views.iter().for_each(|v| f(v.0));
    }
}

impl GivenFns {
    /// Calls `f` with each field and a function stored in one of its name; `None`: one not known.
    pub(super) fn each(&self, f: &mut dyn FnMut(&str, Option<DefId>)) {
        for (field, given) in &self.by_field {
            given.fns.iter().for_each(|d| f(field, Some(*d)));
            if given.unknown {
                f(field, None);
            }
        }
    }

    /// Notes the functions `e` stores in fields.
    pub(super) fn note_in(&mut self, cx: &Ctx, e: &Expr) {
        match &e.kind {
            E::AdtLit { def, fields, .. } => {
                let of = cx.adt(*def).into_iter().flat_map(|a| &a.fields);
                for (f, x) in of.zip(fields) {
                    self.note(cx, &f.name, x);
                }
            }
            E::Assign { place, value } => {
                let E::Field { base, index, .. } = &place.kind else {
                    return;
                };
                let TyKind::Adt(d, _) = *cx.ty.kind(base.ty) else {
                    return;
                };
                if let Some(f) = cx.adt(d).and_then(|a| a.fields.get(*index as usize)) {
                    self.note(cx, &f.name, value);
                }
            }
            _ => {}
        }
    }

    /// Notes the function that `value` is, if it is one, stored in a field `name`.
    pub(super) fn note(&mut self, cx: &Ctx, name: &str, value: &Expr) {
        let known = match &value.kind {
            E::Closure(c) | E::FnRef(c, _) => Some(*c),
            E::WrapSome(x) | E::Upcast(x) => return self.note(cx, name, x),
            E::ToDyn { expr, .. } => return self.note(cx, name, expr),
            _ => match cx.ty.kind(value.ty) {
                TyKind::Closure(c) => Some(*c),
                TyKind::FnPtr { .. } => None,
                TyKind::Option(x, _) if matches!(cx.ty.kind(*x), TyKind::FnPtr { .. }) => None,
                _ => return,
            },
        };
        let of = self.by_field.entry(name.to_string()).or_default();
        match known {
            Some(c) => of.fns.push(c),
            None => of.unknown = true,
        }
    }

    pub(super) fn add(&mut self, other: GivenFns) {
        for (name, of) in other.by_field {
            let all = self.by_field.entry(name).or_default();
            all.fns.extend(of.fns);
            all.unknown |= of.unknown;
        }
    }
}

/// For a body that has no dynamic value, but one seen as an object type an `any` is converted to: that
/// type, and where.
pub(super) type SeenAs = FxHashMap<DefId, (TyId, Span)>;

/// Adds to the `facts` of the program's bodies what their `uses` of an `any` may run.
pub(super) fn note_any_uses(
    cx: &mut Ctx,
    (hidden, finer): (&Hidden, Option<&Finer>),
    (uses, given): (Vec<(DefId, AnyUses)>, GivenFns),
    facts: &mut FxHashMap<DefId, Facts>,
) -> SeenAs {
    let mut seen_as = SeenAs::default();
    let Some(any) = cx.any_type() else {
        return seen_as;
    };
    if let Some(finer) = finer {
        finer.settle(cx, facts);
    }
    let types = Dynamics {
        views: views(cx, &uses),
        held: FxHashMap::default(),
    };
    // A value made from a literal is no object of another class: looked at where it matters.
    let made = match finer.is_some_and(|f| f.literals) {
        true => {
            let bodies: Vec<DefId> = uses.iter().map(|(d, _)| *d).collect();
            made::made(cx, &bodies, &|t| types.views.contains_key(&t))
        }
        false => made::Made::default(),
    };
    let mut known = Known {
        cx,
        finer,
        types,
        unsaid: may_run(cx, finer, UNSAID.iter().flat_map(|n| hidden.named(cx, n))),
        ways: FxHashMap::default(),
    };
    for (d, u) in uses {
        let Some(f) = facts.get_mut(&d) else {
            continue;
        };
        let mut names: Vec<&str> = u.called.iter().map(String::as_str).collect();
        let others = (made.get(&d)).map(|of| others(known.cx, &f.tys, of));
        let tys = others.as_ref().unwrap_or(&f.tys);
        // In the look at literals, a body not told of may have any object in a union.
        let untold = others.is_none() && finer.is_some_and(|f| f.literals);
        if untold || known.any_dynamic(tys.iter().copied()) {
            // Not where the code calls such a method by its name: that may be the way.
            if !names_unsaid(known.cx, &f.written) {
                seen_as.extend(known.types.seen_as(known.cx, tys).map(|v| (d, v)));
            }
            // An `unknown` holds what an `any` does.
            f.tys.insert(any);
            f.ends.insert(any);
            names.extend(UNSAID);
            let listed = known.any_dynamic(u.to_std.iter().copied());
            let way = (u.reads || listed, u.writes, u.calls);
            f.runs(known.runs(hidden, way).iter().copied());
        } else if u.to_std.iter().any(|&t| is_error(known.cx, t)) {
            // Printing an error prints its cause, whatever that is.
            names.push(crate::hooks::INSPECT);
            let named = hidden.named(known.cx, crate::hooks::INSPECT);
            f.runs(may_run(known.cx, finer, named.iter()));
        }
        f.runs(may_run(known.cx, finer, u.members.iter()));
        let mut unknown = u.applies;
        for of in names.iter().filter_map(|n| given.by_field.get(*n)) {
            f.runs(of.fns.iter().copied());
            unknown |= of.unknown;
        }
        if unknown {
            f.call_unknown();
        }
    }
    seen_as
}

/// The types `tys` of a body's values but for those every value of which is made from a literal (what
/// these hold in their place), and with those that a union of its own may hold.
fn others(cx: &Ctx, tys: &FxHashSet<TyId>, of: &made::Values) -> FxHashSet<TyId> {
    let held = of.made.iter().flat_map(|&t| held_in(cx, t));
    let all = tys.iter().copied().chain(held);
    let all = all.filter(|t| !of.made.contains(t));
    all.chain(of.other.iter().copied()).collect()
}

/// Those of `methods` that an object held as an `any` may run, as far as `finer` tells.
fn may_run<'a>(
    cx: &Ctx,
    finer: Option<&Finer>,
    methods: impl Iterator<Item = &'a DefId>,
) -> Vec<DefId> {
    let methods = methods.copied();
    methods
        .filter(|&d| finer.is_none_or(|f| f.in_any(cx, d)))
        .collect()
}

/// The types of the fields of object type `t`.
fn fields_of(cx: &mut Ctx, t: TyId) -> Vec<TyId> {
    let TyKind::Adt(d, args) = cx.ty.kind(t).clone() else {
        return vec![];
    };
    let fields = cx.adt(d).into_iter().flat_map(|a| &a.fields);
    let fields: Vec<TyId> = fields.map(|f| f.ty).collect();
    match args.is_empty() {
        true => fields,
        false => fields.into_iter().map(|f| cx.subst(f, &args)).collect(),
    }
}

/// The object types that the program converts an `any` to, also in an array, a field or the like, or as
/// one of a union, each with a place where it does: in a generic function (`x as T`) those of what it is
/// called with.
fn views(cx: &mut Ctx, uses: &[(DefId, AnyUses)]) -> FxHashMap<TyId, (usize, Span)> {
    let files: FxHashMap<_, &str> = (cx.modules.iter()).map(|m| (m.file, &*m.path)).collect();
    let place = |at: Span| (files.get(&at.file).map_or("", |p| *p).to_string(), at.lo);
    let (mut todo, mut generic, mut at) = (vec![], vec![], vec![]);
    for (d, u) in uses {
        for &(t, span) in &u.views {
            match cx.has_type_params(t) {
                true => {
                    generic.push((*d, t));
                    at.push(span);
                }
                false => todo.push((t, span)),
            }
        }
    }
    cx.rules.note_generic_conversions(!generic.is_empty());
    // A walk over the program: once, and only where there is one.
    let made = crate::any_iface_sites::instantiated_types(cx, generic);
    todo.extend(made.into_iter().map(|(i, t)| (t, at[i])));
    // From the last: the first in the source stays, whatever else the program has.
    todo.sort_by_cached_key(|(t, at)| std::cmp::Reverse((place(*at), cx.display(*t))));
    let (mut out, mut seen) = (FxHashMap::default(), FxHashSet::default());
    while let Some((t, span)) = todo.pop() {
        if !seen.insert(t) {
            continue;
        }
        let parts = match cx.union_members(t) {
            Some(members) => members,
            // What its fields hold is that object's too.
            None if cx.is_object_type(t) => {
                out.insert(t, (out.len(), span));
                fields_of(cx, t)
            }
            None if matches!(cx.ty.kind(t), TyKind::Adt(..) | TyKind::FnPtr { .. }) => continue,
            None => crate::types::children(cx.ty.kind(t)),
        };
        todo.extend(parts.into_iter().map(|t| (t, span)));
    }
    out
}

fn is_list(cx: &Ctx, t: TyId) -> bool {
    matches!(cx.ty.kind(t), TyKind::Array(_))
}

fn is_error(cx: &Ctx, t: TyId) -> bool {
    let t = cx.ty.opt_payload(t).unwrap_or(t);
    error_class(cx, t).is_some()
}

/// What the bodies of the program may run, found once for all of them.
struct Known<'a, 'm> {
    cx: &'a Ctx<'m>,
    finer: Option<&'a Finer>,
    types: Dynamics,
    /// The methods by the names of [`UNSAID`].
    unsaid: Vec<DefId>,
    /// Those and the accessors and methods that keys known only at run time may name, by whether
    /// a body reads, writes and calls by such.
    ways: FxHashMap<(bool, bool, bool), Vec<DefId>>,
}

impl Known<'_, '_> {
    fn any_dynamic(&mut self, tys: impl Iterator<Item = TyId>) -> bool {
        tys.into_iter().any(|t| self.types.has(self.cx, t))
    }

    fn runs(&mut self, hidden: &Hidden, way: (bool, bool, bool)) -> &[DefId] {
        let (cx, finer, unsaid) = (self.cx, self.finer, &self.unsaid);
        self.ways.entry(way).or_insert_with(|| {
            let mut all = may_run(cx, finer, hidden.by_any_key(cx, way).iter());
            all.extend(unsaid);
            all.sort_unstable();
            all.dedup();
            all
        })
    }
}

/// Which types of a program hold a dynamic value.
struct Dynamics {
    /// The object types that an `any` is converted to, in order, and where: a value of one may be any
    /// object.
    views: FxHashMap<TyId, (usize, Span)>,
    held: FxHashMap<TyId, bool>,
}

impl Dynamics {
    /// Is a value of type `t` an `any`, an `unknown`, an `object` or a `Function`, one seen as an
    /// object type, or does it hold one: in an array, an option, a map or a field of the
    /// program's own? What std's classes have inside is not looked at (for an `Error`'s cause:
    /// [`is_error`]).
    fn has(&mut self, cx: &Ctx, t: TyId) -> bool {
        if let Some(&known) = self.held.get(&t) {
            return known;
        }
        let found = self.look(cx, t, &mut FxHashSet::default());
        self.held.insert(t, found);
        found
    }

    fn look(&self, cx: &Ctx, t: TyId, seen: &mut FxHashSet<TyId>) -> bool {
        if cx.dynamic(t).is_some() || self.views.contains_key(&t) {
            return true;
        }
        seen.insert(t) && (held_in(cx, t).into_iter()).any(|x| self.look(cx, x, seen))
    }

    /// The first of the object types an `any` is converted to that values of the types `tys` are or hold;
    /// none where one of them is or holds a dynamic value.
    fn seen_as(&self, cx: &Ctx, tys: &FxHashSet<TyId>) -> Option<(TyId, Span)> {
        let mut first: Option<(usize, TyId, Span)> = None;
        let (mut seen, mut todo) = (FxHashSet::default(), Vec::from_iter(tys.iter().copied()));
        while let Some(t) = todo.pop() {
            if cx.dynamic(t).is_some() {
                return None;
            }
            if !seen.insert(t) {
                continue;
            }
            match self.views.get(&t) {
                Some(&(order, at)) if first.is_none_or(|f| order < f.0) => {
                    first = Some((order, t, at));
                }
                Some(_) => {}
                None => todo.extend(held_in(cx, t)),
            }
        }
        first.map(|(_, t, at)| (t, at))
    }
}

/// The types of what a value of type `t` holds, but for what std's classes have inside.
fn held_in(cx: &Ctx, t: TyId) -> Vec<TyId> {
    match cx.ty.kind(t) {
        TyKind::Array(x) | TyKind::Option(x, _) | TyKind::Shared(x) => vec![*x],
        TyKind::Map(k, v) | TyKind::Promise(k, v) | TyKind::Result(k, v) => vec![*k, *v],
        TyKind::Tuple(xs) => xs.clone(),
        TyKind::Adt(d, args) => {
            let own = (cx.adt(*d)).filter(|a| !cx.modules[a.module].is_std);
            let fields = own.into_iter().flat_map(|a| a.fields.iter().map(|f| f.ty));
            args.iter().copied().chain(fields).collect()
        }
        _ => vec![],
    }
}

// The encoding of a finished unit (`units::codec`): every field, so a new one fails to build.
crate::units::codec::structs! {
    AnyUses { members, named, called, reads, writes, calls, applies, views, to_std }
    GivenFns { by_field }
    Given { fns, unknown }
}
