//! Changes a spawned call makes to a value the program goes on using (#2014). A task works on a
//! copy of what it is given while the program still holds it (`super::super::boundary`), so a
//! change it makes there is lost, where Node keeps it: `await spawn(work(c)); c.n`. Reported for
//! `spawn`'s operand:
//!
//! - **a call** `spawn(work(c))`, `spawn(c.load())`: a change the function makes to what the
//!   argument (or the receiver) reaches, found as [`super::changes`] finds a handler's. Through an
//!   interface, an overridden method or a function value, where every function the call may run is
//!   known and each makes one: a call that may change nothing is not refused.
//! - **an async closure** `spawn(async () => { c.add(1); })`: a change it makes to a capture through
//!   a call, an element or another closure ([`super::reports`] has those it writes itself).
//! - **a call of a function that isn't async**, `spawn(go(c))` of `go(c) { return work(c); }`, or a
//!   plain closure, `spawn(() => work(c))`: that of the call it returns, which the task runs.
//!
//! Only where the program is certain to use the changed value after the `spawn` ([`flow`]): on every
//! way on from it, or somewhere the `spawn` always comes before, without another value assigned in
//! between. A read of another field than the one changed is no such use. A function that hands its
//! own parameter to the task (`start(c) { return spawn(work(c)); }`), and a closure that hands a
//! capture to it, are judged where they are called ([`Handed`], [`Captured`]).

use std::rc::Rc;

use rustc_hash::{FxHashMap, FxHashSet};

use velt_common::Span;

use crate::ctx::Ctx;
use crate::hir::{
    Block, Callee, Def, DefId, Expr, ExprKind as E, FnDef, Intrinsic, LocalId, StmtKind, TyId,
    TyKind,
};
use crate::ownership::local_closures::walk;

use super::change_messages::{text, written_call};
use super::changes::{callee_changes, callee_name, changes, in_library, Memo, Root, Roots};
use super::fed::Field;
use super::reach::{plain, reaches, sharing};
use super::targets::{self, Read, Target};

mod body;
mod flow;
mod handed_over;
mod report;
mod touched;
mod uses;

use body::{module_part, Called, CallsOf, Handing, InitOf, Returned, Spawns, Used};
use flow::Spawned;
use report::report;
use touched::{container, element, Changed, Touched, ELEMENT};
use uses::Uses;

pub(crate) use handed_over::check_changes_after_handover;

/// Of so many calls in one body it is asked what is lost: each goes through the whole body. Only
/// generated code has more.
const MAX_CALLS: usize = 400;

/// What a function does with a parameter it hands to a task.
#[derive(Clone, PartialEq)]
enum Use {
    /// The task changes parts of it: the first, as written from the parameter on (`.n`), and the call
    /// that does; the parts, and whether before the call returns.
    Changes(String, String, Vec<Vec<String>>, bool),
    /// The task runs the call the parameter, a function, returns (`(f) => spawn(f())`).
    Runs,
}

/// The parameters each function hands to a task.
type Handed = FxHashMap<DefId, Vec<(usize, Use)>>;

/// The captures each closure hands to a task that changes them.
type Captured = FxHashMap<DefId, Vec<Lost>>;

/// The value a task gets a copy of.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Whose {
    Local(LocalId),
    /// A module variable's.
    Global(DefId),
}

/// A change found: the value the program goes on using, the place changed, the call changing it.
#[derive(Clone)]
struct Lost {
    root: Whose,
    place: String,
    via: String,
    at: Span,
    /// What the task is given: a place, or a new value; its type, and the parts of it that change.
    given: Option<(Whose, Vec<String>)>,
    ty: TyId,
    parts: Vec<Vec<String>>,
    /// The change is made before the call returns.
    early: bool,
}

/// Report the changes spawned calls lose (module docs). After the captures' and arguments' modes
/// are final: a value moved into the task is the task's own.
pub(crate) fn check_spawned_changes(cx: &mut Ctx) {
    let fns: Vec<DefId> = (cx.unit_fns().into_iter())
        .filter(|&d| !in_library(cx, d))
        .collect();
    let mut sites: Vec<(DefId, Expr, Span)> = vec![];
    for &d in &fns {
        if let Some(Def::Fn(f)) = &cx.defs[d.0 as usize] {
            let mut found = vec![];
            walk::block(&f.body.block, &mut Spawns(&mut found));
            found.truncate(MAX_CALLS);
            sites.extend(found.into_iter().map(|(e, at)| (d, e, at)));
        }
    }
    if sites.is_empty() {
        return;
    }
    crate::body::lazy_std::prepare_walk(cx);
    let lits = Rc::new(targets::Literals::scan(cx));
    // First as if any field might hold what is stored nowhere: that finds every change there is
    // and more, and the fields' scan reads the whole program (`fed.rs`).
    if !check_sites(cx, &fns, &sites, &lits, None) {
        return;
    }
    let keyed = super::keyed::keyed_fields(cx, &lits, &[]);
    let fed = super::fed::fed_fields(cx, keyed.keys().copied().collect());
    check_sites(cx, &fns, &sites, &lits, Some((keyed, fed)));
}

/// The fields that may hold a value stored in them ([`Memo::fed`], [`Memo::fed_sites`]).
type Fed = (
    FxHashMap<Field, super::keyed::Site>,
    Option<FxHashSet<Field>>,
);

/// Whether the calls at `sites` in `fns`, or of functions that hand a parameter to one, lose a
/// change; reported when the fields are known (`fed`).
fn check_sites(
    cx: &mut Ctx,
    fns: &[DefId],
    sites: &[(DefId, Expr, Span)],
    lits: &Rc<targets::Literals>,
    fed: Option<Fed>,
) -> bool {
    let report = fed.is_some();
    let (keyed, fed) = fed.unwrap_or_default();
    let mut memo = Memo {
        fed: Rc::new(fed),
        fed_sites: Rc::new(keyed),
        lits: lits.clone(),
        held: true,
        exact: true,
        ..Memo::default()
    };
    let mut all = All {
        memo: &mut memo,
        report,
        lost: false,
        handed: FxHashMap::default(),
        captured: FxHashMap::default(),
        grew: vec![],
        reported: FxHashSet::default(),
        uses: FxHashMap::default(),
        touched: Touched::default(),
    };
    for (d, operand, at) in sites {
        in_body(cx, *d, *at, &mut all, |s| s.operand(operand));
    }
    // The calls of functions that hand a parameter over, and of those that pass theirs on.
    let mut callers: FxHashMap<DefId, Vec<DefId>> = FxHashMap::default();
    if !all.grew.is_empty() {
        for &d in fns {
            if let Some(Def::Fn(f)) = &cx.defs[d.0 as usize] {
                let mut called = FxHashSet::default();
                walk::block(&f.body.block, &mut Called(&mut called));
                for g in called {
                    callers.entry(g).or_default().push(d);
                }
            }
        }
    }
    while let Some(g) = all.grew.pop() {
        for &d in callers.get(&g).into_iter().flatten() {
            let mut calls = vec![];
            if let Some(Def::Fn(f)) = &cx.defs[d.0 as usize] {
                let (held, found) = (vec![], &mut calls);
                walk::block(&f.body.block, &mut CallsOf { of: g, held, found });
            }
            for (args, at) in calls {
                let of = all.handed.get(&g).cloned().unwrap_or_default();
                let captured = all.captured.get(&g).cloned().unwrap_or_default();
                in_body(cx, d, at, &mut all, |s| {
                    s.handed_on(&args, &of);
                    s.captured_on(&args, &captured);
                });
            }
        }
        if all.lost && !report {
            return true;
        }
    }
    all.lost
}

/// What the check of all sites keeps.
struct All<'m> {
    memo: &'m mut Memo,
    /// Report what is found, or only say whether there is something ([`check_sites`]).
    report: bool,
    lost: bool,
    handed: Handed,
    captured: Captured,
    /// The functions whose entry in `handed` or `captured` grew: their calls are to be looked at.
    grew: Vec<DefId>,
    reported: FxHashSet<(Span, String)>,
    uses: FxHashMap<DefId, Uses>,
    touched: Touched,
}

/// Runs `find` on the body of `d` (taken out of `cx.defs` meanwhile), and reports what it found at
/// the call at `at`: a change of a parameter is noted in `All::handed`, for `d`'s callers.
fn in_body(cx: &mut Ctx, d: DefId, at: Span, all: &mut All, find: impl Fn(&mut Search)) {
    let Some(Def::Fn(f)) = cx.defs[d.0 as usize].take() else {
        return;
    };
    let mut uses = match all.uses.remove(&d) {
        Some(u) => u,
        None => Uses::new(cx, &f, all.memo),
    };
    let All {
        memo,
        report: say,
        lost,
        handed,
        captured,
        grew,
        reported,
        touched,
        ..
    } = all;
    let mut found = vec![];
    let mut runs = vec![];
    // What each local is by itself, then what the values it was made of are: `xs[0]` of
    // `xs = [c]` is a part of `xs`, and `c`.
    for taint in [uses.own.clone(), uses.holders.clone()] {
        let mut s = Search {
            cx: &mut *cx,
            f: &f,
            at,
            taint,
            memo,
            touched,
            found: vec![],
            runs: vec![],
        };
        find(&mut s);
        found.extend(s.found);
        runs.extend(s.runs);
    }
    let captures = f.captures.len();
    let param = |l: LocalId| f.params.iter().position(|p| p.local == l);
    let mut hand = |p: Option<usize>, u: Use| {
        let Some(p) = p.and_then(|i| i.checked_sub(captures)) else {
            return;
        };
        let list = handed.entry(d).or_default();
        let same = |x: &(usize, Use)| x.0 == p && (x.1 == Use::Runs) == (u == Use::Runs);
        if !list.iter().any(same) {
            list.push((p, u));
            grew.push(d);
        }
    };
    for l in runs {
        hand(param(l), Use::Runs);
    }
    let mut kept = false;
    for x in found {
        let (name, ty) = match x.root {
            // A write to a frozen object throws, there as here.
            Whose::Local(l) if uses.freezes(l) => continue,
            Whose::Local(l) => {
                let local = &f.body.locals[l.0 as usize];
                // A closure may assign it, whenever that runs.
                if local.boxed {
                    continue;
                }
                (local.name.clone(), local.ty)
            }
            Whose::Global(g) => match cx.global(g) {
                Some(v) => (v.name.clone(), v.ty),
                None => continue,
            },
        };
        if name.starts_with(['#', '<']) {
            continue;
        }
        let mut used = None;
        let mut parts = vec![];
        for p in &x.parts {
            let Some((changed, whole)) = part_of(cx, &x, ty, p) else {
                continue;
            };
            // Given by another name, the value may not be `root`'s any more.
            let named = x.given.as_ref().is_some_and(|(g, _)| *g == x.root);
            let moved = |w: Whose| matches!(w, Whose::Local(l) if uses.reassigned(l));
            if !named {
                let by = x.given.as_ref().is_some_and(|(g, _)| moved(*g));
                if by || moved(x.root) || uses.is_set(x.root, &changed.fields) {
                    continue;
                }
            }
            if uses.replaced_within(x.root, at, &changed.fields) {
                continue;
            }
            let s = Spawned {
                at,
                fields: &changed.fields,
                whole,
                early: x.early,
            };
            let mut how = uses.after(x.root, s, &mut |i, rest| touched.of(cx, i, rest));
            if let (None, Whose::Local(l)) = (how, x.root) {
                if uses.through(cx, &f, l, (s, &changed), (memo, touched)) {
                    how = Some(Used::Through);
                }
            }
            if let Some(how) = how {
                used = Some((how, changed));
                break;
            }
            let ask = &mut |i, rest: &[String]| touched.of(cx, i, rest);
            if !uses.set_after(x.root, at, &changed.fields, ask) {
                parts.push(changed.fields);
            }
        }
        if let Some((how, changed)) = used {
            *lost = true;
            if *say && reported.insert((x.at, name.clone())) {
                report(cx, (&name, ty), at, &x, (how, &changed));
            }
            continue;
        }
        if parts.is_empty() {
            continue;
        }
        if let Whose::Local(l) = x.root {
            if uses.reassigned(l) {
                continue;
            }
            let early = x.early && !uses.late();
            // A captured value: the body that made the closure may read it after its call.
            if let Some(c) = param(l).filter(|p| *p < captures) {
                let list = captured.entry(d).or_default();
                let root = Whose::Local(f.captures[c].outer);
                if !list.iter().any(|y| y.root == root) {
                    list.push(Lost {
                        root,
                        given: Some((root, vec![])),
                        ty,
                        parts,
                        early,
                        ..x
                    });
                    kept = true;
                }
                continue;
            }
            let rest = x.place.strip_prefix(&name).unwrap_or("").to_string();
            hand(param(l), Use::Changes(rest, x.via, parts, early));
        }
    }
    if kept {
        grew.push(d);
    }
    cx.defs[d.0 as usize] = Some(Def::Fn(f));
    all.uses.insert(d, uses);
}

/// The search of one `spawn` (at `at`) in the body `f`.
struct Search<'a, 'c, 'm> {
    cx: &'a mut Ctx<'c>,
    f: &'a FnDef,
    at: Span,
    taint: Rc<Roots>,
    memo: &'m mut Memo,
    touched: &'m mut Touched,
    found: Vec<Lost>,
    /// The function values whose call the task runs, not known here.
    runs: Vec<LocalId>,
}

impl Search<'_, '_, '_> {
    /// What the task of `spawn(p)` changes.
    fn operand(&mut self, p: &Expr) {
        match &p.kind {
            E::If { then, els, .. } => {
                self.operand(then);
                self.operand(els);
            }
            E::Block(b) if b.stmts.is_empty() => {
                if let Some(v) = &b.value {
                    self.operand(v);
                }
            }
            E::Closure(c) if self.is_async(*c) => self.closure(*c),
            E::Closure(c) => self.returned(*c, &[]),
            E::Call {
                callee: Callee::Indirect(g),
                args,
            } if args.is_empty() => match self.literal(g) {
                Some(c) if self.is_async(c) => self.closure(c),
                Some(c) => self.returned(c, &[]),
                None => {
                    if let E::Local(l, _) = unshared(g).kind {
                        self.runs.push(l);
                    }
                    self.call(p)
                }
            },
            E::Call { .. } => self.call(p),
            _ => {}
        }
        // What a function that isn't async returns: a call it didn't wait for.
        if let E::Call {
            callee: Callee::Def(d, _),
            args,
        } = &p.kind
        {
            let plain = matches!(&self.cx.defs[d.0 as usize],
                Some(Def::Fn(f)) if !f.is_async && !f.is_generator);
            if plain && !in_library(self.cx, *d) && self.found.is_empty() {
                self.returned(*d, args);
            }
        }
    }

    fn is_async(&self, c: DefId) -> bool {
        matches!(&self.cx.defs[c.0 as usize], Some(Def::Fn(f)) if f.is_async)
    }

    /// The closure literal `g` is, or the `const` it reads holds.
    fn literal(&self, g: &Expr) -> Option<DefId> {
        match &unshared(g).kind {
            E::Closure(c) => Some(*c),
            E::Local(l, _) => {
                let mut init = None;
                walk::block(&self.f.body.block, &mut InitOf(*l, &mut init));
                match init.map(|e| e.kind) {
                    Some(E::Closure(c)) if !self.f.body.locals[l.0 as usize].mutable => Some(c),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// The change the call `p` makes to each argument.
    fn call(&mut self, p: &Expr) {
        let E::Call { callee, args } = &p.kind else {
            return;
        };
        for (i, a) in args.iter().enumerate() {
            let (root, direct, ty) = match module_part(unshared(a)) {
                Some(g) if !plain(self.cx, a.ty) && !sharing(self.cx, a.ty) => {
                    (Whose::Global(g), true, a.ty)
                }
                _ => match reaches(self.cx, a, &self.taint, self.memo) {
                    Some((r, direct)) => (Whose::Local(r.local), direct, r.ty),
                    None => continue,
                },
            };
            let Some(c) = self.changed(callee, args, i, (direct, ty)) else {
                continue;
            };
            let base = match (root, text(self.cx, &self.names(), unshared(a))) {
                (Whose::Global(g), t) => match self.cx.global(g) {
                    Some(v) => t.replacen('…', &v.name, 1),
                    None => t,
                },
                (_, t) => t,
            };
            self.found.push(Lost {
                root,
                place: format!("{base}{}", c.place),
                via: c.via.replace('\u{0}', &base),
                at: a.span,
                given: flow::place(self.cx, a),
                ty: unshared(a).ty,
                parts: c.parts,
                early: c.early,
            });
        }
    }

    /// What `callee` changes of its argument `i`, whichever function runs.
    fn changed(
        &mut self,
        callee: &Callee,
        args: &[Expr],
        i: usize,
        root: (bool, TyId),
    ) -> Option<Change> {
        let lits = self.memo.lits.clone();
        let targets: Vec<Target> = match callee {
            Callee::Def(d, _) => match targets::forwarded(self.cx, &lits, *d) {
                Some(t) => t?,
                None => vec![(*d, 0)],
            },
            Callee::Virtual { .. } | Callee::Dyn { .. } | Callee::ParamMethod { .. } => {
                targets::method_targets(self.cx, &lits, callee, args)?
            }
            Callee::Indirect(g) => match self.literal(g) {
                Some(c) => vec![(c, 0)],
                None => {
                    let TyKind::FnPtr { params, .. } = self.cx.ty.kind(g.ty) else {
                        return None;
                    };
                    let want = params.clone();
                    targets::value_targets(self.cx, &lits, &want, Read::Typed, 0)?
                }
            },
            Callee::Intrinsic(_) => return None,
        };
        // Each of them: one that changes nothing may be the one that runs.
        let mut first: Option<Change> = None;
        for (g, skip) in targets {
            if in_library(self.cx, g) {
                return None;
            }
            let k = i.checked_sub(skip)?;
            let param = match &self.cx.defs[g.0 as usize] {
                Some(Def::Fn(f)) => f.params.get(f.captures.len() + k).map(|p| p.local),
                _ => None,
            };
            let parts = self.touched.certain(self.cx, (g, param?));
            // Asked first: it is the cheaper question.
            if parts.is_empty() {
                return None;
            }
            let written = callee_changes(self.cx, g, k, root, 1, self.memo)?;
            let early = !self.touched.late(self.cx, g);
            if let Some(c) = &mut first {
                c.parts.retain(|p| parts.contains(p));
                c.early &= early;
                continue;
            }
            {
                let place = written.split_once('.').map(|(_, r)| format!(".{r}"));
                let (name, method) = callee_name(self.cx, g).unwrap_or_default();
                let via = match callee {
                    Callee::Indirect(_) => "…(…)".to_string(),
                    _ => written_call(self.cx, g, (&name, method && i == 0), "\u{0}"),
                };
                let place = place.unwrap_or_default();
                first = Some(Change {
                    place,
                    via,
                    parts,
                    early,
                });
            }
        }
        first.filter(|c| !c.parts.is_empty())
    }

    /// The changes the async closure `c`, run by the task, makes to what it captured.
    fn closure(&mut self, c: DefId) {
        let caps: Vec<LocalId> = match &self.cx.defs[c.0 as usize] {
            Some(Def::Fn(k)) => k.captures.iter().map(|x| x.inner).collect(),
            _ => return,
        };
        let early = !self.touched.late(self.cx, c);
        let parts: FxHashMap<LocalId, Vec<Vec<String>>> = (caps.into_iter())
            .map(|l| (l, self.touched.certain(self.cx, (c, l))))
            .filter(|(_, parts)| !parts.is_empty())
            .collect();
        if parts.is_empty() {
            return;
        }
        let Some(Def::Fn(k)) = self.cx.defs[c.0 as usize].take() else {
            return;
        };
        self.captured(&k, parts, early);
        self.cx.defs[c.0 as usize] = Some(Def::Fn(k));
    }

    /// The changes closure `k` makes to its captures, but those reported where it writes them.
    fn captured(
        &mut self,
        k: &FnDef,
        mut parts: FxHashMap<LocalId, Vec<Vec<String>>>,
        early: bool,
    ) {
        let mut roots: Roots = FxHashMap::default();
        for cap in &k.captures {
            let l = &k.body.locals[cap.inner.0 as usize];
            let known = (self.cx.reported_mutations.iter()).any(|(n, _)| *n == l.name);
            if parts.contains_key(&cap.inner)
                && !known
                && !l.name.starts_with('#')
                && !plain(self.cx, l.ty)
                && !sharing(self.cx, l.ty)
            {
                // One made of another value is judged as its holder.
                let of = self.taint.get(&cap.outer).copied();
                let (ty, direct) = of.map_or((l.ty, true), |(r, direct)| match direct {
                    true => (l.ty, true),
                    false => (r.ty, false),
                });
                let root = Root {
                    local: cap.inner,
                    ty,
                };
                roots.insert(cap.inner, (root, direct));
            }
        }
        let mut found = vec![];
        let none = FxHashMap::default();
        changes(self.cx, k, &roots, &none, 1, self.memo, &mut found);
        for (inner, at, place, via, _) in found {
            let Some(cap) = k.captures.iter().find(|c| c.inner == inner) else {
                continue;
            };
            self.found.push(Lost {
                root: self.whose(cap.outer),
                place,
                via: via.unwrap_or_default(),
                at,
                given: Some((Whose::Local(cap.outer), vec![])),
                ty: k.body.locals[inner.0 as usize].ty,
                parts: parts.remove(&inner).unwrap_or_default(),
                early,
            });
        }
    }

    /// The changes of the calls that the function or closure `c`, which isn't async, returns
    /// (`go = () => work(c)`), in terms of what it captured and of its arguments `args`.
    /// A module variable it passes on is no copy: the call starts here.
    fn returned(&mut self, c: DefId, args: &[Expr]) {
        let Some(Def::Fn(k)) = self.cx.defs[c.0 as usize].take() else {
            return;
        };
        let calls = unstarted(&k.body.block);
        let taint = Uses::new(self.cx, &k, self.memo).own;
        let mut inner = Search {
            cx: &mut *self.cx,
            f: &k,
            at: self.at,
            taint,
            memo: &mut *self.memo,
            touched: &mut *self.touched,
            found: vec![],
            runs: vec![],
        };
        // Each of them: one that changes nothing may be the one that is returned.
        let mut all: Option<Vec<Lost>> = None;
        for e in &calls {
            inner.operand(e);
            let mut found = std::mem::take(&mut inner.found);
            if let Some(before) = &all {
                for x in &mut found {
                    x.parts.retain(|p| {
                        (before.iter()).any(|b| b.root == x.root && b.parts.contains(p))
                    });
                }
                found.retain(|x| !x.parts.is_empty());
            }
            all = Some(found);
        }
        let mut given: Vec<(usize, Use)> = vec![];
        for mut x in all.unwrap_or_default() {
            if let Some(cap) = (k.captures.iter()).find(|c| Whose::Local(c.inner) == x.root) {
                x.root = self.whose(cap.outer);
                x.given = x.given.map(|(_, fields)| (Whose::Local(cap.outer), fields));
                self.found.push(x);
                continue;
            }
            let Whose::Local(l) = x.root else { continue };
            let Some(i) = k.params.iter().position(|p| p.local == l) else {
                continue;
            };
            let Some(i) = i.checked_sub(k.captures.len()) else {
                continue;
            };
            // The parts of the parameter, where the call is given a part of it.
            let Some(parts) = parts_of_param(self.cx, &x, k.body.locals[l.0 as usize].ty) else {
                continue;
            };
            let name = &k.body.locals[l.0 as usize].name;
            let rest = x.place.strip_prefix(name.as_str()).unwrap_or("");
            given.push((i, Use::Changes(rest.to_string(), x.via, parts, x.early)));
        }
        self.cx.defs[c.0 as usize] = Some(Def::Fn(k));
        self.handed_on(&Handing::Args(args.to_vec()), &given);
    }

    /// The value local `l` is, or is a part of.
    fn whose(&self, l: LocalId) -> Whose {
        Whose::Local(self.taint.get(&l).map_or(l, |t| t.0.local))
    }

    /// A call of a closure that hands the captures `of` to a task: by its name, or by an array's,
    /// a `Map`'s or a `Set`'s method, which runs it at once.
    fn captured_on(&mut self, call: &Handing, of: &[Lost]) {
        let now = match call {
            Handing::Own => true,
            Handing::Callback(args) => args.first().is_some_and(|a| container(self.cx, a.ty)),
            Handing::Args(_) => false,
        };
        for x in of.iter().filter(|_| now) {
            let Whose::Local(l) = x.root else { continue };
            let root = self.whose(l);
            self.found.push(Lost { root, ..x.clone() });
        }
    }

    /// A call of a function that hands the parameters `of` to a task.
    fn handed_on(&mut self, call: &Handing, of: &[(usize, Use)]) {
        for (p, u) in of {
            let given: Vec<&Expr> = match call {
                Handing::Args(args) => args.get(*p).into_iter().collect(),
                // An array's method gives its callback what the array holds.
                Handing::Callback(args) => (args.iter().take(1))
                    .filter(|a| container(self.cx, a.ty))
                    .collect(),
                Handing::Own => vec![],
            };
            let parts = matches!(call, Handing::Callback(_));
            for a in given {
                match u {
                    Use::Runs => match self.literal(a) {
                        Some(c) if self.is_async(c) => self.closure(c),
                        Some(c) => self.returned(c, &[]),
                        None => {
                            if let E::Local(l, _) = unshared(a).kind {
                                self.runs.push(l);
                            }
                        }
                    },
                    Use::Changes(rest, via, changed, early) => {
                        self.changes_given(a, parts, (rest, via), (changed, *early));
                    }
                }
            }
        }
    }

    fn changes_given(
        &mut self,
        a: &Expr,
        parts: bool,
        (rest, via): (&str, &str),
        (changed, early): (&[Vec<String>], bool),
    ) {
        let Some((r, direct)) = reaches(self.cx, a, &self.taint, self.memo) else {
            return;
        };
        // Of a new value holding it (`start({ c })`), what is changed is not told apart.
        if !direct && !parts {
            return;
        }
        let base = match parts {
            true => "…".to_string(),
            false => text(self.cx, &self.names(), unshared(a)),
        };
        self.found.push(Lost {
            root: Whose::Local(r.local),
            place: format!("{base}{rest}"),
            via: via.to_string(),
            at: a.span,
            given: flow::place(self.cx, a).filter(|_| !parts),
            ty: match parts {
                true => element(self.cx, a.ty).unwrap_or(a.ty),
                false => unshared(a).ty,
            },
            parts: changed.to_vec(),
            early,
        });
    }

    fn names(&self) -> Vec<String> {
        self.f.body.locals.iter().map(|l| l.name.clone()).collect()
    }
}

/// The parts of a parameter of type `ty` that the change `x`, found from it on, changes.
fn parts_of_param(cx: &mut Ctx, x: &Lost, ty: TyId) -> Option<Vec<Vec<String>>> {
    let parts: Vec<_> = (x.parts.iter())
        .filter_map(|p| Some(part_of(cx, x, ty, p)?.0.fields))
        .collect();
    (!parts.is_empty()).then_some(parts)
}

/// The calls whose promises a function with body `b` returns as they are, for its caller to start
/// (velt_vir `async_fn/lazy_return.rs`): not from a loop or a `try`. None where it may return
/// something else.
fn unstarted(b: &Block) -> Vec<Expr> {
    let mut out: Vec<Expr> = b.value.as_deref().cloned().into_iter().collect();
    let last = out.len();
    returns_in(b, &mut out);
    let mut all = vec![];
    walk::block(b, &mut Returned(&mut all));
    let calls = out.iter().all(|e| matches!(e.kind, E::Call { .. }));
    match calls && out.len() - last == all.len() {
        true => out,
        false => vec![],
    }
}

fn returns_in(b: &Block, out: &mut Vec<Expr>) {
    for s in &b.stmts {
        match &s.kind {
            StmtKind::Return(Some(v)) => out.push(v.clone()),
            StmtKind::If { then, els, .. } => {
                returns_in(then, out);
                if let Some(e) = els {
                    returns_in(e, out);
                }
            }
            StmtKind::Block(inner) => returns_in(inner, out),
            _ => {}
        }
    }
}

/// `e` without the share made of it.
fn unshared(e: &Expr) -> &Expr {
    match &e.kind {
        E::Call {
            callee: Callee::Intrinsic(Intrinsic::Share),
            args,
        } if args.len() == 1 => unshared(&args[0]),
        E::Upcast(x) | E::WrapSome(x) | E::ToDyn { expr: x, .. } => unshared(x),
        _ => e,
    }
}

/// The part `p` of what the task of `x` is given, as one of the value it is, or is a part of, of type
/// `ty`; and whether that is the same value in the next turn of a loop.
fn part_of(cx: &mut Ctx, x: &Lost, ty: TyId, p: &[String]) -> Option<(Changed, bool)> {
    if let Some((root, before)) = &x.given {
        if *root == x.root {
            let fields = before.iter().chain(p).cloned().collect();
            let whole = !before.iter().any(|f| f == ELEMENT);
            return Some((Changed::new(cx, ty, fields), whole));
        }
    }
    let given = Changed::new(cx, x.ty, p.to_vec());
    let whole = element(cx, ty) != Some(x.ty);
    Some((given.of(cx, ty)?, whole))
}

/// What a function does to an argument.
struct Change {
    /// The first place, as written from the argument on, and the call that changes it.
    place: String,
    via: String,
    parts: Vec<Vec<String>>,
    early: bool,
}
