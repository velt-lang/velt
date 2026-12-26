//! The program's variables that hold what the workers got a copy of, for
//! [`super::worker_captured`]: found from the captures of the functions that run there and from the
//! values installed, back to what each was made from and on to what each was put in.
//!
//! By what expressions name, not by what they do with it: a call may give back or keep any part of
//! what it is given, where the types allow it (`can_hold`). What a function of the program puts in
//! what it is given, or in a module variable, is read in its body ([`Holders::kept`]).

use std::rc::Rc;

use rustc_hash::{FxHashMap, FxHashSet};

use velt_common::Span;

use crate::ctx::Ctx;
use crate::hir::{
    Callee, Def, DefId, Expr, ExprKind as E, FnDef, Intrinsic as I, LocalId, TyId, TyKind,
};
use crate::ownership::local_closures::walk::{self, Visit};

use super::body_parts::{mentions, Parts};
use super::changes::Memo;
use super::confined::{Confined, Leaves};
use super::held_types::{can_hold, shares};
use super::module_installs::initializer;
use super::reach::{constructor, plain, refers};
use super::shares::locals_of;
use super::targets::{self, Literals, Read};
use super::types;
use super::worker_roots::{app_slot, call_targets};
use super::worker_uses::{shared, Code, Uses, Way};
use super::ValueInstall;

/// A variable that holds something of what the workers copied.
#[derive(Clone, Copy)]
pub(super) struct Holder {
    pub(super) local: LocalId,
    /// It may be what they copied, or a part of it; else it was put in it.
    pub(super) itself: bool,
    /// What they copied of it leaves the body only as what a call of that returns: a caller that
    /// keeps the result to itself (`const h = app.handler(); await h(request)`) installed none.
    pub(super) returned: bool,
}

type Body = Rc<(FnDef, Parts)>;

/// What a value given to a body is put in there.
#[derive(Default)]
struct Kept {
    /// Variables of the body, its parameters and captures among them.
    locals: FxHashSet<LocalId>,
    /// The app's module variables.
    slots: FxHashSet<DefId>,
}

/// The holders found (module docs).
pub(super) struct Holders<'a> {
    lits: &'a Rc<Literals>,
    uses: &'a Uses,
    /// Where the functions of the program get.
    confined: &'a Confined,
    /// How what a call gives leaves the body of the call.
    results: FxHashMap<(DefId, Span), Leaves>,
    installs: FxHashSet<Span>,
    /// The calls through a function value that may run each function, with the body of each.
    by_value: FxHashMap<DefId, Vec<(DefId, Expr)>>,
    bodies: FxHashMap<DefId, Option<Body>>,
    found: FxHashMap<(DefId, LocalId), Holder>,
    work: Vec<(DefId, Holder)>,
    kept: FxHashMap<(DefId, LocalId), Rc<Kept>>,
    memo: Memo,
    /// The app's module variables among them.
    pub(super) slots: FxHashSet<DefId>,
}

/// What a place or an argument is a part of.
enum Base {
    Local(LocalId),
    Slot(DefId),
}

fn base(e: &Expr) -> Option<Base> {
    match &e.kind {
        E::Local(l, _) => Some(Base::Local(*l)),
        E::Global(d) => Some(Base::Slot(*d)),
        E::Field { base: b, .. } | E::Index { base: b, .. } => base(b),
        E::UnwrapSome(x, _) | E::WrapSome(x) | E::Upcast(x) | E::Downcast(x) => base(x),
        E::ToDyn { expr, .. } => base(expr),
        E::Call {
            callee: Callee::Intrinsic(I::Share | I::AnyTo | I::AnyToExact | I::ToAny),
            args,
        } => base(args.first()?),
        _ => None,
    }
}

/// The calls and `new`s at a span.
struct CallsAt(Span, Vec<Expr>);

impl Visit for CallsAt {
    fn expr(&mut self, e: &Expr) {
        if e.span == self.0 && matches!(e.kind, E::Call { .. } | E::New { .. }) {
            self.1.push(e.clone());
        }
    }
}

impl<'a> Holders<'a> {
    /// The holders for the functions `copied` the workers have and the values of `values`.
    pub(super) fn find(
        cx: &mut Ctx,
        (lits, uses): (&'a Rc<Literals>, &'a Uses),
        (copied, confined): (&[DefId], &'a Confined),
        (values, spans): (&[ValueInstall], &[Span]),
    ) -> Holders<'a> {
        let mut h = Holders {
            lits,
            uses,
            confined,
            results: FxHashMap::default(),
            installs: spans.iter().copied().collect(),
            by_value: FxHashMap::default(),
            bodies: FxHashMap::default(),
            found: FxHashMap::default(),
            work: vec![],
            kept: FxHashMap::default(),
            memo: Memo {
                lits: lits.clone(),
                held: true,
                ..Memo::default()
            },
            slots: FxHashSet::default(),
        };
        for &k in copied {
            let made = (confined.parents.get(&k), &cx.defs[k.0 as usize]);
            let (Some(&p), Some(Def::Fn(f))) = made else {
                continue;
            };
            let captured: Vec<LocalId> = f.captures.iter().map(|c| c.outer).collect();
            if captured.is_empty() {
                continue;
            }
            let returned = confined.leaves(cx, k) == Leaves::Returned;
            for local in captured {
                h.add(
                    cx,
                    p,
                    Holder {
                        local,
                        itself: true,
                        returned,
                    },
                );
            }
        }
        let given = |through: bool| {
            (values
                .iter()
                .filter(move |v| v.through.is_some() == through))
            .flat_map(|v| v.given.iter().map(|(d, e)| (*d, e, v.through)))
        };
        for (d, e, _) in given(false) {
            h.made_from(cx, d, e, (e.ty, false));
        }
        if h.work.is_empty() && given(true).next().is_none() {
            return h;
        }
        h.find_by_value(cx);
        h.follow(cx);
        // What a function of the program is given: known by its parameter, if that was found.
        for (d, e, through) in given(true) {
            if through.is_none_or(|p| !h.found.contains_key(&p)) {
                h.made_from(cx, d, e, (e.ty, false));
                h.follow(cx);
            }
        }
        h
    }

    fn follow(&mut self, cx: &mut Ctx) {
        while let Some((d, x)) = self.work.pop() {
            self.step(cx, d, x);
        }
    }

    /// The bodies that have some, each with its own.
    pub(super) fn by_body(&self) -> Vec<(DefId, Vec<Holder>)> {
        let mut all: Vec<(DefId, Holder)> =
            (self.found.iter()).map(|(&(d, _), &h)| (d, h)).collect();
        all.sort_unstable_by_key(|(d, h)| (d.0, h.local.0));
        let mut out: Vec<(DefId, Vec<Holder>)> = vec![];
        for (d, h) in all {
            match out.last_mut().filter(|x| x.0 == d) {
                Some(x) => x.1.push(h),
                None => out.push((d, vec![h])),
            }
        }
        out
    }

    /// The code that may lead to the install at `at`, made by `code`, each with the places that do,
    /// but not by way of the calls of `apart`.
    pub(super) fn leads(
        &self,
        uses: &Uses,
        (code, at): (Code, Span),
        apart: &FxHashSet<DefId>,
    ) -> FxHashMap<Code, Vec<Span>> {
        let mut out: FxHashMap<Code, Vec<Span>> = FxHashMap::default();
        let mut work = vec![(code, at)];
        while let Some((code, at)) = work.pop() {
            let new = !out.contains_key(&code);
            let places = out.entry(code).or_default();
            if !places.contains(&at) {
                places.push(at);
            }
            if !new || matches!(code, Code::Fn(d) if apart.contains(&d)) {
                continue;
            }
            work.extend(uses.of(code).iter().map(|u| (u.from, u.span)));
            if let Code::Fn(d) = code {
                let calls = self.by_value.get(&d).into_iter().flatten();
                work.extend(calls.map(|(c, e)| (Code::Fn(*c), e.span)));
            }
        }
        out
    }

    fn find_by_value(&mut self, cx: &mut Ctx) {
        struct Indirect(Vec<(Expr, Vec<TyId>, TyId)>, Vec<Expr>);
        impl Visit for Indirect {
            fn expr(&mut self, e: &Expr) {
                if let E::Call {
                    callee: Callee::Indirect(f),
                    ..
                } = &e.kind
                {
                    // One named there is among the function's uses.
                    if !matches!(shared(f).kind, E::Closure(_) | E::FnRef(..) | E::Global(_)) {
                        self.1.push(e.clone());
                    }
                }
            }
        }
        let mut callers = self.lits.through_values.clone();
        callers.sort_unstable_by_key(|d| d.0);
        callers.dedup();
        for d in callers {
            if is_std(cx, d) || !cx.of_unit(d) {
                continue;
            }
            let mut v = Indirect(vec![], vec![]);
            if let Some(Def::Fn(f)) = &cx.defs[d.0 as usize] {
                walk::block(&f.body.block, &mut v);
            }
            for e in v.1 {
                let E::Call {
                    callee: Callee::Indirect(f),
                    ..
                } = &e.kind
                else {
                    continue;
                };
                if let TyKind::FnPtr { params, ret, .. } = cx.ty.kind(f.ty).clone() {
                    v.0.push((e, params, ret));
                }
            }
            for (e, params, ret) in v.0 {
                for k in targets::program_values(cx, self.lits, &params, Read::Typed) {
                    if !targets::returns(cx, k, ret) {
                        continue;
                    }
                    let list = self.by_value.entry(k).or_default();
                    list.push((d, e.clone()));
                }
            }
        }
    }

    fn body(&mut self, cx: &Ctx, d: DefId) -> Option<Body> {
        if let Some(b) = self.bodies.get(&d) {
            return b.clone();
        }
        let b = match &cx.defs[d.0 as usize] {
            Some(Def::Fn(f)) => {
                let mut parts = Parts::default();
                walk::block(&f.body.block, &mut parts);
                Some(Rc::new((f.clone(), parts)))
            }
            _ => None,
        };
        self.bodies.insert(d, b.clone());
        b
    }

    /// May a value of type `t` be changed, or hold what may? A `shared` one is no copy.
    fn changeable(&self, cx: &mut Ctx, t: TyId) -> bool {
        types::fn_like(cx, t)
            || !plain(cx, t) && !shares(cx, t, &self.memo)
            || refers(cx, t).is_some()
    }

    /// May a value of one of the types be, or hold, a part of one of the other?
    fn related(&mut self, cx: &mut Ctx, a: TyId, b: TyId) -> bool {
        types::fn_like(cx, a) || types::fn_like(cx, b) || can_hold(cx, a, b, &self.memo)
    }

    fn add(&mut self, cx: &mut Ctx, d: DefId, mut h: Holder) {
        if is_std(cx, d) {
            return;
        }
        let l = h.local;
        if let Some(known) = self.found.get(&(d, l)) {
            if (known.itself || !h.itself) && (!known.returned || h.returned) {
                return;
            }
            h.itself |= known.itself;
            h.returned &= known.returned;
        }
        let Some(b) = self.body(cx, d) else { return };
        if !self.changeable(cx, b.0.body.locals[l.0 as usize].ty) {
            return;
        }
        self.found.insert((d, l), h);
        self.work.push((d, h));
    }

    fn add_slot(&mut self, cx: &Ctx, g: DefId) {
        if app_slot(cx, g) {
            self.slots.insert(g);
        }
    }

    /// `e`, an expression of body `d` (none: of a module variable's initializer), makes a value of
    /// type `to` that is a holder, `returned` or not: so is what it names.
    fn made_from(
        &mut self,
        cx: &mut Ctx,
        d: Option<DefId>,
        e: &Expr,
        (to, returned): (TyId, bool),
    ) {
        if !self.changeable(cx, e.ty) {
            return;
        }
        let m = mentions(e);
        for (g, t) in m.globals {
            if self.changeable(cx, t) && self.related(cx, to, t) {
                self.add_slot(cx, g);
            }
        }
        let Some(d) = d else { return };
        let Some(b) = self.body(cx, d) else { return };
        for l in locals_of(cx, &mentions(e)) {
            let t = b.0.body.locals[l.0 as usize].ty;
            if self.changeable(cx, t) && self.related(cx, to, t) {
                self.add(
                    cx,
                    d,
                    Holder {
                        local: l,
                        itself: true,
                        returned,
                    },
                );
            }
        }
    }

    /// Is an install, whose value is the install's own, made in `e`?
    fn installs_in(&self, e: &Expr) -> bool {
        struct In<'a>(&'a FxHashSet<Span>, bool);
        impl Visit for In<'_> {
            fn expr(&mut self, e: &Expr) {
                self.1 |= matches!(e.kind, E::Call { .. }) && self.0.contains(&e.span);
            }
        }
        let mut v = In(&self.installs, false);
        walk::expr(e, &mut v);
        v.1
    }

    fn step(&mut self, cx: &mut Ctx, d: DefId, x: Holder) {
        let Some(b) = self.body(cx, d) else { return };
        let (f, parts) = &*b;
        let ty = f.body.locals[x.local.0 as usize].ty;
        let of = (ty, x.returned);
        if x.itself {
            for (ls, e) in &parts.binds {
                if ls.contains(&x.local) && !self.installs_in(e) {
                    self.made_from(cx, Some(d), e, of);
                }
            }
            for (place, value) in &parts.assigns {
                let here = matches!(base(place), Some(Base::Local(l)) if l == x.local);
                if here && !self.installs_in(value) {
                    self.made_from(cx, Some(d), value, of);
                }
            }
            for c in &parts.calls {
                if self.installs.contains(&c.span) {
                    continue;
                }
                for a in self.put_in(cx, c, x.local) {
                    self.made_from(cx, Some(d), &a, of);
                }
            }
        }
        // What a function is put in says nothing of what it captured.
        if !types::fn_like(cx, ty) {
            let kept = self.kept(cx, d, x.local);
            for &local in &kept.locals {
                self.add(
                    cx,
                    d,
                    Holder {
                        local,
                        itself: false,
                        ..x
                    },
                );
            }
            for &g in &kept.slots {
                self.add_slot(cx, g);
            }
        }
        if let Some(c) = f.captures.iter().find(|c| c.inner == x.local) {
            if let Some(&p) = self.confined.parents.get(&d) {
                self.add(
                    cx,
                    p,
                    Holder {
                        local: c.outer,
                        returned: false,
                        ..x
                    },
                );
            }
            return;
        }
        let own = f.params.iter().skip(f.captures.len());
        if let Some(i) = own.clone().position(|p| p.local == x.local) {
            for (caller, at, a) in self.given(cx, d, i) {
                let leaves = match (x.returned, caller) {
                    (true, Some(c)) => self.result_leaves(cx, c, at),
                    _ => Leaves::Otherwise,
                };
                if leaves == Leaves::Not {
                    continue;
                }
                let returned = leaves == Leaves::Returned;
                match (x.itself, base(&a), caller) {
                    (true, ..) => self.made_from(cx, caller, &a, (ty, returned)),
                    (_, Some(Base::Local(local)), Some(c)) => self.add(
                        cx,
                        c,
                        Holder {
                            local,
                            itself: false,
                            returned,
                        },
                    ),
                    (_, Some(Base::Slot(g)), _) => self.add_slot(cx, g),
                    _ => {}
                }
            }
        }
    }

    /// How what the call at `at` in body `c` gives leaves that body.
    fn result_leaves(&mut self, cx: &mut Ctx, c: DefId, at: Span) -> Leaves {
        if let Some(&r) = self.results.get(&(c, at)) {
            return r;
        }
        let r = self.confined.result_leaves(cx, c, at);
        self.results.insert((c, at), r);
        r
    }

    /// What the calls of function `d` give its parameter `i`, each with the body of the call (none:
    /// a module variable's initializer) and its place.
    fn given(&mut self, cx: &Ctx, d: DefId, i: usize) -> Vec<(Option<DefId>, Span, Expr)> {
        let mut out = vec![];
        for u in self.uses.of(Code::Fn(d)) {
            if u.way == Way::Value {
                continue;
            }
            let mut v = CallsAt(u.span, vec![]);
            let caller = match u.from {
                Code::Fn(c) => {
                    if let Some(b) = self.body(cx, c) {
                        walk::block(&b.0.body.block, &mut v);
                    }
                    Some(c)
                }
                Code::Slot(g) => {
                    if let Some(e) = initializer(cx, g) {
                        walk::expr(e, &mut v);
                    }
                    None
                }
                Code::Fields(_) => continue,
            };
            for e in v.1 {
                match (e.kind, u.way) {
                    (E::Call { args, .. }, Way::Call) => {
                        out.extend(args.into_iter().nth(i).map(|a| (caller, e.span, a)))
                    }
                    // The object made comes first.
                    (E::New { args, .. }, Way::Call) => {
                        let a = i.checked_sub(1).and_then(|i| args.into_iter().nth(i));
                        out.extend(a.map(|a| (caller, e.span, a)));
                    }
                    // What a collection or a promise holds.
                    (E::Call { args, .. }, _) => {
                        out.extend(args.into_iter().next().map(|a| (caller, e.span, a)))
                    }
                    _ => {}
                }
            }
        }
        for (c, e) in self.by_value.get(&d).into_iter().flatten() {
            if let E::Call { args, .. } = &e.kind {
                out.extend(args.get(i).map(|a| (Some(*c), e.span, a.clone())));
            }
        }
        out
    }

    /// The parameters that the call at `at` in body `f` gives what variable `l` holds: of the
    /// functions it runs, but for what a function value captured.
    pub(super) fn given_on(
        &mut self,
        cx: &mut Ctx,
        f: &FnDef,
        at: Span,
        l: LocalId,
    ) -> Vec<(DefId, Holder)> {
        let mut calls = CallsAt(at, vec![]);
        walk::block(&f.body.block, &mut calls);
        let has = FxHashSet::from_iter([l]);
        let mut out = vec![];
        for c in calls.1 {
            let (E::Call { args, .. } | E::New { args, .. }) = &c.kind else {
                continue;
            };
            let Some(fns) = self.callees(cx, &c) else {
                continue;
            };
            for (i, a) in args.iter().enumerate() {
                if types::fn_like(cx, a.ty) || !self.names(cx, a, &has) {
                    continue;
                }
                for &(k, by) in &fns {
                    if let Some(local) = self.param(cx, (k, by), i) {
                        out.push((
                            k,
                            Holder {
                                local,
                                itself: true,
                                returned: false,
                            },
                        ));
                    }
                }
            }
        }
        out
    }

    /// The functions of the program `c` may run, each with where its parameters start beside the
    /// call's arguments: 1, after the object a `new` makes, -1, the object isn't given to a function
    /// that a literal stores. `None`: a library's method, which may put its arguments in its object.
    fn callees(&mut self, cx: &mut Ctx, c: &Expr) -> Option<Vec<(DefId, isize)>> {
        match &c.kind {
            E::New { def, .. } => Some(constructor(cx, *def).map(|k| (k, 1)).into_iter().collect()),
            E::Call { callee, args } => match callee {
                Callee::Intrinsic(_) => None,
                Callee::Def(d, _) if is_std(cx, *d) => None,
                Callee::Def(..) | Callee::Indirect(_) => {
                    let t = call_targets(cx, self.lits, callee, args).into_iter();
                    Some(t.filter(|&d| !is_std(cx, d)).map(|d| (d, 0)).collect())
                }
                _ => {
                    let t = targets::method_targets(cx, self.lits, callee, args);
                    let t = t.into_iter().flatten().filter(|&(d, _)| !is_std(cx, d));
                    Some(t.map(|(d, skip)| (d, -(skip as isize))).collect())
                }
            },
            _ => Some(vec![]),
        }
    }

    /// The arguments of call `c` that it may put in what `l`, another one, holds.
    fn put_in(&mut self, cx: &mut Ctx, c: &Expr, l: LocalId) -> Vec<Expr> {
        let (E::Call { args, .. } | E::New { args, .. }) = &c.kind else {
            return vec![];
        };
        let at: Vec<usize> = (0..args.len())
            .filter(|&i| matches!(base(&args[i]), Some(Base::Local(x)) if x == l))
            .collect();
        if at.is_empty() || args.len() < 2 {
            return vec![];
        }
        let Some(fns) = self.callees(cx, c) else {
            return match at.contains(&0) {
                true => args[1..].to_vec(),
                false => vec![],
            };
        };
        let mut out = vec![];
        for (j, a) in args.iter().enumerate() {
            if at.contains(&j) || !self.changeable(cx, a.ty) {
                continue;
            }
            let puts = fns.iter().any(|&k| {
                let Some(p) = self.param(cx, k, j) else {
                    return false;
                };
                let kept = self.kept(cx, k.0, p);
                at.iter().any(|&i| {
                    let to = self.param(cx, k, i);
                    to.is_some_and(|to| kept.locals.contains(&to))
                })
            });
            if puts {
                out.push(a.clone());
            }
        }
        out
    }

    /// The variable of function `k` that argument `i` of a call of it gives ([`Self::callees`]).
    fn param(&mut self, cx: &Ctx, (k, by): (DefId, isize), i: usize) -> Option<LocalId> {
        let (b, i) = (self.body(cx, k)?, i.checked_add_signed(by)?);
        b.0.params.get(b.0.captures.len() + i).map(|p| p.local)
    }

    /// What body `d` puts what its variable `l` holds in (module docs).
    fn kept(&mut self, cx: &mut Ctx, d: DefId, l: LocalId) -> Rc<Kept> {
        if let Some(k) = self.kept.get(&(d, l)) {
            return k.clone();
        }
        // A recursive call puts it nowhere else.
        self.kept.insert((d, l), Rc::default());
        let Some(b) = self.body(cx, d) else {
            return Rc::default();
        };
        let (f, parts) = &*b;
        let ty = |l: LocalId| f.body.locals[l.0 as usize].ty;
        let root = ty(l);
        let mut out = Kept::default();
        let mut has: FxHashSet<LocalId> = FxHashSet::from_iter([l]);
        loop {
            let before = (has.len(), out.locals.len(), out.slots.len());
            for (ls, e) in &parts.binds {
                if self.names(cx, e, &has) && !self.installs_in(e) {
                    for &x in ls {
                        if !has.contains(&x)
                            && self.changeable(cx, ty(x))
                            && self.related(cx, ty(x), root)
                        {
                            has.insert(x);
                        }
                    }
                }
            }
            for (place, value) in &parts.assigns {
                if !self.names(cx, value, &has) {
                    continue;
                }
                match base(place) {
                    Some(Base::Local(x)) => {
                        has.insert(x);
                        let captured = f.captures.iter().any(|c| c.inner == x);
                        if captured || !matches!(place.kind, E::Local(..)) {
                            out.locals.insert(x);
                        }
                    }
                    Some(Base::Slot(g)) => {
                        out.slots.insert(g);
                    }
                    None => {}
                }
            }
            for c in &parts.calls {
                self.call_keeps(cx, c, &mut has, &mut out);
            }
            for &k in &parts.closures {
                let Some(kb) = self.body(cx, k) else { continue };
                for c in &kb.0.captures {
                    if !has.contains(&c.outer) {
                        continue;
                    }
                    let kept = self.kept(cx, k, c.inner);
                    out.slots.extend(&kept.slots);
                    for o in
                        kb.0.captures
                            .iter()
                            .filter(|o| kept.locals.contains(&o.inner))
                    {
                        has.insert(o.outer);
                        out.locals.insert(o.outer);
                    }
                }
            }
            if before == (has.len(), out.locals.len(), out.slots.len()) {
                break;
            }
        }
        out.locals.remove(&l);
        let out = Rc::new(out);
        self.kept.insert((d, l), out.clone());
        out
    }

    /// Does `e` name one of `has`, and may its value hold it?
    fn names(&self, cx: &mut Ctx, e: &Expr, has: &FxHashSet<LocalId>) -> bool {
        self.changeable(cx, e.ty) && (locals_of(cx, &mentions(e)).iter()).any(|l| has.contains(l))
    }

    /// Adds what call `c` puts one of `has` in.
    fn call_keeps(&mut self, cx: &mut Ctx, c: &Expr, has: &mut FxHashSet<LocalId>, out: &mut Kept) {
        let (E::Call { args, .. } | E::New { args, .. }) = &c.kind else {
            return;
        };
        if self.installs.contains(&c.span) {
            return;
        }
        let with: Vec<usize> = (0..args.len())
            .filter(|&i| self.names(cx, &args[i], has))
            .collect();
        if with.is_empty() {
            return;
        }
        let mut into: Vec<usize> = vec![];
        match self.callees(cx, c) {
            None => {
                if with.iter().any(|&i| i > 0) {
                    into.push(0);
                }
            }
            Some(fns) => {
                for k in fns {
                    for &i in &with {
                        let Some(p) = self.param(cx, k, i) else {
                            continue;
                        };
                        let kept = self.kept(cx, k.0, p);
                        out.slots.extend(&kept.slots);
                        for j in 0..args.len() {
                            let q = self.param(cx, k, j);
                            if j != i && q.is_some_and(|q| kept.locals.contains(&q)) {
                                into.push(j);
                            }
                        }
                    }
                }
            }
        }
        for i in into {
            match base(&args[i]) {
                Some(Base::Local(x)) => {
                    has.insert(x);
                    out.locals.insert(x);
                }
                Some(Base::Slot(g)) => {
                    out.slots.insert(g);
                }
                None => {}
            }
        }
    }
}

fn is_std(cx: &Ctx, d: DefId) -> bool {
    cx.try_fn(d).is_none_or(|i| cx.modules[i.module].is_std)
}
