//! Changes a spawned call makes to a value the program goes on using (#2014). A task works on a
//! copy of what it is given while the program still holds it (`super::super::boundary`), so a
//! change it makes there is lost, where Node keeps it: `await spawn(work(c)); c.n`. Reported for
//! `spawn`'s operand:
//!
//! - **a call** `spawn(work(c))`, `spawn(c.load())`: a change the function makes to what the
//!   argument (or the receiver) reaches, found as [`super::changes`] finds a handler's. Through an
//!   interface, an overridden method or a function value, where every function the call may run is
//!   known and each makes one: a call that may change nothing is not refused. Nor is one that may
//!   run a function that is not async, which works on the values themselves (velt_vir
//!   `async_fn/ask.rs`), and so does the call it returns (`spawn(go())` of `go = () => work(c)`).
//! - **an async closure** `spawn(async () => { c.add(1); })`: a change it makes to a capture through
//!   a call, an element or another closure ([`super::reports`] has those it writes itself).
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
use crate::hir::{Callee, Def, DefId, Expr, ExprKind as E, FnDef, LocalId, TyId, TyKind};
use crate::ownership::local_closures::walk;

use super::change_messages::{text, written_call};
use super::changes::{callee_changes, changes, in_library, Memo, Root, Roots};
use super::fed::Field;
use super::fn_names::callee_name;
use super::held_types::shares;
use super::reach::{plain, reaches};
use super::targets::{self, Read, Target};

mod anew;
pub(super) use anew::NewValues;
mod body;
pub(super) use body::given_closures;
mod flow;
mod handed_over;
mod handed_to;
mod literal_edit;
mod own_method;
mod report;
mod sent;
pub(super) use sent::check_sent;
mod touched;
mod uses;

use body::{
    closure_names, gives_calls, module_part, Called, CallsOf, Handing, InitOf, Spawns, Used,
};
use flow::{unshared, Spawned};
use report::report;
use touched::{as_added, container, is_added, is_element, Touched};
use uses::{part_of, Uses};

pub(crate) use handed_over::check_changes_after_handover;
pub(super) use handed_over::{installed_value, one_object};
pub(crate) use literal_edit::literals_tell;
pub(super) use own_method::own_method;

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
    /// It is made to each element of what is given (`jobs.map((j) => spawn(run(j)))`).
    each: bool,
    /// What the call gives is what the tasks give, and none of the elements ([`body::gives_calls`]).
    results: bool,
}

/// Report the changes spawned calls lose (module docs). After the captures' and arguments' modes
/// are final: a value moved into the task is the task's own.
pub(crate) fn check_spawned_changes(cx: &mut Ctx) {
    cx.local_async = Default::default();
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
    let lits = super::WholeProgram::literals(cx);
    // First as if any field might hold what is stored nowhere: that finds every change there is
    // and more, and the fields' scan reads the whole program (`fed.rs`).
    let mut reported = FxHashSet::default();
    let on = (fns.as_slice(), sites.as_slice(), &lits);
    let mut kept = Kept::default();
    if !check_sites(cx, on, None, (true, &mut kept), &mut reported).0 {
        return;
    }
    let keyed = super::keyed::keyed_fields(cx, &lits, &[]);
    let fed = Rc::new(super::WholeProgram::fed(cx, keyed.keys().copied()));
    let fed: Fed = (Rc::new(keyed), fed);
    // (Asked with the fields now.)
    kept.uses.clear();
    // The errors, then what is only warned about.
    if check_sites(cx, on, Some(fed.clone()), (false, &mut kept), &mut reported).1 {
        check_sites(cx, on, Some(fed), (true, &mut kept), &mut reported);
    }
}

/// What one look at the calls leaves to the next ([`check_sites`]): the order the bodies run in is the same.
#[derive(Default)]
struct Kept {
    uses: FxHashMap<DefId, Uses>,
    touched: Touched,
}

/// The fields that may hold a value stored in them ([`Memo::fed`], [`Memo::fed_sites`]).
type Fed = (
    Rc<FxHashMap<Field, super::keyed::Site>>,
    Rc<Option<FxHashSet<Field>>>,
);

/// The program's functions, the calls that start a task, and its literals.
type Sites<'a> = (
    &'a [DefId],
    &'a [(DefId, Expr, Span)],
    &'a Rc<targets::Literals>,
);

/// Whether the calls at `sites` in `fns`, or of functions that hand a parameter to one, lose a
/// change; reported when the fields are known (`fed`). `warned`: also one that is only
/// warned about, and whether such a one was left out.
fn check_sites(
    cx: &mut Ctx,
    (fns, sites, lits): Sites,
    fed: Option<Fed>,
    (warned, kept): (bool, &mut Kept),
    reported: &mut FxHashSet<(Span, String)>,
) -> (bool, bool) {
    let report = fed.is_some();
    let (keyed, fed) = fed.unwrap_or_default();
    kept.touched.again(warned);
    let mut memo = Memo {
        fed,
        fed_sites: keyed,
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
        reported,
        uses: &mut kept.uses,
        touched: &mut kept.touched,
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
    // What is called by a name that a closure has in another one is only warned about.
    let named = match warned && !all.grew.is_empty() {
        true => closure_names(cx, fns),
        false => FxHashMap::default(),
    };
    for ((d, _), k) in &named {
        let list = callers.entry(*k).or_default();
        if !list.contains(d) {
            list.push(*d);
        }
    }
    while let Some(g) = all.grew.pop() {
        for &d in callers.get(&g).into_iter().flatten() {
            let mut calls = vec![];
            if let Some(Def::Fn(f)) = &cx.defs[d.0 as usize] {
                let named = (named.iter()).filter(|(at, k)| at.0 == d && **k == g);
                let named = named.map(|(at, _)| at.1).collect();
                let (held, found) = (vec![], &mut calls);
                walk::block(
                    &f.body.block,
                    &mut CallsOf {
                        of: g,
                        held,
                        named,
                        found,
                    },
                );
            }
            let results = warned && gives_calls(cx, g);
            for (args, at) in calls {
                let of = all.handed.get(&g).cloned().unwrap_or_default();
                let captured = all.captured.get(&g).cloned().unwrap_or_default();
                in_body(cx, d, at, &mut all, |s| {
                    s.handed_on(&args, &of, results);
                    s.captured_on(&args, &captured);
                });
            }
        }
        if all.lost && !report {
            return (true, false);
        }
    }
    (all.lost, all.touched.left)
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
    reported: &'m mut FxHashSet<(Span, String)>,
    uses: &'m mut FxHashMap<DefId, Uses>,
    touched: &'m mut Touched,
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
        // (A parameter without a name is only handed on, as a warning: a pattern's, or of a closure that
        // passes its arguments to another.)
        let hidden = name.starts_with(['#', '<']);
        let handed = matches!(x.root, Whose::Local(l) if param(l).is_some_and(|p| p >= captures));
        if hidden && !(handed && touched.warned) {
            touched.left |= handed;
            continue;
        }
        let mut used = None;
        let mut parts = vec![];
        for p in &x.parts {
            let added = is_added(p);
            let p = &p[usize::from(added)..];
            let by_type = part_of(cx, &x, ty, p);
            let Some((mut changed, whole)) = by_type.or_else(|| uses.named_part(cx, &x, ty, p))
            else {
                continue;
            };
            let written = changed.written();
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
                whole: whole || touched.warned && x.each,
                loose: touched.warned,
                // (Not when it is only asked whether there is anything: that answer is for the errors too.)
                precise: *say && touched.warned,
                results: x.results,
                early: x.early,
                written: added.then_some(written.as_slice()),
            };
            let mut how = uses.after(x.root, s, &mut |i, rest| touched.of(cx, i, rest));
            // The next turn gives the same elements to tasks again: lost where those read them.
            if let (Some(Used::NextTurn), true) = (how, s.precise && !whole && x.each) {
                let mut ask = |i, rest: &[String]| touched.reads_first(cx, i, rest, 0);
                how = how.filter(|_| uses.reads_again(x.root, s, &mut ask));
            }
            // (Of an element another may be read there.)
            let asks = !added || !written.iter().any(|f| is_element(f));
            if let (None, Whose::Local(l), true) = (how, x.root, asks) {
                if uses.through(cx, &f, l, (s, &changed), (memo, touched)) {
                    how = Some(Used::Through);
                }
            }
            if let Some(how) = how {
                used = Some((how, changed));
                break;
            }
            // (What is only warned about may say more.)
            touched.left |= *say;
            let ask = &mut |i, rest: &[String]| touched.of(cx, i, rest);
            if !uses.set_after(x.root, at, &changed.fields, ask) {
                parts.push(match added {
                    true => as_added(written),
                    false => changed.fields,
                });
            }
        }
        if let Some((how, changed)) = used {
            if hidden {
                continue;
            }
            *lost = true;
            if *say && reported.insert((x.at, name.clone())) {
                report(cx, (&name, ty), at, &x, (how, &changed), touched.warned);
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

/// The search of one `spawn` in the body `f`.
struct Search<'a, 'c, 'm> {
    cx: &'a mut Ctx<'c>,
    f: &'a FnDef,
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
            E::Closure(c) => self.closure(*c),
            E::Call {
                callee: Callee::Indirect(g),
                args,
            } if args.is_empty() => match self.literal(g) {
                Some(c) if self.is_async(c) => self.closure(c),
                Some(_) => {}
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
    }

    fn is_async(&self, c: DefId) -> bool {
        matches!(&self.cx.defs[c.0 as usize], Some(Def::Fn(f)) if f.is_async)
    }

    /// The closure literal `g` is, or the `const` it reads holds.
    fn literal(&self, g: &Expr) -> Option<DefId> {
        match &unshared(g).kind {
            E::Closure(c) => Some(*c),
            E::Local(l, _) => self.held_closure(*l),
            _ => None,
        }
    }

    /// The closure literal `const` `l` holds.
    fn held_closure(&self, l: LocalId) -> Option<DefId> {
        let mut init = None;
        walk::block(&self.f.body.block, &mut InitOf(l, &mut init));
        match init.map(|e| e.kind) {
            Some(E::Closure(c)) if !self.f.body.locals[l.0 as usize].mutable => Some(c),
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
                Some(g) if !plain(self.cx, a.ty) && !shares(self.cx, a.ty, self.memo) => {
                    (Whose::Global(g), true, a.ty)
                }
                _ => match reaches(self.cx, a, &self.taint, self.memo) {
                    Some((r, direct)) => (Whose::Local(r.local), direct, r.ty),
                    None => continue,
                },
            };
            let Some(mut c) = self.changed(callee, args, i, (direct, ty)) else {
                continue;
            };
            if let Whose::Local(l) = root {
                if self.f.body.locals[l.0 as usize]
                    .name
                    .starts_with(['#', '<'])
                {
                    self.keep_given(&mut c.parts, a);
                }
            }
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
                each: false,
                results: false,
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
            if in_library(self.cx, g) || !self.is_async(g) {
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

    /// The changes the async closure `c`, run by the task, makes to what it captured, and those a
    /// closure it captured and calls makes through an interface: no such value is watched when it goes
    /// to another task (velt_vir `glue/closure_left.rs`).
    fn closure(&mut self, c: DefId) {
        self.changes_of(c, false);
        let Some(Def::Fn(k)) = &self.cx.defs[c.0 as usize] else {
            return;
        };
        let caps: Vec<_> = (k.captures.iter().map(|x| (x.outer, x.inner)))
            .filter(|x| {
                matches!(
                    self.cx.ty.kind(k.body.locals[x.1 .0 as usize].ty),
                    TyKind::FnPtr { .. }
                )
            })
            .collect();
        for (outer, inner) in caps {
            let flow = self.touched.flow(self.cx, c);
            if flow.is_some_and(|f| f.calls(inner)) {
                if let Some(g) = self.held_closure(outer) {
                    self.changes_of(g, true);
                }
            }
        }
    }

    /// The changes closure `c` makes to what it captured; `seen_as`: to interface values alone.
    fn changes_of(&mut self, c: DefId, seen_as: bool) {
        let caps: Vec<LocalId> = match &self.cx.defs[c.0 as usize] {
            Some(Def::Fn(k)) => (k.captures.iter().map(|x| x.inner))
                .filter(|l| {
                    let ty = k.body.locals[l.0 as usize].ty;
                    !seen_as || matches!(self.cx.ty.kind(ty), TyKind::Dyn(..))
                })
                .collect(),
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
                && !shares(self.cx, l.ty, self.memo)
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
                each: false,
                results: false,
            });
        }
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
            Handing::Args(_) | Handing::Named(_) => false,
        };
        for x in of.iter().filter(|_| now) {
            let Whose::Local(l) = x.root else { continue };
            let root = self.whose(l);
            self.found.push(Lost { root, ..x.clone() });
        }
    }

    fn names(&self) -> Vec<String> {
        self.f.body.locals.iter().map(|l| l.name.clone()).collect()
    }
}

/// What a function does to an argument.
struct Change {
    /// The first place, as written from the argument on, and the call that changes it.
    place: String,
    via: String,
    parts: Vec<Vec<String>>,
    early: bool,
}
