//! Which casts of a value held as an `any` are of an object the program changes otherwise than by a
//! write to the variable cast (`raw.name = "b";`): through another name of it, in a function it is
//! given to, or where the value of the write is used (#8452). Such a cast is a view, as a copy would
//! keep the old values.
//!
//! A value is followed to the variables given it or a part of it (`const b = a`, `const i = a.in`,
//! `const r = a as Record<string, any>`, a closure's capture, and the hidden variable of `x = a.n =
//! 1`), into the parameter of a function of the program's it is given to, and to where that function
//! returns it. A change through a variable that the object may have got to, once it was cast, is one
//! of the object. One before the cast is none: what `normalize(a)` changes, the copy has. But what
//! that call leaves may change it later: an async function or a generator, which goes on after it, a
//! closure that keeps the object, and what the function returned.
//!
//! One that leaves them (in a field, an element, a call of a function value) or came from elsewhere
//! is changed where the program changes something that came from elsewhere, by the name of a field the
//! type has. An object of the program's that another is put in (`const b: any = [a]`, `b.x = a`) is as one
//! from elsewhere. So a value that is parsed, looked at, cast and only read stays a copy, which is read
//! faster, also where a function looks at it.

#[path = "called.rs"]
mod called;

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::Span;

use super::{looks, Sites, Var};
use crate::any_iface_sites::std_def;
use crate::defs::DefInfo;
use crate::hir::{
    Callee, Def, DefId, Expr, ExprKind as E, Intrinsic, LocalId, Pat, PatKind, TyId, TyKind,
};
use crate::record_traps::record_method;

/// A change the program makes through an `any` or a record: by the variable it is of (or of a part of
/// its value), and the key (`None`: known only when the program runs).
struct Change {
    of: Option<Var>,
    /// Is it of a part of the variable's value, or may it be?
    part: bool,
    key: Option<String>,
    at: Place,
}

/// Where something is done, with the function it is done in.
type Place = (DefId, Span);

/// The object a variable holds, or a part of it, goes to another: `to`. `call`: as the argument of
/// this call, whose function runs then. `part`: only a part of the object does.
struct Step {
    to: Var,
    call: Option<Place>,
    part: bool,
}

/// What a value is: that of a variable, or a part of it, and where the variable is read.
struct Of {
    var: Var,
    at: Span,
    part: bool,
}

/// Where the values held as `any` go, and what changes them (module docs).
#[derive(Default)]
pub(super) struct Flow {
    steps: FxHashMap<Var, Vec<Step>>,
    /// The steps the other way.
    from: FxHashMap<Var, Vec<Var>>,
    /// Those given a value made where they are, or none yet. The value of any other that is given none
    /// of another variable came from elsewhere.
    made: FxHashSet<Var>,
    came: FxHashSet<Var>,
    /// Those whose value goes elsewhere, and those of which a part does.
    goes: FxHashSet<Var>,
    parts: FxHashSet<Var>,
    /// Those whose value is given one that isn't made on the spot.
    filled: FxHashSet<Var>,
    /// The values that changes are of which no variable holds, each as a variable.
    unnamed: u32,
    /// The functions that run otherwise than by a call of their name: what they are given came from
    /// elsewhere.
    values: FxHashSet<DefId>,
    lent: called::Lent,
    changes: Vec<Change>,
    /// The variables cast, by the span of the value, each with the function it is cast in.
    cast: FxHashMap<Span, (Var, DefId)>,
    /// The casts of a record that no local variable holds, by the span of the value: those are looked at
    /// with the writes to the record itself (`super::order`).
    records: FxHashSet<Span>,
    /// The uses of variables that are none of these, by their spans.
    followed: FxHashSet<Span>,
}

impl Flow {
    fn step(&mut self, of: Var, to: Var, call: Option<Place>, part: bool) {
        let all = self.steps.entry(of).or_default();
        all.push(Step { to, call, part });
        self.from.entry(to).or_default().push(of);
    }
}

/// What function `d` returns, as a variable.
fn result(d: DefId) -> Var {
    (d, LocalId(u32::MAX))
}

/// Is `v` what a function returns?
fn is_result(v: Var) -> bool {
    v.1 == result(v.0).1
}

/// The functions of std's that change what they are given first: by the key given next.
const CHANGING: [&str; 16] = [
    "Reflect.set",
    "Reflect.deleteProperty",
    "Reflect.defineProperty",
    "anySetKey",
    "anySetSym",
    "anySetSymPlain",
    "anySetSymFault",
    "anyDeleteProxy",
    "anyDeleteSym",
    "anyDeleteSymFault",
    "anyDeleteSymChecked",
    "anyDeleteMember",
    "anyDeleteChecked",
    "anyDeleteCheckedProxy",
    "anyDeleteFault",
    "addedDefine",
];

/// Those that only read what they are given.
const READING: [&str; 8] = [
    "JSON.stringify",
    "console.log",
    "console.error",
    "Object.keys",
    "Object.values",
    "Object.entries",
    "Object.hasOwn",
    "Array.isArray",
];

/// What a call does with its arguments.
enum Does {
    /// Changes the first, at this key.
    Changes(Option<String>),
    Reads,
    Other,
}

impl Sites<'_, '_> {
    fn does(&self, callee: &Callee, args: &[Expr]) -> Does {
        let key = || args.get(1).and_then(looks::key);
        match callee {
            Callee::Intrinsic(Intrinsic::AnySet | Intrinsic::AnyDelete) => Does::Changes(key()),
            Callee::Def(d, _) if std_def(self.cx, *d) => {
                let Some(DefInfo::Fn(f)) = self.cx.info.get(d.0 as usize) else {
                    return Does::Other;
                };
                if let Some(m) = record_method(&f.name) {
                    return match m {
                        velt_common::std_key!(record_set)
                        | velt_common::std_key!(record_set_keyed)
                        | velt_common::std_key!(record_delete) => Does::Changes(key()),
                        velt_common::std_key!(record_extend) => Does::Changes(None),
                        _ => Does::Reads,
                    };
                }
                let own = f.name.rsplit("::").next().unwrap_or_default();
                match own {
                    _ if CHANGING.contains(&own) => Does::Changes(key()),
                    _ if READING.contains(&own) => Does::Reads,
                    _ => Does::Other,
                }
            }
            _ => Does::Other,
        }
    }

    /// The variable `e` is a value of, or of a part of it, also seen as a record. What a function of the
    /// program's returned is one too ([`called`]).
    fn of(&self, e: &Expr) -> Option<Of> {
        let mut e = e;
        // What a promise gives is what the function returned, and a value that is one the promise.
        loop {
            e = match &e.kind {
                E::Await(of) => of,
                E::Block(b) => b.value.as_ref()?,
                E::Call {
                    callee: Callee::Intrinsic(Intrinsic::AnyPromise),
                    args,
                } => args.first()?,
                _ => break,
            };
        }
        while let E::Call {
            callee: Callee::Intrinsic(Intrinsic::AnyTo),
            args,
        } = &e.kind
        {
            // Another type is a cast of its own ([`super::held`]).
            let to = self.cx.present(e.ty);
            if !looks::gives_dynamic(self.cx, to) {
                self.cx.view_record(to)?;
            }
            e = args.first()?;
        }
        // A record as an `any` is the record.
        if let E::ToDyn { expr, .. } = &e.kind {
            self.cx.view_record(expr.ty)?;
            e = expr;
        }
        if let Some((l, at, keys)) = looks::path(self.cx, e) {
            let (var, part) = ((self.f, l), !keys.is_empty());
            return Some(Of { var, at, part });
        }
        let mut part = false;
        loop {
            e = match &e.kind {
                E::WrapSome(x) | E::UnwrapSome(x, _) | E::Await(x) => x,
                E::Block(b) => b.value.as_ref()?,
                E::Call {
                    callee: Callee::Intrinsic(Intrinsic::Share | Intrinsic::AnyPromise),
                    args,
                } => args.first()?,
                E::Call {
                    callee: Callee::Intrinsic(Intrinsic::AnyTo),
                    args,
                } if looks::gives_dynamic(self.cx, e.ty) => args.first()?,
                _ => match looks::member(self.cx, e) {
                    Some((base, _)) => {
                        part = true;
                        base
                    }
                    None => break,
                },
            };
        }
        let var = self.called(e)?;
        Some(Of {
            var,
            at: e.span,
            part,
        })
    }

    /// Is `e` a record, also as an `any`, and none that a dynamic value is seen as?
    fn is_own_record(&self, e: &Expr) -> bool {
        match &e.kind {
            E::ToDyn { expr, .. } => self.is_own_record(expr),
            E::Call {
                callee: Callee::Intrinsic(Intrinsic::Share),
                args,
            } => args.iter().all(|x| self.is_own_record(x)),
            E::Global(d) => {
                let init = match (
                    self.cx.defs.get(d.0 as usize),
                    self.cx.info.get(d.0 as usize),
                ) {
                    (Some(Some(Def::Global(g))), _) => Some(&g.init),
                    (_, Some(DefInfo::Global(g))) => g.init.as_ref(),
                    _ => None,
                };
                let to = |c: &Callee| matches!(c, Callee::Intrinsic(Intrinsic::AnyTo));
                let seen = |x: &Expr| matches!(&x.kind, E::Call { callee, .. } if to(callee));
                self.cx.view_record(e.ty).is_some() && !init.is_some_and(seen)
            }
            E::Call {
                callee: Callee::Def(..),
                ..
            } => self.cx.view_record(e.ty).is_some(),
            _ => false,
        }
    }

    /// Variable `v` is given `value`.
    pub(super) fn flows(&mut self, v: Var, value: &Expr) {
        let holds = |t: TyId| self.cx.dynamic(t).is_some() || self.cx.view_record(t).is_some();
        if !holds(looks::given(self.cx, value.ty)) {
            return;
        }
        if let Some(of) = self.of(value) {
            self.flow.step(of.var, v, None, of.part);
            self.flow.followed.insert(of.at);
            return;
        }
        // `a ?? null`, `c ? a : b`: one of them.
        match &value.kind {
            E::WrapSome(x) | E::UnwrapSome(x, _) => return self.flows(v, x),
            E::Call {
                callee: Callee::Intrinsic(Intrinsic::AnyTo),
                args,
            } if looks::gives_dynamic(self.cx, value.ty) => {
                return args.iter().for_each(|x| self.flows(v, x))
            }
            E::Block(b) if b.value.is_some() => {
                return b.value.iter().for_each(|x| self.flows(v, x))
            }
            E::If { then, els, .. } => {
                self.flows(v, then);
                return self.flows(v, els);
            }
            E::Match { arms, .. } => return arms.iter().for_each(|a| self.flows(v, &a.body)),
            _ => {}
        }
        if !self.is_fresh(value) && self.holds_others(value) {
            self.flow.filled.insert(v);
        }
        let made = match &value.kind {
            E::ToDyn { expr, .. } => self.cx.dynamic(expr.ty).is_none(),
            E::Lit(_) => true,
            _ => self.cx.view_record(self.cx.present(value.ty)).is_some(),
        };
        match made || self.is_fresh(value) {
            true => self.flow.made.insert(v),
            false => self.flow.came.insert(v),
        };
    }

    /// Is a value that isn't made on the spot, and may be or hold an object, a part of `e`?
    fn holds_others(&self, e: &Expr) -> bool {
        match &e.kind {
            E::Lit(_) | E::ConstArray(_) => false,
            E::WrapSome(x) | E::ToDyn { expr: x, .. } => self.holds_others(x),
            E::AdtLit {
                fields: all,
                spread: None,
                ..
            }
            | E::ArrayLit(all)
            | E::Tuple(all)
            | E::New { args: all, .. }
            | E::Variant { args: all, .. } => all.iter().any(|x| self.holds_others(x)),
            // What std makes is of what it is given.
            E::Call {
                callee: Callee::Def(d, _),
                args,
            } if std_def(self.cx, *d) => args.iter().any(|x| self.holds_others(x)),
            _ => self.holds_objects(e.ty),
        }
    }

    /// May a value of type `t` be or hold an object? (A function that keeps one runs as such.)
    fn holds_objects(&self, t: TyId) -> bool {
        match self.cx.ty.kind(t) {
            TyKind::Int(_)
            | TyKind::Float(_)
            | TyKind::Bool
            | TyKind::Str
            | TyKind::Unit
            | TyKind::Never
            | TyKind::Literal(_)
            | TyKind::Symbol
            | TyKind::FnPtr { .. }
            | TyKind::Closure(_) => false,
            TyKind::Array(x) | TyKind::Option(x, _) => self.holds_objects(*x),
            TyKind::Tuple(all) => all.iter().any(|x| self.holds_objects(*x)),
            _ => true,
        }
    }

    /// Variable `v` is declared without a value.
    pub(super) fn starts_empty(&mut self, v: Var) {
        self.flow.made.insert(v);
    }

    /// The function being read returns `value`.
    pub(super) fn returns(&mut self, value: &Expr) {
        // (A call is followed by what it gives only where that is dynamic.)
        if !looks::gives_dynamic(self.cx, value.ty) {
            self.flow.goes.insert(result(self.f));
        }
        self.flows(result(self.f), value);
    }

    /// Notes what `e` does with the variables in it, before its parts are looked at.
    pub(super) fn note_flow(&mut self, e: &Expr) {
        self.note_parts(e);
        self.note_calls(e);
    }

    fn note_parts(&mut self, e: &Expr) {
        match &e.kind {
            E::Call {
                callee: Callee::Intrinsic(Intrinsic::AnyTo),
                args,
            } if !looks::gives_dynamic(self.cx, e.ty) => {
                let value = args.first();
                let of = value.and_then(|v| Some((v.span, self.of(v)?)));
                self.flow.followed.extend(of.iter().map(|o| o.1.at));
                let of = of.map(|(at, o)| (at, (o.var, self.f)));
                let record = value.filter(|v| of.is_none() && self.is_own_record(v));
                self.flow.records.extend(record.map(|v| v.span));
                self.flow.cast.extend(of);
            }
            E::Call {
                callee: Callee::Def(d, _),
                args,
            } if !std_def(self.cx, *d) => {
                let Some(Some(Def::Fn(f))) = self.cx.defs.get(d.0 as usize) else {
                    return;
                };
                // (A closure's captures come first.)
                let own = f.params.iter().skip(f.captures.len());
                for (arg, p) in args.iter().zip(own) {
                    if let Some(of) = self.of(arg) {
                        let call = Some((self.f, e.span));
                        self.flow.step(of.var, (*d, p.local), call, of.part);
                        self.flow.followed.insert(of.at);
                    } else if self.cx.dynamic(arg.ty).is_some() {
                        self.flows((*d, p.local), arg);
                    }
                }
            }
            E::FnRef(d, _) | E::Closure(d) => _ = self.flow.values.insert(*d),
            E::Call { callee, args } => match self.does(callee, args) {
                Does::Changes(key) => {
                    let of = args.first().and_then(|o| self.of(o));
                    self.flow.followed.extend(of.iter().map(|o| o.at));
                    let at = (self.f, e.span);
                    // (Of a value no variable holds only where it came from is known.)
                    let part = of.as_ref().is_none_or(|o| o.part);
                    let of = of.map(|o| o.var).or_else(|| {
                        // (The places from the top, below a function's result.)
                        self.flow.unnamed += 1;
                        let v = (self.f, LocalId(u32::MAX - self.flow.unnamed));
                        self.flows(v, args.first()?);
                        Some(v)
                    });
                    if let (Some(v), true) = (of, args.iter().skip(1).any(|a| self.holds_others(a)))
                    {
                        self.flow.filled.insert(v);
                    }
                    self.flow.changes.push(Change { of, part, key, at });
                }
                Does::Reads => {
                    let read: Vec<Span> = (args.iter().filter_map(|a| self.of(a)))
                        .map(|o| o.at)
                        .collect();
                    self.flow.followed.extend(read);
                }
                Does::Other if looks::tests(callee) => {
                    let tested: Vec<Span> = (args.iter().filter_map(|a| self.of(a)))
                        .map(|o| o.at)
                        .collect();
                    self.flow.followed.extend(tested);
                }
                Does::Other => {}
            },
            E::Match { scrutinee, arms } => {
                let mut bound = vec![];
                arms.iter().for_each(|a| bindings(&a.pat, &mut bound));
                for l in bound {
                    self.flows((self.f, l), scrutinee);
                }
            }
            E::Assign { place, value } => {
                if let E::Local(l, _) = &place.kind {
                    self.flows((self.f, *l), value);
                    self.flow.followed.insert(place.span);
                }
            }
            _ => {}
        }
    }

    /// Variable `v` is read at `at`, for no more than a test or a conversion where `small`; only a part
    /// of it where `part`.
    pub(super) fn note_use(&mut self, v: Var, at: Span, small: bool, part: bool) {
        if !small && !self.flow.followed.contains(&at) {
            match part {
                true => self.flow.parts.insert(v),
                false => self.flow.goes.insert(v),
            };
        }
    }

    /// The types cast to, each with the keys of the changes that may be of the object cast once it was
    /// (module docs).
    pub(super) fn changed_casts(&mut self) -> FxHashMap<TyId, FxHashSet<String>> {
        let mut out: FxHashMap<TyId, FxHashSet<String>> = FxHashMap::default();
        if self.flow.changes.is_empty() {
            return out;
        }
        let inner: Vec<(Var, Var)> = (self.captured.iter())
            .flat_map(|(v, all)| all.iter().map(move |i| (*v, *i)))
            .collect();
        for (a, b) in inner {
            self.flow.step(a, b, None, false);
            self.flow.step(b, a, None, false);
        }
        let values = std::mem::take(&mut self.flow.values);
        let run = |d: &DefId| match self.cx.defs.get(d.0 as usize) {
            Some(Some(Def::Fn(f))) => Some((*d, f)),
            _ => None,
        };
        // (A method may be called through its class's table, or an interface's.)
        let methods = (self.cx.defs.iter().enumerate())
            .filter(|(_, f)| matches!(f, Some(Def::Fn(f)) if f.self_ty.is_some()))
            .map(|(i, _)| DefId(i as u32))
            .filter(|d| !std_def(self.cx, *d))
            .collect::<Vec<_>>();
        let given: Vec<Var> = (values.iter().chain(&methods))
            .filter_map(&run)
            .flat_map(|(d, f)| {
                let own = f.params.iter().skip(f.captures.len());
                own.map(move |p| (d, p.local))
            })
            .collect();
        self.flow.came.extend(given);
        self.calls_by_value(&values, &methods);
        // Any other function runs where the program calls it by its name, with what that call gives; one
        // it never calls doesn't.
        let named: Vec<Var> = (self.cx.defs.iter().enumerate())
            .filter(|(i, _)| !values.contains(&DefId(*i as u32)))
            .filter_map(|(i, f)| match f {
                Some(Def::Fn(f)) if f.self_ty.is_none() => Some((DefId(i as u32), f)),
                _ => None,
            })
            .filter(|(d, _)| !std_def(self.cx, *d))
            .flat_map(|(d, f)| f.params.iter().map(move |p| (d, p.local)))
            .collect();
        self.flow.made.extend(named);
        let flow = &self.flow;
        // (What a loop or a pattern binds, say: nothing tells where its value is from.)
        let unknown = (flow.changes.iter().filter_map(|c| c.of))
            .chain(flow.cast.values().map(|c| c.0))
            .chain(flow.steps.keys().copied())
            .filter(|v| !flow.made.contains(v) && !flow.from.contains_key(v));
        let next = |v: Var| (flow.steps.get(&v).into_iter().flatten()).map(|s| s.to);
        let came = reach(unknown.chain(flow.came.iter().copied()), next);
        let back = |v: Var| flow.from.get(&v).into_iter().flatten().copied();
        let goes = reach(flow.goes.iter().chain(&flow.parts).copied(), back);
        // What is put in an object, or may be where it goes, came from elsewhere.
        let filled = reach(flow.filled.iter().copied(), back);
        let brought = reach(came.into_iter().chain(filled), next);
        // Of one of which only a part goes, no more is changed elsewhere.
        let whole = |from: Var, to: Var| {
            let steps = flow.steps.get(&from).into_iter().flatten();
            steps.into_iter().any(|s| s.to == to && !s.part)
        };
        let given = reach(flow.goes.iter().copied(), |v| {
            back(v).filter(move |from| whole(*from, v))
        });
        let parts = (goes.iter())
            .flat_map(|v| flow.steps.get(v).into_iter().flatten())
            .filter(|s| s.part)
            .map(|s| s.to);
        let given = reach(brought.iter().copied().chain(given).chain(parts), next);
        let came = reach(brought.iter().copied().chain(goes.iter().copied()), next);
        // What a call leaves that may change what it was given after it (module docs).
        let inner: FxHashSet<Var> = self.captured.values().flatten().copied().collect();
        let lasts = |v: &Var| {
            is_result(*v)
                || self.captured.contains_key(v)
                || inner.contains(v)
                || run(&v.0).is_some_and(|(_, f)| f.is_async || f.is_generator)
        };
        let mut left: FxHashMap<Var, Vec<Var>> = FxHashMap::default();
        for (at, to, _) in self.casts.iter().filter(|c| !flow.records.contains(&c.0)) {
            let cast = flow.cast.get(at).copied();
            let of = cast.map(|c| c.0);
            let origins = reach(of.into_iter(), back);
            let elsewhere = of.is_none_or(|v| came.contains(&v))
                || origins.iter().any(|v| goes.contains(v) || came.contains(v));
            // What other functions gave may be the same object each time this one runs; what it has in a
            // variable of its own is another. Of that one, what came before the cast is in the copy.
            let own = cast.filter(|(v, f)| {
                let outlives = |o: &Var| {
                    is_result(*o) || brought.contains(o) || o.0 != *f && !inner.contains(o)
                };
                v.0 == *f && !is_result(*v) && !origins.iter().any(outlives)
            });
            // Each call made it, and only handed it back.
            let handed = cast.filter(|_| own.is_none() && !elsewhere);
            if handed.is_some_and(|(_, f)| self.only_hands_back(f, &origins, &next, &lasts)) {
                continue;
            }
            let after = |s: Place| own.is_none_or(|(v, f)| f != s.0 || self.is_after(v, *at, s.1));
            let reached = reach(origins.iter().copied(), |v| {
                let mut to = vec![];
                for s in flow.steps.get(&v).into_iter().flatten() {
                    if s.call.is_none_or(after) {
                        to.push(s.to);
                        continue;
                    }
                    let left = left.entry(s.to).or_insert_with(|| {
                        let all = reach(std::iter::once(s.to), next);
                        all.into_iter().filter(|v| lasts(v)).collect()
                    });
                    to.extend(left.iter().copied());
                }
                to.into_iter()
            });
            for c in &flow.changes {
                let may = match c.of {
                    Some(v) if reached.contains(&v) && after(c.at) => true,
                    Some(v) => {
                        let from = if c.part { &came } else { &given };
                        elsewhere && from.contains(&v) && !origins.contains(&v)
                    }
                    None => elsewhere,
                };
                if may {
                    let key = c.key.clone().unwrap_or_default();
                    out.entry(*to).or_default().insert(key);
                }
            }
        }
        out
    }
}

/// The variables pattern `p` binds to the value matched, or to a part of it.
fn bindings(p: &Pat, out: &mut Vec<LocalId>) {
    match &p.kind {
        PatKind::Binding(l, _) => out.push(*l),
        PatKind::Some(x) => bindings(x, out),
        PatKind::Variant { args: all, .. } | PatKind::Tuple(all) | PatKind::Or(all) => {
            all.iter().for_each(|x| bindings(x, out))
        }
        PatKind::Adt { fields } => fields.iter().for_each(|(_, x)| bindings(x, out)),
        PatKind::Array { elems, rest } => {
            elems.iter().for_each(|x| bindings(x, out));
            out.extend(rest);
        }
        PatKind::Wildcard | PatKind::Lit(_) | PatKind::None | PatKind::InstanceOf(_) => {}
    }
}

impl Sites<'_, '_> {
    /// Was the object whose variables are `origins`, cast in function `f`, made by functions that have
    /// returned, and left nowhere else: in a closure, or with a call that goes on?
    fn only_hands_back<I: Iterator<Item = Var>>(
        &self,
        f: DefId,
        origins: &FxHashSet<Var>,
        next: impl Fn(Var) -> I,
        lasts: impl Fn(&Var) -> bool,
    ) -> bool {
        let is_local = |v: &&Var| !is_result(**v);
        let mut locals = origins.iter().filter(is_local);
        if locals.any(|v| v.0 == f || self.captured.contains_key(v)) {
            return false;
        }
        let calls = |v: &Var| {
            let steps = self.flow.steps.get(v).into_iter().flatten();
            steps.filter(|s| s.call.is_some()).map(|s| s.to)
        };
        let given = reach(origins.iter().flat_map(calls), next);
        !given.iter().any(|v| lasts(v) && !is_result(*v))
    }
}

/// `start`, and what `next` gives of each, and so on.
fn reach<I: Iterator<Item = Var>>(
    start: impl Iterator<Item = Var>,
    mut next: impl FnMut(Var) -> I,
) -> FxHashSet<Var> {
    let mut todo: Vec<Var> = start.collect();
    let mut out: FxHashSet<Var> = todo.iter().copied().collect();
    while let Some(v) = todo.pop() {
        todo.extend(next(v).filter(|n| out.insert(*n)));
    }
    out
}
