//! What a callback given to a call beside a captured value may be handed of it: which of its
//! parameters stand for that value (`super::changes`). `users.forEach((u) => { u.visits++; })`
//! hands `u` from `users`; `app.use((req) => { … })`, whose app only keeps the function, hands it
//! no part of the app: no value the app holds is a `Request`. The types say it:
//!
//! - a parameter whose type a value the captured one holds may have is that value;
//! - one whose own value may hold such a one (a context with the app in a field) is a new value
//!   that holds it: its own fields are the callback's to change, what it holds isn't;
//! - any other isn't reached.
//!
//! What a function type takes, returns and throws is not held by the function; what the closures
//! the program makes as one captured is. A dynamic value (`any`) may be what the program converts
//! to one, and a typed parameter gets it when the program converts one to such a type.

use std::cell::{OnceCell, RefCell};
use std::rc::Rc;

use rustc_hash::{FxHashMap, FxHashSet};

use crate::ctx::Ctx;
use crate::defs::FnKind;
use crate::hir::{Def, DefId, TyId, TyKind};

use super::changes::Memo;
use super::held_types::held_types;
use super::holds::captured;
use super::reach::{is_part, plain};
use super::targets::Literals;
use super::types;
use super::values;
use super::worker_uses::{Code, Uses, Way};

/// Is a callback's parameter of type `param` handed what a value of type `root` holds: `Some(true)`,
/// it may be such a value itself, `Some(false)`, a new one that may hold one; `None`: neither.
pub(super) fn handed(cx: &mut Ctx, root: TyId, param: TyId, memo: &mut Memo) -> Option<bool> {
    if memo.exact {
        return Some(is_part(cx, param, root, memo));
    }
    if let Some(&known) = memo.types.handed.borrow().get(&(root, param)) {
        return known;
    }
    let unknown = memo.types.unknown.get();
    let found = handed_of(cx, root, param, memo);
    if memo.types.unknown.get() == unknown {
        (memo.types.handed.borrow_mut()).insert((root, param), found);
    }
    found
}

fn handed_of(cx: &mut Ctx, root: TyId, param: TyId, memo: &mut Memo) -> Option<bool> {
    let Some(from) = data(cx, root, true, memo) else {
        return Some(true);
    };
    let (from, param) = (from.clone(), values::strip(cx, param));
    if open(cx, param) || from.iter().any(|&t| related(cx, t, param, 0)) {
        return Some(true);
    }
    let Some(holds) = data(cx, param, false, memo) else {
        return Some(false);
    };
    let mut both = holds.iter();
    let typed = both.any(|&h| from.iter().any(|&t| related(cx, t, h, 0)));
    (typed || (has_dynamic(cx, root, memo) && has_dynamic(cx, param, memo))).then_some(false)
}

/// May a value of type `param` be or hold what one of type `root` is, or a value of a type of the
/// program that one of `root` holds? Of std's types and arrays of plain values (`string[]`) both
/// may hold one with nothing in common, so they say nothing.
pub(super) fn shares_own(cx: &mut Ctx, root: TyId, param: TyId) -> bool {
    shares(cx, root, param, true)
}

/// What [`shares`] found of the program's types, once for all of one pass.
#[derive(Clone, Default)]
pub(in crate::ownership) struct Shares {
    known: RefCell<FxHashMap<(TyId, TyId, bool), bool>>,
    parts: RefCell<FxHashMap<TyId, Rc<Vec<TyId>>>>,
    /// The parts of all that the program converts to a dynamic value.
    converted: OnceCell<Rc<Vec<TyId>>>,
}

/// [`shares_own`]; not `only_own`: of any type.
fn shares(cx: &mut Ctx, root: TyId, param: TyId, only_own: bool) -> bool {
    let (root, param) = (values::strip(cx, root), values::strip(cx, param));
    if open(cx, root) || open(cx, param) {
        return true;
    }
    let key = (root, param, only_own);
    if let Some(&known) = cx.local_async.shares.known.borrow().get(&key) {
        return known;
    }
    let found = shares_part(cx, key);
    cx.local_async.shares.known.borrow_mut().insert(key, found);
    found
}

fn shares_part(cx: &mut Ctx, (root, param, only_own): (TyId, TyId, bool)) -> bool {
    let own: Vec<TyId> = (parts(cx, root).iter().copied())
        .filter(|&t| {
            !only_own
                || t == root
                || matches!(cx.ty.kind(t), TyKind::Adt(d, _) if cx.adt(*d).is_some_and(|a| !cx.modules[a.module].is_std))
        })
        .collect();
    let typed = |cx: &Ctx, held: &[TyId]| {
        let mut held = held.iter().filter(|&&t| cx.dynamic(t).is_none());
        held.any(|&t| own.iter().any(|&o| related(cx, o, t, 0)))
    };
    let held = parts(cx, param);
    if typed(cx, &held) {
        return true;
    }
    // A dynamic value in it is one the program made of a value of its own.
    if !held.iter().any(|&t| cx.dynamic(t).is_some()) {
        return false;
    }
    let made = converted_parts(cx);
    typed(cx, &made)
}

/// The types of the values that a dynamic value the program made is or holds.
fn converted_parts(cx: &mut Ctx) -> Rc<Vec<TyId>> {
    if let Some(known) = cx.local_async.shares.converted.get() {
        return known.clone();
    }
    let made = cx.local_async.dynamic(cx).converted.clone();
    let mut all: Vec<TyId> = vec![];
    for t in made {
        all.extend(parts(cx, t).iter());
    }
    all.sort_unstable_by_key(|t| t.0);
    all.dedup();
    let all = Rc::new(all);
    let _ = cx.local_async.shares.converted.set(all.clone());
    all
}

/// Is function `g` given nothing, and is what it and the functions it captured captured no part of a
/// value of type `root`? What it makes and calls is given none of that value then, unless a module
/// variable holds it.
pub(super) fn apart(cx: &mut Ctx, lits: &Literals, g: DefId, root: TyId) -> bool {
    match &cx.defs[g.0 as usize] {
        Some(Def::Fn(f)) if f.params.len() == f.captures.len() => {}
        _ => return false,
    }
    let mut seen: FxHashSet<DefId> = FxHashSet::default();
    let mut work = vec![g];
    while let Some(k) = work.pop() {
        if !seen.insert(k) {
            continue;
        }
        if !holds_none(cx, k, root) {
            return false;
        }
        match captured_fns(cx, lits, k) {
            Some(fns) => work.extend(fns),
            None => return false,
        }
    }
    true
}

/// Has `g`, a function that is only kept, no part of a value of type `root`: neither captured nor
/// given by a call later on ([`shares_own`])? What a function it captured has is asked where that one
/// is made.
pub(super) fn has_none(cx: &mut Ctx, uses: &Uses, g: DefId, root: TyId) -> bool {
    let own: Vec<TyId> = match &cx.defs[g.0 as usize] {
        Some(Def::Fn(f)) => (f.params.iter().skip(f.captures.len()))
            .map(|p| p.ty)
            .collect(),
        _ => return false,
    };
    (own.is_empty() || (uses.of(Code::Fn(g)).iter()).all(|u| u.way == Way::Value))
        && !own.into_iter().any(|t| shares_own(cx, root, t))
        && holds_none(cx, g, root)
}

/// Is nothing that `g` captured a part of a value of type `root`, but for functions? What a function
/// in the value captured is a variable of its own.
fn holds_none(cx: &mut Ctx, g: DefId, root: TyId) -> bool {
    let held: Vec<TyId> = match &cx.defs[g.0 as usize] {
        Some(Def::Fn(f)) => captured(f).collect(),
        _ => return false,
    };
    (held.into_iter()).all(|t| types::fn_like(cx, t) || !shares(cx, root, t, false))
}

/// The functions that `g` captured, where the code says which they are.
fn captured_fns(cx: &Ctx, lits: &Literals, g: DefId) -> Option<Vec<DefId>> {
    let Some(Def::Fn(f)) = &cx.defs[g.0 as usize] else {
        return None;
    };
    let mut out = vec![];
    for c in &f.captures {
        if !types::fn_like(cx, f.body.locals[c.inner.0 as usize].ty) {
            continue;
        }
        // The body that declares it: one between captured it too.
        let (mut of, mut l) = (g, c.outer);
        let block = loop {
            of = *lits.made_in.get(&of)?;
            let Some(Def::Fn(p)) = &cx.defs[of.0 as usize] else {
                return None;
            };
            match p.captures.iter().find(|x| x.inner == l) {
                Some(x) => l = x.outer,
                None => break &p.body.block,
            }
        };
        out.extend(super::traced::fns_in(cx, l, block)?);
    }
    Some(out)
}

/// Does function `g` change something it is given or captured that may be, or hold, a part of a
/// value of type `root`?
pub(super) fn may_change(cx: &mut Ctx, g: DefId, root: TyId, uses: &Uses, memo: &mut Memo) -> bool {
    let i = cx.fn_info(g);
    let (params, captures) = (i.modified_params, i.modified_captures);
    if params | captures == 0 {
        return false;
    }
    let Some(Def::Fn(f)) = &cx.defs[g.0 as usize] else {
        return true;
    };
    let own: Vec<TyId> = (f.params.iter().skip(f.captures.len()))
        .map(|p| p.ty)
        .collect();
    let held: Vec<TyId> = captured(f).collect();
    if own.len() > 64 || held.len() > 64 {
        return true;
    }
    let of = |ts: &[TyId], bits: u64| -> Vec<TyId> {
        (ts.iter().enumerate())
            .filter(|(i, _)| bits & (1 << i) != 0)
            .map(|(_, &t)| t)
            .collect()
    };
    let has = |cx: &mut Ctx, t: TyId| !types::fn_like(cx, t) && shares(cx, root, t, false);
    let changed = of(&held, captures);
    if changed.iter().any(|&t| has(cx, t)) {
        return true;
    }
    // One only kept is given something by a call later on: of what the variable holds itself, as
    // what a function in it captured is a variable of its own.
    let kept = (uses.of(Code::Fn(g)).iter()).all(|u| u.way == Way::Value);
    let given = |cx: &mut Ctx, t: TyId, memo: &mut Memo| match kept {
        true => shares_own(cx, root, t),
        false => types::fn_like(cx, t) || handed(cx, root, t, memo).is_some(),
    };
    // A function it captured changes what that one captured, which is asked of it, and what this
    // one gives it.
    if changed.iter().any(|&t| types::fn_like(cx, t))
        && (held.iter().any(|&t| has(cx, t)) || own.iter().any(|&t| given(cx, t, memo)))
    {
        return true;
    }
    of(&own, params).into_iter().any(|t| given(cx, t, memo))
}

/// The types of the values one of type `t` is or holds, those that hold no reference and those of a
/// type parameter left out. What a function captured isn't followed.
fn parts(cx: &mut Ctx, t: TyId) -> Rc<Vec<TyId>> {
    if let Some(known) = cx.local_async.shares.parts.borrow().get(&t) {
        return known.clone();
    }
    let mut seen: FxHashSet<TyId> = FxHashSet::default();
    let mut work = vec![t];
    let mut out = vec![];
    while let Some(x) = work.pop() {
        let x = values::strip(cx, x);
        if plain(cx, x) || matches!(cx.ty.kind(x), TyKind::Param(_)) || !seen.insert(x) {
            continue;
        }
        out.push(x);
        match cx.ty.kind(x).clone() {
            TyKind::Adt(d, args) => {
                work.extend(types::adt_parts(cx, d, &args));
                if cx.std_class(d, &["WeakRef", "Generator", "AsyncGenerator"]) {
                    work.extend(args);
                }
            }
            TyKind::Dyn(iface, _) => {
                let of = cx.impls.iter().filter(|i| i.iface == iface);
                work.extend(of.map(|i| i.ty));
            }
            TyKind::FnPtr { .. } | TyKind::Closure(_) => drop(out.pop()),
            k => work.extend(crate::types::contents(&k)),
        }
    }
    let out = Rc::new(out);
    cx.local_async
        .shares
        .parts
        .borrow_mut()
        .insert(t, out.clone());
    out
}

/// Does a value of type `t` hold a dynamic one?
fn has_dynamic(cx: &mut Ctx, t: TyId, memo: &mut Memo) -> bool {
    let held = held_types(cx, t, memo);
    held.types.iter().any(|&t| cx.dynamic(t).is_some())
}

/// The types of what a dynamic value may hold that can change; with `out`, of what the program
/// gets out of one again: a value of another type stays behind the `any`, where every use of it
/// is one of the dynamic value.
fn dynamic_data(cx: &mut Ctx, out: bool, memo: &mut Memo) -> Vec<TyId> {
    let known = cx.local_async.dynamic(cx);
    if !out {
        return known.converted.clone();
    }
    if known.extracted.is_empty() {
        return vec![];
    }
    if let Some(t) = known.taken.get() {
        return t.clone();
    }
    let unknown = memo.types.unknown.get();
    let mut all: Vec<TyId> = vec![];
    for &t in &known.converted {
        match data(cx, t, false, memo) {
            Some(d) => all.extend(d.iter().copied()),
            None => all.push(t),
        }
    }
    all.sort_unstable_by_key(|t| t.0);
    all.dedup();
    // Of a base class, only the class it is taken out as: an `IoError` of the `Error`s.
    let mut out: Vec<TyId> = vec![];
    for t in all {
        let of = (known.extracted.iter()).filter(|&&e| related(cx, t, e, 0));
        out.extend(of.map(|&e| if below(cx, e, t) { e } else { t }));
    }
    let mut all = out;
    all.sort_unstable_by_key(|t| t.0);
    all.dedup();
    if memo.types.unknown.get() == unknown {
        let _ = known.taken.set(all.clone());
    }
    all
}

fn open(cx: &Ctx, t: TyId) -> bool {
    matches!(cx.ty.kind(t), TyKind::Param(_)) || cx.dynamic(t).is_some()
}

/// The types of the values a value of type `t` may be or hold that can change, or `None`: any.
/// `out`: of a dynamic value it holds, only what the program converts back ([`dynamic_data`]).
fn data(cx: &mut Ctx, t: TyId, out: bool, memo: &mut Memo) -> Option<Rc<Vec<TyId>>> {
    if let Some(d) = memo.types.data.borrow().get(&(t, out)) {
        return d.clone();
    }
    let unknown = memo.types.unknown.get();
    let mut seen: FxHashSet<TyId> = FxHashSet::default();
    let mut work = vec![t];
    let mut any = false;
    while let Some(x) = work.pop() {
        if !seen.insert(x) {
            continue;
        }
        crate::check_work::add_held_part();
        if cx.dynamic(x).is_some() {
            if !std::mem::replace(&mut any, true) {
                work.extend(dynamic_data(cx, out, memo));
            }
            continue;
        }
        match cx.ty.kind(x).clone() {
            TyKind::Param(_) => {
                memo.types.data.borrow_mut().insert((t, out), None);
                return None;
            }
            TyKind::Adt(d, args) => {
                work.extend(types::adt_parts(cx, d, &args));
                // Its fields don't show what it refers to.
                if cx.std_class(d, &["WeakRef"]) {
                    work.extend(&args);
                }
                for s in types::subclasses(cx, d) {
                    // A generic one is known by its class (`related`); its fields are above.
                    let t = cx.ty.intern(TyKind::Adt(s, vec![]));
                    match cx.adt(s).is_some_and(|a| a.generics.len() == 0) {
                        true => work.push(t),
                        false => drop(seen.insert(t)),
                    }
                }
            }
            TyKind::Dyn(iface, _) => {
                let impls = cx.impls.iter().filter(|i| i.iface == iface);
                let impls: Vec<TyId> = impls.map(|i| i.ty).collect();
                // One over type parameters is known by its class (`related`).
                for i in impls {
                    match types::mentions_param(cx, i) {
                        true => drop(seen.insert(i)),
                        false => work.push(i),
                    }
                }
            }
            TyKind::FnPtr { params, ret, .. } => work.extend(captures(cx, (&params, ret), memo)),
            TyKind::Closure(_) => {}
            k => work.extend(crate::types::contents(&k)),
        }
    }
    let mut types: Vec<TyId> = seen.into_iter().collect();
    types.retain(|&x| !plain(cx, x) && !open(cx, values::strip(cx, x)));
    types.sort_unstable_by_key(|x| x.0);
    let types = Some(Rc::new(types));
    if memo.types.unknown.get() == unknown {
        (memo.types.data.borrow_mut()).insert((t, out), types.clone());
    }
    types
}

/// May a function that returns `made` be called as one that returns `want`? Told apart only where no
/// conversion makes one of the other: a number or a string of an object or a promise, and an
/// object of a promise. A `void` one's result isn't looked at.
fn gives(cx: &mut Ctx, made: TyId, want: TyId) -> bool {
    let kind = |cx: &Ctx, t: TyId| match cx.ty.kind(t) {
        TyKind::Promise(..) => 1,
        TyKind::Adt(d, _) if cx.adt(*d).is_some() => 2,
        _ => 0,
    };
    if matches!(cx.ty.kind(want), TyKind::Unit) || open(cx, made) || open(cx, want) {
        return true;
    }
    let (m, w) = (kind(cx, made), kind(cx, want));
    let one_plain = m != 0 && plain(cx, want) && !plain(cx, made);
    !(one_plain || m != 0 && w != 0 && m != w)
}

/// `t`, a type in the code of function `g`, with what bounds a type parameter in its place (`Http2`
/// for `H extends Http2`): a value of it is one, not anything.
fn bounded(cx: &mut Ctx, g: DefId, t: TyId) -> TyId {
    let Some(i) = cx.try_fn(g).filter(|_| types::mentions_param(cx, t)) else {
        return t;
    };
    let of = &i.generics;
    let bounds: Vec<Option<TyKind>> = (of.bounds.iter().enumerate())
        .map(|(n, b)| match (&b[..], of.constraints.get(n)) {
            ([b], _) => Some(TyKind::Dyn(b.iface, b.args.clone())),
            ([], Some(&Some(c))) => Some(cx.ty.kind(c).clone()),
            _ => None,
        })
        .collect();
    let args: Vec<TyId> = (bounds.into_iter().enumerate())
        .map(|(n, b)| cx.ty.intern(b.unwrap_or(TyKind::Param(n as u32))))
        .collect();
    cx.ty.subst(t, &args)
}

/// The types of what the closures the program makes captured that a function type with parameters
/// `want` and the result `ret` may hold.
fn captures(cx: &mut Ctx, (want, ret): (&[TyId], TyId), memo: &Memo) -> Vec<TyId> {
    let mut out = vec![];
    let mut seen: FxHashMap<DefId, ()> = FxHashMap::default();
    for &(g, made) in memo.lits.made() {
        let fits = match cx.ty.kind(made) {
            TyKind::FnPtr { params, ret: r, .. } => {
                let r = *r;
                values::fits(cx, params, want, false, false) && gives(cx, r, ret)
            }
            _ => true,
        };
        if !fits || seen.insert(g, ()).is_some() {
            continue;
        }
        match &cx.defs[g.0 as usize] {
            Some(Def::Fn(f)) => {
                let held: Vec<TyId> = captured(f).collect();
                out.extend(held.into_iter().map(|t| bounded(cx, g, t)));
            }
            _ if cx.try_fn(g).is_some_and(|i| i.kind == FnKind::Closure) => {
                let unknown = &memo.types.unknown;
                unknown.set(unknown.get() + 1);
            }
            _ => {}
        }
    }
    out
}

/// May one value be of both types: the same one, or two of which one extends or implements the
/// other? Type arguments are compared where both name them.
pub(super) fn related(cx: &Ctx, a: TyId, b: TyId, depth: u32) -> bool {
    let (a, b) = (values::strip(cx, a), values::strip(cx, b));
    if a == b || open(cx, a) || open(cx, b) || depth > 8 {
        return true;
    }
    match (cx.ty.kind(a), cx.ty.kind(b)) {
        (TyKind::Adt(x, xs), TyKind::Adt(y, ys)) if x == y => {
            xs.len() != ys.len() || (xs.iter().zip(ys)).all(|(&p, &q)| related(cx, p, q, depth + 1))
        }
        (TyKind::Adt(x, _), TyKind::Adt(y, _)) => extends(cx, *x, *y) || extends(cx, *y, *x),
        (TyKind::Dyn(x, _), TyKind::Dyn(y, _)) => x == y,
        // What implements an interface is among the types a value of it may hold (`data`).
        (TyKind::Dyn(i, _), TyKind::Adt(d, _)) | (TyKind::Adt(d, _), TyKind::Dyn(i, _)) => cx
            .impls
            .iter()
            .any(|m| m.iface == *i && matches!(cx.ty.kind(m.ty), TyKind::Adt(x, _) if x == d)),
        (TyKind::FnPtr { .. }, TyKind::FnPtr { .. }) => true,
        (x, y) if std::mem::discriminant(x) == std::mem::discriminant(y) => {
            let (xs, ys) = (crate::types::contents(x), crate::types::contents(y));
            xs.len() != ys.len()
                || (xs.iter().zip(&ys)).all(|(&p, &q)| related(cx, p, q, depth + 1))
        }
        _ => false,
    }
}

/// Is `t` a class that extends class `base`?
fn below(cx: &Ctx, t: TyId, base: TyId) -> bool {
    match (cx.ty.kind(t), cx.ty.kind(base)) {
        (TyKind::Adt(d, _), TyKind::Adt(b, _)) => d != b && extends(cx, *d, *b),
        _ => false,
    }
}

/// Does class `d` extend class `base`, directly or not?
fn extends(cx: &Ctx, d: DefId, base: DefId) -> bool {
    let mut d = d;
    for _ in 0..64 {
        let Some(TyKind::Adt(b, _)) = (cx.adt(d).and_then(|a| a.base)).map(|b| cx.ty.kind(b))
        else {
            return false;
        };
        if *b == base {
            return true;
        }
        d = *b;
    }
    false
}
