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

use super::facts::Facts;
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
    /// The types it converts an `any` to: a value of an object type is the object the `any` held.
    views: Vec<TyId>,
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
            (I::AnyTo, _) => self.views.push(e.ty),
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
        self.views.iter().for_each(|t| f(*t));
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

/// Adds to the `facts` of the program's bodies what their `uses` of an `any` may run.
pub(super) fn note_any_uses(
    cx: &mut Ctx,
    hidden: &Hidden,
    (uses, given): (Vec<(DefId, AnyUses)>, GivenFns),
    facts: &mut FxHashMap<DefId, Facts>,
) {
    let Some(any) = cx.any_type() else {
        return;
    };
    let views = uses.iter().flat_map(|(_, u)| u.views.iter().copied());
    let views = views.filter(|&t| cx.is_object_type(t)).collect();
    let types = Dynamics {
        views,
        held: FxHashMap::default(),
    };
    let mut known = Known {
        cx,
        types,
        unsaid: UNSAID
            .iter()
            .flat_map(|n| hidden.named(cx, n))
            .copied()
            .collect(),
        ways: FxHashMap::default(),
    };
    for (d, u) in uses {
        let Some(f) = facts.get_mut(&d) else {
            continue;
        };
        let mut names: Vec<&str> = u.called.iter().map(String::as_str).collect();
        if known.any_dynamic(f.tys.iter().copied()) {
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
            f.runs(
                hidden
                    .named(known.cx, crate::hooks::INSPECT)
                    .iter()
                    .copied(),
            );
        }
        f.runs(u.members);
        let mut unknown = u.applies;
        for of in names.iter().filter_map(|n| given.by_field.get(*n)) {
            f.runs(of.fns.iter().copied());
            unknown |= of.unknown;
        }
        if unknown {
            f.call_unknown();
        }
    }
}

fn is_error(cx: &Ctx, t: TyId) -> bool {
    let t = cx.ty.opt_payload(t).unwrap_or(t);
    error_class(cx, t).is_some()
}

/// What the bodies of the program may run, found once for all of them.
struct Known<'a, 'm> {
    cx: &'a Ctx<'m>,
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
        let (cx, unsaid) = (self.cx, &self.unsaid);
        self.ways.entry(way).or_insert_with(|| {
            let mut all = hidden.by_any_key(cx, way);
            all.extend(unsaid);
            all.sort_unstable();
            all.dedup();
            all
        })
    }
}

/// Which types of a program hold a dynamic value.
struct Dynamics {
    /// The object types that an `any` is converted to: a value of one may be any object.
    views: FxHashSet<TyId>,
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
        if cx.dynamic(t).is_some() || self.views.contains(&t) {
            return true;
        }
        if !seen.insert(t) {
            return false;
        }
        let mut any_of = |ts: &[TyId]| ts.iter().any(|&x| self.look(cx, x, seen));
        match cx.ty.kind(t) {
            TyKind::Array(x) | TyKind::Option(x, _) | TyKind::Shared(x) => any_of(&[*x]),
            TyKind::Map(k, v) | TyKind::Promise(k, v) | TyKind::Result(k, v) => any_of(&[*k, *v]),
            TyKind::Tuple(xs) => any_of(xs),
            TyKind::Adt(d, args) => {
                let own = (cx.adt(*d)).filter(|a| !cx.modules[a.module].is_std);
                any_of(args) || own.is_some_and(|a| a.fields.iter().any(|f| any_of(&[f.ty])))
            }
            _ => false,
        }
    }
}

// The encoding of a finished unit (`units::codec`): every field, so a new one fails to build.
crate::units::codec::structs! {
    AnyUses { members, named, called, reads, writes, calls, applies, views, to_std }
    GivenFns { by_field }
    Given { fns, unknown }
}
