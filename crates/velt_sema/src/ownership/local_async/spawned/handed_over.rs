//! Changes the program makes to a value after it handed a copy of it to a task, or got a copy of one
//! (#6552, #6554), where Node has the one object. Reported where that is plain in one body
//! ([`super::flow`]); anything else stays the copy the documentation describes:
//!
//! - **after a `spawn`** (`const t = spawn(run(c)); c.n = 1; await t;`): the change comes before the
//!   body waits for anything, and the task always reads that part after it waited; or the task asks
//!   for it in the condition of a loop that waits (`while (!st.stop)`), and is awaited only later.
//!   Of a `Map` or a `Set` (`m.set(k, 1)`) it is a warning: the copy may have that entry already, or the
//!   task look at another.
//! - **after an install on the workers** (`const inst = installOnWorkers(() => c.n); c.n = 1;`), when
//!   a task that calls the function is started after the change ([`installed`]).
//! - **of what a `Mutex` gave back** (`const d = m.with((v) => v); d.n = 1;`): a change of the copy
//!   that nothing reads, nor the result of.
//!
//! What a task or the workers read through a function in a `const` they captured (`const f = () => c.n;`)
//! counts as theirs.
//!
//! A change after a send on a channel (#6553) is none: the send waits, so the receiver may have read
//! the value before the change, in Node too. Nor is an assignment that may store the value the field
//! has ([`super::flow`]'s `same`).

use std::rc::Rc;

use velt_common::{Diagnostic, Span};

use crate::ctx::Ctx;
use crate::hir::{
    Block, Callee, Def, DefId, Expr, ExprKind as E, FnDef, Intrinsic, LocalId, Stmt, StmtKind as S,
    TyId, TyKind,
};
use crate::ownership::local_closures::walk::{self, Visit};

use super::super::changes::in_library;
use super::super::labels::share_fix;
use super::flow::{place, Flow, Later};
use super::touched::{container, object, Changed, Into, Touched, ELEMENT};
use super::{unshared, Whose, MAX_CALLS};

mod carried;
mod installed;
mod replaced;

/// What a body hands over, or gets a copy of.
enum Site {
    /// `installOnWorkers` of a value.
    Installed(Expr),
    /// `spawn` of a call, or of an async closure.
    Task(Expr),
    /// The local given what the callback of `with` on this lock returns.
    Locked(LocalId, TyId, DefId),
}

struct Sites<'a, 'c>(&'a Ctx<'c>, Vec<(Site, Span)>);

impl Visit for Sites<'_, '_> {
    fn stmt(&mut self, s: &Stmt) {
        let S::Let {
            local,
            init: Some(e),
        } = &s.kind
        else {
            return;
        };
        if let E::Call {
            callee: Callee::Intrinsic(Intrinsic::MutexWith),
            args,
        } = &unshared(e).kind
        {
            if let [m, f] = args.as_slice() {
                if let E::Closure(k) = unshared(f).kind {
                    self.1.push((Site::Locked(*local, m.ty, k), e.span));
                }
            }
        }
    }

    fn expr(&mut self, e: &Expr) {
        if let E::Call {
            callee: Callee::Intrinsic(Intrinsic::Spawn | Intrinsic::SpawnHandled),
            args,
        } = &e.kind
        {
            if let Some(p) = args.first() {
                self.1.push((Site::Task(p.clone()), e.span));
            }
        }
        if let Some(x) = installed::value(self.0, e) {
            self.1.push((Site::Installed(x.clone()), e.span));
        }
    }
}

/// Does `b` hand a value to a task or the workers, or get a copy of one?
pub(super) fn hands_over(cx: &Ctx, b: &Block) -> bool {
    let mut sites = Sites(cx, vec![]);
    walk::block(b, &mut sites);
    !sites.1.is_empty()
}

/// Report such changes (module docs).
pub(crate) fn check_changes_after_handover(cx: &mut Ctx) {
    let fns: Vec<DefId> = (cx.unit_fns().into_iter())
        .filter(|&d| !in_library(cx, d))
        .collect();
    let mut touched = Touched::default();
    let mut installing = vec![];
    for d in fns {
        let Some(Def::Fn(f)) = &cx.defs[d.0 as usize] else {
            continue;
        };
        let mut sites = Sites(cx, vec![]);
        walk::block(&f.body.block, &mut sites);
        let sites = sites.1;
        if sites.is_empty() {
            continue;
        }
        if (sites.iter()).any(|(site, _)| matches!(site, Site::Installed(_))) {
            installing.push(d);
        }
        let Some(Def::Fn(f)) = cx.defs[d.0 as usize].take() else {
            continue;
        };
        let mut b = Body {
            cx,
            flow: Rc::new(Flow::new(cx, &f.body.block)),
            f: &f,
            touched: &mut touched,
            found: vec![],
        };
        for (site, at) in sites.iter().take(MAX_CALLS) {
            match site {
                Site::Task(p) => b.task(p, *at),
                Site::Installed(x) => b.installed(x, *at),
                Site::Locked(l, m, k) => b.locked(*l, *m, *k),
            }
        }
        let mut found = b.found;
        cx.defs[d.0 as usize] = Some(Def::Fn(f));
        found.sort_by_key(|x| (x.0.file, x.0.lo));
        found.dedup_by_key(|x| x.0);
        for (_, x) in found {
            cx.error(x);
        }
    }
    super::super::installed_may::warn_changes_after_install(cx, installing);
}

/// The value `e`, a call of `installOnWorkers`, installs.
pub(in crate::ownership::local_async) fn installed_value<'e>(
    cx: &Ctx,
    e: &'e Expr,
) -> Option<&'e Expr> {
    installed::value(cx, e)
}

/// Is a value of `ty` an object, of which every task has a copy of its own?
pub(in crate::ownership::local_async) fn one_object(cx: &Ctx, ty: TyId) -> bool {
    object(cx, ty) && !shares(cx, ty)
}

struct Body<'a, 'c> {
    cx: &'a Ctx<'c>,
    f: &'a FnDef,
    flow: Rc<Flow>,
    touched: &'a mut Touched,
    found: Vec<(Span, Diagnostic)>,
}

impl Body<'_, '_> {
    fn say(&mut self, at: Span, d: Diagnostic) {
        self.found.push((at, d));
    }

    /// The name and type of `v`, one the check speaks of.
    fn named(&self, v: Whose) -> Option<(String, TyId)> {
        let (name, ty) = match v {
            Whose::Local(l) => {
                let local = &self.f.body.locals[l.0 as usize];
                // A closure may assign it, whenever that runs.
                if local.boxed {
                    return None;
                }
                (local.name.clone(), local.ty)
            }
            Whose::Global(g) => {
                let v = self.cx.global(g)?;
                (v.name.clone(), v.ty)
            }
        };
        (!name.starts_with(['#', '<'])).then_some((name, ty))
    }

    /// `a`, an object handed over, as a place: whose it is and the fields up to it. Not an element,
    /// which may be another one each time.
    fn handed(&self, a: &Expr) -> Option<(Whose, Vec<String>)> {
        let (v, fields) = place(self.cx, a)?;
        let known = object(self.cx, a.ty) && !shares(self.cx, a.ty);
        (known && !fields.iter().any(|f| f == ELEMENT)).then_some((v, fields))
    }

    fn changes(&mut self, v: Whose) -> Vec<Later> {
        let (cx, touched) = (self.cx, &mut *self.touched);
        self.flow
            .changes_of(v, &mut |i| touched.certain_or_same(cx, i))
    }

    fn task(&mut self, p: &Expr, at: Span) {
        // What each value goes into: the function's parameter, or the closure's capture.
        let mut given: Vec<(Whose, Vec<String>, Into)> = vec![];
        match &unshared(p).kind {
            E::Call {
                callee: Callee::Def(g, _),
                args,
            } if !in_library(self.cx, *g) => {
                let Some(Def::Fn(f)) = &self.cx.defs[g.0 as usize] else {
                    return;
                };
                for (a, p) in args.iter().zip(&f.params) {
                    if let Some((v, fields)) = self.handed(a) {
                        given.push((v, fields, (*g, p.local)));
                    }
                }
            }
            E::Closure(k) => {
                let Some(Def::Fn(f)) = &self.cx.defs[k.0 as usize] else {
                    return;
                };
                for c in &f.captures {
                    let ty = f.body.locals[c.inner.0 as usize].ty;
                    if object(self.cx, ty) && !shares(self.cx, ty) {
                        given.push((Whose::Local(c.outer), vec![], (*k, c.inner)));
                    }
                }
                let through = self.through(*k, true);
                self.missed(through, at, installed::By::Task);
            }
            _ => return,
        }
        self.carried(p, at);
        for (v, before, into) in given {
            let Some((name, ty)) = self.named(v) else {
                continue;
            };
            let all = self.changes(v);
            // What is certain is said first: one is said of each value.
            let (may, sure): (Vec<&Later>, Vec<&Later>) =
                (all.iter().filter(|c| !c.same)).partition(|c| c.entries.is_some());
            for c in sure.into_iter().chain(may) {
                let Some(rest) = self.rest(ty, &before, c) else {
                    continue;
                };
                if self.flow.replaced_within(v, at, &c.fields) {
                    continue;
                }
                if !self.flow.follows(v, at, c, &all) || !self.misses(into, &rest, at, c) {
                    continue;
                }
                let field = rest.iter().rev().find(|f| *f != ELEMENT && !c.method);
                let old = match field {
                    Some(x) => format!("the old `{x}`"),
                    None => "the value as it was".to_string(),
                };
                let msg = format!(
                    "`{name}` is changed after the `spawn` that gave a task a copy of it: the task goes on with {old}"
                );
                let fix = share_fix(self.cx, &name, ty);
                let d = said(c, msg).with_label(at, "spawned here");
                self.say(
                    c.span,
                    d.with_note(format!("change it before the `spawn`, or {fix}")),
                );
                break;
            }
        }
    }

    /// The fields the change `c` of a value of type `ty` makes from the part at `before` on, which was
    /// handed over. `None` for a change of another part, one of an element or a `Map`'s entry, which
    /// may be another than the one read, and where the part itself is another value now.
    fn rest(&self, ty: TyId, before: &[String], c: &Later) -> Option<Vec<String>> {
        let mut rest = c.fields.strip_prefix(before)?.to_vec();
        if c.method {
            let types = Changed::types_of(self.cx, ty, &c.fields);
            let at = types.get(c.fields.len())?;
            if c.entries.is_none() && !matches!(self.cx.ty.kind(*at), TyKind::Array(_)) {
                return None;
            }
            // `xs[0]` stays what it was, `xs.length` and `xs.join()` don't, unless the method only
            // changed the order, or what an element is.
            if !c.length && c.entries.is_none() {
                return None;
            }
            rest.push("length".to_string());
        }
        (!rest.is_empty() && !rest.iter().any(|f| f == ELEMENT)).then_some(rest)
    }

    /// Does the task that gets the value as `into` miss the change `c` of `fields` of it?
    fn misses(&mut self, into: Into, fields: &[String], at: Span, c: &Later) -> bool {
        let (cx, touched) = (self.cx, &mut *self.touched);
        let Some(flow) = touched.flow(cx, into.0) else {
            return false;
        };
        let v = Whose::Local(into.1);
        if let (Some((_, key)), Some((_, path))) = (&c.entries, fields.split_last()) {
            let of = key.within(cx, into.0, &self.flow);
            let ask = &mut |i: Into, rest: &[String]| {
                touched.reads_entries(cx, i, rest, &of.within(cx, i.0, &flow))
            };
            return self.flow.at_once(at, c) && flow.reads_entries(v, (path, &of), true, ask);
        }
        let ask = &mut |i, rest: &[String]| touched.of(cx, i, rest);
        self.flow.at_once(at, c) && flow.reads_late(v, fields, ask)
            || self.flow.before_it_ends(at, c) && flow.polls(v, fields, ask)
    }

    fn locked(&mut self, l: LocalId, lock: TyId, k: DefId) {
        let v = Whose::Local(l);
        let Some((name, ty)) = self.named(v) else {
            return;
        };
        let Some(Def::Fn(f)) = &self.cx.defs[k.0 as usize] else {
            return;
        };
        let held = f.params.get(f.captures.len()).map(|p| p.local);
        let whose = |e: &Expr| place(self.cx, e).map(|(w, _)| w) == held.map(Whose::Local);
        let given = returned(&f.body.block);
        let copy = held.is_some() && !given.is_empty() && given.iter().all(whose);
        let kept = object(self.cx, ty) && !shares(self.cx, ty);
        if !copy || !kept || self.flow.reassigned(l) || captured(&self.f.body.block, self.cx, l) {
            return;
        }
        let all = self.changes(v);
        let first = all.iter().find(|c| !c.same);
        let Some(c) = first.filter(|_| self.flow.unread_after(v, &all)) else {
            return;
        };
        let (what, with) = match self.cx.is_rwlock(lock) {
            true => ("`RwLock`", "write"),
            false => ("`Mutex`", "with"),
        };
        let msg = format!(
            "`{name}` is a copy of what the {what} holds, and nothing reads this change of it: the change is lost"
        );
        self.say(
            c.span,
            Diagnostic::error(msg, c.span).with_note(format!(
                "change it inside `{with}`, which gets the value itself"
            )),
        );
    }
}

/// What is said of the change `c`: a warning where the copy may have what it changes already, or the
/// reader look at another entry.
fn said(c: &Later, msg: String) -> Diagnostic {
    match c.entries {
        Some(_) => Diagnostic::warning(msg, c.span),
        None => Diagnostic::error(msg, c.span),
    }
}

/// Is a value of `ty` one object for every task?
fn shares(cx: &Ctx, ty: TyId) -> bool {
    match cx.ty.kind(ty) {
        TyKind::Option(t, _) => shares(cx, *t),
        TyKind::Shared(_) => true,
        // A library's class is an array, a `Map` or a `Set`, or not known here.
        TyKind::Adt(d, _) => {
            !container(cx, ty) && cx.adt(*d).is_none_or(|a| cx.scopes[a.module].is_library)
        }
        TyKind::Array(_) | TyKind::Tuple(_) => false,
        _ => true,
    }
}

/// The values a callback gives back.
fn returned(b: &Block) -> Vec<Expr> {
    struct Returns(Vec<Expr>);
    impl Visit for Returns {
        fn stmt(&mut self, s: &Stmt) {
            if let S::Return(Some(e)) = &s.kind {
                self.0.push(e.clone());
            }
        }
    }
    let mut r = Returns(b.value.as_deref().cloned().into_iter().collect());
    walk::block(b, &mut r);
    r.0
}

/// Does a closure of `b` capture `l`?
fn captured(b: &Block, cx: &Ctx, l: LocalId) -> bool {
    struct Captures<'a, 'c>(&'a Ctx<'c>, LocalId, bool);
    impl Visit for Captures<'_, '_> {
        fn expr(&mut self, e: &Expr) {
            if let E::Closure(k) = &e.kind {
                if let Some(Def::Fn(f)) = &self.0.defs[k.0 as usize] {
                    self.2 |= f.captures.iter().any(|c| c.outer == self.1);
                }
            }
        }
    }
    let mut c = Captures(cx, l, false);
    walk::block(b, &mut c);
    c.2
}
