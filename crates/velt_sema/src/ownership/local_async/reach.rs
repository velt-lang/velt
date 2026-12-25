//! What a callback's locals reach of what it captured, for [`super::changes`] (#854): a local
//! bound to a value computed from a capture may be the captured value itself, or a new value
//! that may only hold it (`new Ctx(app)`, a literal, a library copy, a call of a function that
//! returns new values); a part of a new value is reached when its type can hold the captured
//! value.

use std::rc::Rc;

use rustc_hash::{FxHashMap, FxHashSet};

use crate::ctx::Ctx;
use crate::hir::{
    AdtKind, Callee, Def, DefId, Expr, ExprKind as E, FnDef, Intrinsic, LocalId, Pat, PatKind,
    Stmt, StmtKind as S, TyId, TyKind,
};
use crate::ownership::local_closures::walk::{self, Visit};

use super::changes::{callee_name, in_library, Memo, Root, Roots};
use super::fed::field_of;
use super::settled::{body, give_back};

/// Does `e` call a generator of the program that may yield a part of what it is given
/// (`for (const x of app.all())`)? The generator is new, what it yields isn't.
fn yields_part(cx: &mut Ctx, e: &Expr, memo: &mut Memo) -> bool {
    let E::Call { callee, args } = &e.kind else {
        return false;
    };
    let fns = match callee {
        Callee::Def(d, _) => vec![*d],
        Callee::Virtual { .. } | Callee::Dyn { .. } | Callee::ParamMethod { .. } => {
            super::unknown_callees::dispatch_targets(cx, callee, args)
        }
        _ => return false,
    };
    fns.into_iter().any(|d| {
        let mut yielded = super::body_parts::Parts::default();
        match &cx.defs[d.0 as usize] {
            Some(Def::Fn(f)) if f.is_generator && !in_library(cx, d) => {
                walk::block(&f.body.block, &mut yielded)
            }
            _ => return false,
        }
        (yielded.leaves.iter()).any(|x| !plain(cx, x.ty) && !fresh(cx, x, memo))
    })
}

/// Calls that return a new value, not one reached from their arguments.
const FRESH: &[&str] = &[
    "clone",
    "slice",
    "map",
    "filter",
    "concat",
    "toSorted",
    "toReversed",
    "toSpliced",
    "with",
    "flat",
    "flatMap",
    "structuredClone",
    "split",
    "toString",
    "join",
];

/// The locals of `f` that reach a root (the roots themselves, and what is computed from them),
/// each with its root.
pub(super) fn reached_locals(cx: &mut Ctx, f: &FnDef, roots: &Roots, memo: &mut Memo) -> Roots {
    let mut taint = roots.clone();
    let mut binds = vec![];
    walk::block(&f.body.block, &mut Binds(&mut binds, cx));
    // The bindings each local is read by: a binding is looked at again only when a local it
    // reads is newly reached, so each is evaluated at most once per local it reads (linear in
    // the body, also for a long chain of assignments in a loop).
    let mut readers: FxHashMap<LocalId, Vec<usize>> = FxHashMap::default();
    for (i, (_, from, _)) in binds.iter().enumerate() {
        let mut read = vec![];
        walk::expr(from, &mut Reads(&mut read, cx));
        read.sort_by_key(|l| l.0);
        read.dedup();
        for l in read {
            readers.entry(l).or_default().push(i);
        }
    }
    let mut work: Vec<LocalId> = taint.keys().copied().collect();
    while let Some(l) = work.pop() {
        let Some(is) = readers.get(&l) else { continue };
        for &i in is {
            let (locals, from, bind) = &binds[i];
            // Only a container of the body's own: what is stored into a parameter's value
            // (`this.app = a` in a constructor) is the caller's to see, by the parameter's mode.
            let param = |x: &LocalId| f.params.iter().any(|p| p.local == *x);
            if matches!(bind, Bind::Held) && (!memo.held || locals.iter().any(param)) {
                continue;
            }
            // Nothing to learn when every local is reached already.
            if locals.iter().all(|x| taint.get(x).is_some_and(|v| v.1)) {
                continue;
            }
            let Some((r, direct)) = reaches(cx, from, &taint, memo) else {
                continue;
            };
            // A loop variable or a destructured part is what the new value holds; a container a
            // reached value is stored in is a new value that may hold it.
            let direct = match bind {
                Bind::Whole => direct,
                Bind::Parts => true,
                Bind::Held => false,
            };
            for &x in locals {
                let t = f.body.locals[x.0 as usize].ty;
                let direct = direct && (matches!(bind, Bind::Whole) || is_part(cx, t, r.ty, memo));
                let known = taint.get(&x).map(|v| v.1);
                // A local both bound to a new value and to a reached one is reached.
                if known.is_none_or(|d| !d && direct) && !plain(cx, t) {
                    taint.insert(x, (r, direct));
                    work.push(x);
                }
            }
        }
    }
    taint
}

/// What closure `k` of a body puts in the variables it captured, by the names of the body: what it
/// was given of a root (`app.each((a) => { kept = a; })`), or had captured. `reached`: its own
/// variables that hold one when it is called.
pub(super) fn put_out(cx: &mut Ctx, k: DefId, reached: &Roots, memo: &mut Memo) -> Roots {
    let mut out = Roots::default();
    if reached.is_empty() {
        return out;
    }
    let Some(f) = body(cx, k, memo) else {
        return out;
    };
    let mut binds = vec![];
    walk::block(&f.body.block, &mut Binds(&mut binds, cx));
    let captured = |l: &LocalId| f.captures.iter().find(|c| c.inner == *l).map(|c| c.outer);
    // Only one that puts something there is looked into.
    if binds
        .iter()
        .any(|b| b.0.iter().any(|l| captured(l).is_some()))
    {
        let mut taint = reached_locals(cx, &f, reached, memo);
        loop {
            let before = out.len();
            for (locals, from, bind) in &binds {
                for l in locals {
                    let Some(outer) = captured(l).filter(|_| !taint.contains_key(l)) else {
                        continue;
                    };
                    let t = f.body.locals[l.0 as usize].ty;
                    if plain(cx, t) || sharing(cx, t) {
                        continue;
                    }
                    if let Some((r, direct)) = reaches(cx, from, &taint, memo) {
                        let direct = direct && !matches!(bind, Bind::Held);
                        out.insert(outer, (r, direct));
                        taint.insert(*l, (r, direct));
                    }
                }
            }
            for c in &f.captures {
                if let Some(&r) = taint
                    .get(&c.inner)
                    .filter(|_| !reached.contains_key(&c.inner))
                {
                    out.insert(c.outer, r);
                }
            }
            if out.len() == before {
                break;
            }
        }
    }
    give_back(cx, k, f, memo);
    out
}

/// The locals an expression reads, or a closure made in it captures.
struct Reads<'a, 'c>(&'a mut Vec<LocalId>, &'a Ctx<'c>);

impl Visit for Reads<'_, '_> {
    fn expr(&mut self, e: &Expr) {
        match e.kind {
            E::Local(l, _) => self.0.push(l),
            E::Closure(k) => {
                if let Some(Def::Fn(f)) = &self.1.defs[k.0 as usize] {
                    self.0.extend(f.captures.iter().map(|c| c.outer));
                }
            }
            _ => {}
        }
    }
}

/// Closures nested deeper than this in one another are not looked into for what they return.
const MAX_CLOSURES: u8 = 3;

/// What closure `k` returns of what it captured (`() => list`), which a call of it gives, and a
/// `then` it is given to: a value that may hold the root, like an object that does. Only for the
/// checks that report an error (`Memo::held`).
fn returned_by(cx: &mut Ctx, k: DefId, taint: &Roots, memo: &mut Memo) -> Option<(Root, bool)> {
    if !memo.held || memo.closures >= MAX_CLOSURES {
        return None;
    }
    let ret = cx.fn_info(k).ret;
    let ret = cx.ty.promise_payload(ret).unwrap_or(ret);
    if plain(cx, ret) || sharing(cx, ret) {
        return None;
    }
    let f = body(cx, k, memo)?;
    let roots: Roots = (f.captures.iter())
        .filter_map(|c| taint.get(&c.outer).map(|&r| (c.inner, r)))
        .collect();
    let mut found = None;
    if !roots.is_empty() {
        memo.closures += 1;
        let inner = reached_locals(cx, &f, &roots, memo);
        let mut values = Values::of(&f);
        while let (None, Some(x)) = (found, values.0.pop()) {
            found = reaches(cx, &x, &inner, memo)
                .filter(|r| r.1)
                .map(|(r, _)| (r, false));
        }
        memo.closures -= 1;
    }
    give_back(cx, k, f, memo);
    found
}

/// The values a body returns.
pub(super) struct Values(pub(super) Vec<Expr>);

impl Values {
    pub(super) fn of(f: &FnDef) -> Values {
        let mut v = Values(vec![]);
        walk::block(&f.body.block, &mut v);
        v.0.extend(f.body.block.value.as_deref().cloned());
        v
    }
}

impl Visit for Values {
    fn stmt(&mut self, s: &Stmt) {
        if let S::Return(Some(x)) = &s.kind {
            self.0.push(x.clone());
        }
    }
}

/// How a local is bound from an expression.
#[derive(Clone, Copy)]
enum Bind {
    /// To the value itself.
    Whole,
    /// To parts of the value (a loop over it, a destructuring pattern).
    Parts,
    /// The local holds the value in a part: it was stored there (`out.push(x)`, `m.set(k, x)`,
    /// `box.f = x`, `a[i] = x`), as an array spread's desugaring pushes each element. The local
    /// is a new value that may hold what the value reaches.
    Held,
}

/// Locals bound from an expression: `let`, a pattern, a `for…of` binding (from what it walks),
/// a `match` arm, an assignment to the whole local, and a container a value is stored in.
struct Binds<'a, 'c>(&'a mut Vec<(Vec<LocalId>, Expr, Bind)>, &'a Ctx<'c>);

/// Does a call of `callee` store its other arguments in its first: a library's method, an array's
/// `push`?
fn stores(cx: &Ctx, callee: &Callee) -> bool {
    match callee {
        Callee::Def(d, _) => in_library(cx, *d),
        Callee::Intrinsic(i) => *i == Intrinsic::ArrayPush,
        _ => false,
    }
}

/// The local a place is a part of (`out` of `out`, `box.f`, `a[i]`).
fn base_local(e: &Expr) -> Option<LocalId> {
    match &e.kind {
        E::Local(l, _) => Some(*l),
        E::Field { base, .. } | E::Index { base, .. } | E::UnwrapSome(base, _) => base_local(base),
        _ => None,
    }
}

impl Visit for Binds<'_, '_> {
    fn stmt(&mut self, s: &Stmt) {
        match &s.kind {
            S::Let {
                local,
                init: Some(init),
            } => self.0.push((vec![*local], init.clone(), Bind::Whole)),
            S::LetPat { pat, init } => self.0.push((bindings(pat), init.clone(), Bind::Parts)),
            S::ForOf { binding, iter, .. } => {
                self.0.push((bindings(binding), iter.clone(), Bind::Parts))
            }
            _ => {}
        }
    }

    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            E::Assign { place, value } => match place.kind {
                E::Local(l, _) => self.0.push((vec![l], (**value).clone(), Bind::Whole)),
                _ => {
                    if let Some(l) = base_local(place) {
                        self.0.push((vec![l], (**value).clone(), Bind::Held));
                    }
                }
            },
            // A library's method given values may store them in its receiver (`out.push(x)`,
            // `m.set(k, x)`), as an array spread's pushes do; a function of the program's is
            // judged by what it does, and a call through a function value (`f(a)`) is given no
            // container.
            E::Call { callee, args } if args.len() > 1 && stores(self.1, callee) => {
                if let Some(l) = base_local(&args[0]) {
                    for a in &args[1..] {
                        self.0.push((vec![l], a.clone(), Bind::Held));
                    }
                }
            }
            E::Match { scrutinee, arms } => {
                for a in arms {
                    // `x?.f()` binds the value itself; other patterns bind its parts.
                    let whole = matches!(&a.pat.kind, PatKind::Binding(..))
                        || matches!(&a.pat.kind, PatKind::Some(q) if matches!(q.kind, PatKind::Binding(..)));
                    let bind = if whole { Bind::Whole } else { Bind::Parts };
                    self.0.push((bindings(&a.pat), (**scrutinee).clone(), bind));
                }
            }
            _ => {}
        }
    }
}

/// The locals pattern `p` binds.
pub(super) fn bindings(p: &Pat) -> Vec<LocalId> {
    fn go(p: &Pat, out: &mut Vec<LocalId>) {
        match &p.kind {
            PatKind::Binding(l, _) => out.push(*l),
            PatKind::Variant { args: ps, .. } | PatKind::Tuple(ps) | PatKind::Or(ps) => {
                ps.iter().for_each(|q| go(q, out))
            }
            PatKind::Array { elems, rest } => {
                elems.iter().for_each(|q| go(q, out));
                out.extend(rest.iter().copied());
            }
            PatKind::Adt { fields } => fields.iter().for_each(|(_, q)| go(q, out)),
            PatKind::Some(q) => go(q, out),
            _ => {}
        }
    }
    let mut out = vec![];
    go(p, &mut out);
    out
}

/// The root a value computed by `e` may reach (module docs), and whether it may be the captured
/// value itself (`true`) or is a new value that may only hold it (`false`: `new Ctx(app)`, an
/// object literal, `list.slice()`, a call of a function returning new values). `None` for a value
/// that holds no reference, one behind a `shared`, `Atomic`, `Mutex` or resource, and a closure
/// that returns nothing it captured.
/// A part of a new value (`ctx.app`, `copy[0]`) may be the captured value; an array or an
/// object is no function, and only holds one that was captured (`app.routes` of `new App(f)`).
pub(super) fn reaches(
    cx: &mut Ctx,
    e: &Expr,
    taint: &Roots,
    memo: &mut Memo,
) -> Option<(Root, bool)> {
    let (r, direct) = reached(cx, e, taint, memo)?;
    let holder = matches!(
        cx.ty.kind(e.ty),
        TyKind::Array(_) | TyKind::Tuple(_) | TyKind::Adt(..)
    );
    Some((r, direct && !(holder && super::types::fn_like(cx, r.ty))))
}

/// [`reaches`], a function captured like any other value.
fn reached(cx: &mut Ctx, e: &Expr, taint: &Roots, memo: &mut Memo) -> Option<(Root, bool)> {
    if plain(cx, e.ty) || sharing(cx, e.ty) {
        return None;
    }
    if let Some(x) = viewed_buffer(cx, e).or_else(|| buffer_of(cx, e)) {
        return reaches(cx, &x, taint, memo);
    }
    match &e.kind {
        E::Local(l, _) => taint.get(l).copied(),
        E::Closure(k) => returned_by(cx, *k, taint, memo),
        E::Lit(_) | E::Global(_) | E::FnRef(..) => None,
        // A task's result is its own, or a copy.
        E::Call {
            callee: Callee::Intrinsic(Intrinsic::Spawn | Intrinsic::SpawnHandled),
            ..
        } if memo.exact => None,
        E::Block(b) => b.value.as_deref().and_then(|v| reaches(cx, v, taint, memo)),
        // A conversion keeps the value: a new value converted to an `any` or an interface
        // (`f(ctx)` through `any`) is still the request's own.
        E::Await(x)
        | E::UnwrapSome(x, _)
        | E::Downcast(x)
        | E::Upcast(x)
        | E::WrapSome(x)
        | E::ToDyn { expr: x, .. } => reaches(cx, x, taint, memo),
        // Back from an `any`, or one more count on it: the same object, new if it was.
        E::Call {
            callee: Callee::Intrinsic(Intrinsic::AnyTo | Intrinsic::AnyToExact | Intrinsic::Share),
            args,
        } if !args.is_empty() => reaches(cx, &args[0], taint, memo),
        // A part of a value that may be the captured one may be captured too; a part of a new
        // value only when its type can hold the captured value (`ctx.app` of `new Ctx(app)`,
        // not `ctx.depth`).
        E::Index { base, .. } => {
            let (r, direct) = reaches(cx, base, taint, memo)?;
            match direct {
                true => Some((r, true)),
                false => part_holds(cx, e.ty, r.ty, memo).map(|d| (r, d)),
            }
        }
        // A field of a new value, also when its type can hold the captured value, is a new value
        // of its own unless some code stores a value that is not new in it (fed.rs): `ctx.out`
        // made by `out: string[] = []` is the request's, `ctx.app` set by `this.app = app` may
        // be the captured value.
        E::Field { base, index, .. } => {
            let (r, direct) = reaches(cx, base, taint, memo)?;
            if direct {
                return Some((r, true));
            }
            let field = field_of(cx, base.ty, *index);
            let by_key = field.is_some_and(|f| memo.fed_sites.contains_key(&f));
            // One fed by key may get a dynamic value's object, with no conversion written.
            let held = match by_key {
                true => can_hold(cx, e.ty, r.ty, memo).then_some(true),
                false => part_holds(cx, e.ty, r.ty, memo),
            }?;
            let own = match (field, memo.fed.as_ref()) {
                (Some(f), Some(fed)) => !fed.contains(&f),
                _ => false,
            };
            // A field fed by key: the error names where the value was stored.
            if let (false, Some(f)) = (own, field) {
                if let Some(site) = memo.fed_sites.get(&f) {
                    memo.via_site = Some(site.clone());
                }
            }
            Some((r, held && !own))
        }
        _ => {
            let mut found: Option<(Root, bool)> = None;
            walk::children(e, &mut |x| {
                if found.is_none_or(|f| !f.1) {
                    if let Some((r, _)) = reaches(cx, x, taint, memo) {
                        found = Some((r, true));
                    }
                }
            });
            let (r, _) = found?;
            if memo.exact && !can_hold(cx, e.ty, r.ty, memo) && !is_part(cx, e.ty, r.ty, memo) {
                return None;
            }
            let new = fresh(cx, e, memo) && !(memo.held && yields_part(cx, e, memo));
            // A copy of numbers or strings holds nothing of the array it was made of.
            let elem = match *cx.ty.kind(e.ty) {
                TyKind::Array(x) => Some(x),
                _ => None,
            };
            let flat = elem.is_some_and(|x| plain(cx, x));
            if memo.exact && new && flat {
                return None;
            }
            Some((r, !new && is_part(cx, e.ty, r.ty, memo)))
        }
    }
}

const VIEWS: &[&str] = &[
    "Int8Array",
    "Uint8Array",
    "Uint8ClampedArray",
    "Int16Array",
    "Uint16Array",
    "Int32Array",
    "Uint32Array",
    "Float16Array",
    "Float32Array",
    "Float64Array",
    "BigInt64Array",
    "BigUint64Array",
    "DataView",
];

pub(super) fn is_view(cx: &Ctx, t: TyId) -> bool {
    matches!(cx.ty.kind(t), TyKind::Adt(d, _) if cx.std_class(*d, VIEWS))
}

pub(super) fn is_buffer(cx: &Ctx, t: TyId) -> bool {
    matches!(cx.ty.kind(t), TyKind::Adt(d, _) if cx.std_class(*d, &["ArrayBuffer"]))
}

/// The `ArrayBuffer` a typed array or `DataView` is made over (`new Uint8Array(b)`): the view writes
/// to it, so the view reaches what the buffer does. Over an array or another typed array it copies.
fn viewed_buffer(cx: &Ctx, e: &Expr) -> Option<Expr> {
    let E::New { def, args, .. } = &e.kind else {
        return None;
    };
    if !cx.std_class(*def, VIEWS) {
        return None;
    }
    args.first().and_then(|a| buffer_in(cx, a))
}

/// `e`, through conversions, if it is an `ArrayBuffer`.
fn buffer_in(cx: &Ctx, e: &Expr) -> Option<Expr> {
    if is_buffer(cx, e.ty) {
        return Some(e.clone());
    }
    match &e.kind {
        E::New { .. }
        | E::Call {
            callee: Callee::Def(..),
            ..
        } => None,
        E::Upcast(x) | E::WrapSome(x) | E::ToDyn { expr: x, .. } => buffer_in(cx, x),
        _ => {
            let mut found = None;
            walk::children(e, &mut |x| {
                found = found.take().or_else(|| buffer_in(cx, x))
            });
            found
        }
    }
}

/// The view whose `.buffer` `e` reads: that buffer is new exactly when the view is.
fn buffer_of(cx: &Ctx, e: &Expr) -> Option<Expr> {
    if !is_buffer(cx, e.ty) {
        return None;
    }
    match &e.kind {
        E::Field { base, .. } if is_view(cx, base.ty) => Some((**base).clone()),
        E::Call { callee, args } if reads_buffer(cx, callee, args) => args.first().cloned(),
        _ => None,
    }
}

/// Is this call a view's `buffer`, `byteLength` or `byteOffset`, which change nothing (the base class's
/// getters, called through its table)?
pub(super) fn reads_buffer(cx: &Ctx, callee: &Callee, args: &[Expr]) -> bool {
    let Some(TyKind::Adt(class, _)) = (args.first()).map(|a| cx.ty.kind(a.ty)) else {
        return false;
    };
    if args.len() != 1 || !cx.std_class(*class, VIEWS) {
        return false;
    }
    let method = match callee {
        Callee::Def(d, _) => Some(*d),
        Callee::Virtual { slot } => cx
            .vtable_of(*class)
            .and_then(|v| v.get(*slot as usize).copied()),
        _ => None,
    };
    method
        .and_then(|d| callee_name(cx, d))
        .is_some_and(|(n, _)| matches!(n.as_str(), "buffer" | "byteLength" | "byteOffset"))
}

/// Is `e` a new value: `new`, a literal, a builtin copy, a call of a function that returns new
/// values (`crate::fresh_returns`), or a library call that returns a copy ([`FRESH`])?
pub(super) fn fresh(cx: &mut Ctx, e: &Expr, memo: &mut Memo) -> bool {
    // `new` always makes a new object (whatever its constructor keeps), as a literal and a
    // spread object (`{ ...cfg }` in a generic function) do.
    if matches!(
        e.kind,
        E::New { .. }
            | E::ArrayLit(_)
            | E::ConstArray(_)
            | E::AdtLit { .. }
            | E::Call {
                callee: Callee::Intrinsic(Intrinsic::SpreadObject),
                ..
            }
    ) {
        return true;
    }
    if let E::Call {
        callee: Callee::Def(d, _),
        ..
    } = &e.kind
    {
        if in_library(cx, *d)
            && callee_name(cx, *d).is_some_and(|(n, _)| FRESH.contains(&n.as_str()))
        {
            return true;
        }
    }
    // A dispatched call (an interface's or a class's method, a bound one) returns a new value
    // when every method it may reach does (`encoding.encoder()` making a new encoder, #2893).
    let dispatched = match &e.kind {
        E::Call {
            callee:
                callee @ (Callee::Virtual { .. } | Callee::Dyn { .. } | Callee::ParamMethod { .. }),
            args,
        } => Some(super::unknown_callees::dispatch_targets(cx, callee, args))
            .filter(|t| !t.is_empty()),
        _ => None,
    };
    let Some(ds) = dispatched.or_else(|| crate::fresh_returns::fresh_callees(e)) else {
        return false;
    };
    ds.into_iter().all(|d| {
        if let Some(&b) = memo.fresh.get(&d) {
            return b;
        }
        let set = crate::fresh_returns::fresh_functions(cx, std::iter::once(d));
        for &x in &set {
            memo.fresh.insert(x, true);
        }
        let b = set.contains(&d);
        memo.fresh.insert(d, b);
        b
    })
}

/// The constructor `new` of class `d` runs: its own, or the nearest base class's.
pub(super) fn constructor(cx: &Ctx, d: DefId) -> Option<DefId> {
    let mut d = d;
    for _ in 0..64 {
        let a = cx.adt(d)?;
        if let Some(c) = a.ctor {
            return Some(c);
        }
        d = match cx.ty.kind(a.base?) {
            TyKind::Adt(b, _) => *b,
            _ => return None,
        };
    }
    None
}

/// May a part of type `part` of a new value given one of type `root` be that one or what it holds
/// (`Some(true)`), or a value that only holds such a one (`Some(false)`)? By the types
/// (`super::passed`) in the checks that know the program's closures and conversions.
fn part_holds(cx: &mut Ctx, part: TyId, root: TyId, memo: &mut Memo) -> Option<bool> {
    if memo.exact {
        return can_hold(cx, part, root, memo).then(|| is_part(cx, part, root, memo));
    }
    match memo.fed.is_some() {
        true => super::passed::handed(cx, root, part, memo),
        false => can_hold(cx, part, root, memo).then_some(true),
    }
}

/// Can a value of type `part` (a part of a new value) be, or hold, a value of type `root` or
/// something it holds? A type parameter or an `any` may hold anything.
pub(super) fn can_hold(cx: &mut Ctx, part: TyId, root: TyId, memo: &mut Memo) -> bool {
    if let Some(&b) = memo.can_hold.get(&(part, root)) {
        return b;
    }
    let b = holds_part(cx, part, root, memo);
    memo.can_hold.insert((part, root), b);
    b
}

fn holds_part(cx: &mut Ctx, part: TyId, root: TyId, memo: &mut Memo) -> bool {
    let from_part = held_types(cx, part, memo);
    if !memo.exact && from_part.iter().any(|&t| open(cx, t)) {
        return true;
    }
    let from_root = held_types(cx, root, memo);
    if !memo.exact && from_root.iter().any(|&t| open(cx, t)) {
        return true;
    }
    let mut both = from_part.intersection(&from_root);
    both.any(|&t| !plain(cx, t) && !open(cx, t))
}

/// May a value of type `t` be the root, of type `root`, or a part of it, and not only hold one?
/// Always but for a check that asks for what is known (`Memo::exact`): then where the root holds
/// values of that type, or is an `any`.
pub(super) fn is_part(cx: &mut Ctx, t: TyId, root: TyId, memo: &mut Memo) -> bool {
    if !memo.exact {
        return true;
    }
    let t = cx.ty.promise_payload(t).unwrap_or(t);
    let t = cx.ty.opt_payload(t).unwrap_or(t);
    if plain(cx, t) {
        return false;
    }
    let held = held_types(cx, root, memo);
    held.contains(&t) || cx.ty.opt_payload(root) == Some(t) || cx.dynamic(root).is_some()
}

/// May a value of `t` be of any type (a type parameter, `any`, `unknown`, `object`)?
pub(super) fn open(cx: &Ctx, t: TyId) -> bool {
    matches!(cx.ty.kind(t), TyKind::Param(_)) || cx.dynamic(t).is_some()
}

/// The types a value of type `t` may be or hold, through fields (also of subclasses), elements,
/// entries, union members and interface implementations (memoized).
pub(super) fn held_types(cx: &mut Ctx, t: TyId, memo: &mut Memo) -> Rc<FxHashSet<TyId>> {
    if let Some(s) = memo.holds.get(&t) {
        return s.clone();
    }
    let mut seen: FxHashSet<TyId> = FxHashSet::default();
    let mut work = vec![t];
    while let Some(x) = work.pop() {
        // What a `shared` value, a channel or a resource holds is no part of a copy.
        if !seen.insert(x) || x != t && sharing(cx, x) {
            continue;
        }
        match cx.ty.kind(x).clone() {
            TyKind::Adt(d, args) => work.extend(super::types::adt_parts(cx, d, &args)),
            TyKind::Dyn(iface, _) => {
                let impls: Vec<TyId> = (cx.impls.iter())
                    .filter(|i| i.iface == iface)
                    .map(|i| i.ty)
                    .collect();
                work.extend(impls);
            }
            k => work.extend(crate::types::contents(&k)),
        }
    }
    let seen = Rc::new(seen);
    memo.holds.insert(t, seen.clone());
    seen
}

/// Does a value of `t` hold no reference (a number, a boolean, a string, …)? A type parameter
/// may stand for an object.
pub(super) fn plain(cx: &mut Ctx, t: TyId) -> bool {
    match cx.ty.kind(t) {
        TyKind::Param(_) => false,
        TyKind::Str => true,
        TyKind::Option(inner, _) => {
            let inner = *inner;
            plain(cx, inner)
        }
        _ => cx.is_copy(t),
    }
}

/// Is a value of `t` changed in place for every thread (a `shared` value, an `Atomic`, a
/// `Mutex`, a library's handle struct such as a `Channel` or a `TcpStream`, whose copies share
/// what they handle), or shared with each call (a resource without `clone()`)?
pub(super) fn sharing(cx: &mut Ctx, t: TyId) -> bool {
    let handle = match cx.ty.kind(t) {
        TyKind::Adt(d, _) | TyKind::Dyn(d, _) => cx.adt(*d).is_some_and(|a| {
            // An `AbortSignal` is a class around a `shared` cell.
            let shares = |t: TyId| matches!(cx.ty.kind(t), TyKind::Shared(_));
            cx.scopes[a.module].is_library
                && (a.kind == AdtKind::Struct || a.fields.iter().any(|f| shares(f.ty)))
        }),
        TyKind::Option(inner, _) => {
            let inner = *inner;
            return sharing(cx, inner);
        }
        _ => false,
    };
    handle
        || matches!(cx.ty.kind(t), TyKind::Shared(_))
        || cx.atomic_value(t).is_some()
        || cx.mutex_value(t).is_some()
        || cx.owns_uncopyable(t)
}
