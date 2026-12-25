//! Changes the program makes to a value after it handed a copy of it to a task, or got a copy of one
//! (#6552, #6553, #6554), where Node has the one object. Reported where that is plain in one body
//! ([`super::flow`]); anything else stays the copy the documentation describes:
//!
//! - **after a `spawn`** (`const t = spawn(run(c)); c.n = 1; await t;`): the change comes before the
//!   body waits for anything, and the task always reads that part after it waited; or the task asks
//!   for it in the condition of a loop that waits (`while (!st.stop)`), and is awaited only later.
//! - **after a send** (`await ch.send(c); c.n = 1; use(c)`): the value sent is changed and used again,
//!   and code of the program that receives such a value reads that part. Not a change another send
//!   of the value may follow, in the next turn of a loop too: it fills it again for that one.
//! - **of what a `Mutex` gave back** (`const d = m.with((v) => v); d.n = 1;`): a change of the copy
//!   that nothing reads.

use std::rc::Rc;

use rustc_hash::FxHashMap;
use velt_common::{Diagnostic, Span};

use crate::ctx::Ctx;
use crate::hir::{
    Block, Callee, Def, DefId, Expr, ExprKind as E, FnDef, Intrinsic, LocalId, Stmt, StmtKind as S,
    TyId, TyKind,
};
use crate::ownership::local_closures::walk::{self, Visit};

use super::super::change_messages::field_name;
use super::super::changes::in_library;
use super::super::labels::share_fix;
use super::super::reach::bindings;
use super::flow::{place, Flow, Later};
use super::touched::{container, object, Changed, Into, Touched, ELEMENT};
use super::{unshared, Whose, MAX_CALLS};

/// What a body hands over, or gets a copy of.
enum Site {
    /// `spawn` of a call, or of an async closure.
    Task(Expr),
    /// The argument of a call that sends it on a channel.
    Sent(Expr),
    /// The local given what the callback of `with` on this lock returns.
    Locked(LocalId, TyId, DefId),
}

struct Sites<'a> {
    senders: &'a FxHashMap<DefId, Vec<usize>>,
    out: Vec<(Site, Span)>,
}

impl Visit for Sites<'_> {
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
                    self.out.push((Site::Locked(*local, m.ty, k), e.span));
                }
            }
        }
    }

    fn expr(&mut self, e: &Expr) {
        let E::Call { callee, args } = &e.kind else {
            return;
        };
        match callee {
            Callee::Intrinsic(Intrinsic::Spawn | Intrinsic::SpawnHandled) => {
                if let Some(p) = args.first() {
                    self.out.push((Site::Task(p.clone()), e.span));
                }
            }
            Callee::Def(g, _) => {
                for &p in self.senders.get(g).into_iter().flatten() {
                    if let Some(a) = args.get(p) {
                        self.out.push((Site::Sent(a.clone()), e.span));
                    }
                }
            }
            _ => {}
        }
    }
}

/// Report such changes (module docs). `senders`: the functions that send a parameter on a channel.
pub(crate) fn check_changes_after_handover(cx: &mut Ctx, senders: &FxHashMap<DefId, Vec<usize>>) {
    let fns: Vec<DefId> = (cx.unit_fns().into_iter())
        .filter(|&d| !in_library(cx, d))
        .collect();
    let mut touched = Touched::default();
    for d in fns {
        let Some(Def::Fn(f)) = &cx.defs[d.0 as usize] else {
            continue;
        };
        let mut sites = Sites {
            senders,
            out: vec![],
        };
        walk::block(&f.body.block, &mut sites);
        if sites.out.is_empty() {
            continue;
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
        // Where each value is sent.
        let mut sends: Vec<(Whose, Span)> = vec![];
        for (site, at) in &sites.out {
            if let Site::Sent(a) = site {
                sends.extend(place(b.cx, a).map(|(v, _)| (v, *at)));
            }
        }
        for (site, at) in sites.out.iter().take(MAX_CALLS) {
            match site {
                Site::Task(p) => b.task(p, *at),
                Site::Sent(a) => b.sent(a, *at, &sends),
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
        self.flow.changes_of(v, &mut |i| touched.certain(cx, i))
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
            }
            _ => return,
        }
        for (v, before, into) in given {
            let Some((name, ty)) = self.named(v) else {
                continue;
            };
            let all = self.changes(v);
            for c in &all {
                let Some(rest) = self.rest(ty, &before, c) else {
                    continue;
                };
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
                let d = Diagnostic::error(msg, c.span).with_label(at, "spawned here");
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
            if !matches!(self.cx.ty.kind(*at), TyKind::Array(_)) {
                return None;
            }
            // `xs[0]` stays what it was, `xs.length` and `xs.join()` don't.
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
        let ask = &mut |i, rest: &[String]| touched.of(cx, i, rest);
        self.flow.at_once(at, c) && flow.reads_late(v, fields, ask)
            || self.flow.before_it_ends(at, c) && flow.polls(v, fields, ask)
    }

    fn sent(&mut self, a: &Expr, at: Span, sends: &[(Whose, Span)]) {
        let Some((v, before)) = self.handed(a) else {
            return;
        };
        let Some((name, ty)) = self.named(v) else {
            return;
        };
        let all = self.changes(v);
        for c in &all {
            let Some(rest) = self.rest(ty, &before, c) else {
                continue;
            };
            // By any name of a value: which one a send gives isn't told apart from this one.
            let others: Vec<Span> = (sends.iter())
                .filter(|(w, _)| *w == v || matches!(w, Whose::Local(l) if self.flow.is_part(*l)))
                .map(|(_, s)| *s)
                .collect();
            if self.flow.may_call_after(v, c, &others)
                || !self.flow.follows(v, at, c, &all)
                || !self.received(a.ty, &rest)
            {
                continue;
            }
            let (cx, touched) = (self.cx, &mut *self.touched);
            let ask = &mut |i, rest: &[String]| touched.of(cx, i, rest);
            if !self.flow.used_after(v, &before, c, ask) {
                continue;
            }
            let msg = format!(
                "`{name}` is changed after it was sent on a channel, which gave the receiver a copy: the receiver doesn't see the change"
            );
            let fix = share_fix(self.cx, &name, ty);
            let d = Diagnostic::error(msg, c.span).with_label(at, "sent here");
            self.say(
                c.span,
                d.with_note(format!(
                    "change it before it is sent, send a new value each time, or {fix}"
                )),
            );
            break;
        }
    }

    /// Does code of the program read `fields` of a value of type `ty` it received from a channel?
    fn received(&mut self, ty: TyId, fields: &[String]) -> bool {
        let (cx, own) = (self.cx, self.f);
        let mut got = Received {
            cx,
            ty,
            field: &fields[0],
            locals: vec![],
            read: false,
        };
        walk::block(&own.body.block, &mut got);
        let here = std::mem::take(&mut got.locals);
        let ask = &mut |i, rest: &[String]| self.touched.of(cx, i, rest);
        let reads = |l: &LocalId| self.flow.reads_part(Whose::Local(*l), fields, ask);
        if got.read || here.iter().any(reads) {
            return true;
        }
        for d in cx.unit_fns() {
            if in_library(cx, d) {
                continue;
            }
            let Some(Def::Fn(f)) = &cx.defs[d.0 as usize] else {
                continue;
            };
            walk::block(&f.body.block, &mut got);
            if got.read {
                return true;
            }
            for l in std::mem::take(&mut got.locals) {
                if self.touched.of(cx, (d, l), fields).reads {
                    return true;
                }
            }
        }
        false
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
        let Some(c) = all.first().filter(|_| self.flow.unread_after(v, &all)) else {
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

/// The locals of type `ty` a body gets from a channel, and whether it reads `field` of what it gets
/// right there (`(await ch.receive())!.n`).
struct Received<'a, 'c> {
    cx: &'a Ctx<'c>,
    ty: TyId,
    field: &'a str,
    locals: Vec<LocalId>,
    read: bool,
}

impl Received<'_, '_> {
    fn gives(&self, e: &Expr) -> bool {
        struct Calls<'a, 'c>(&'a Ctx<'c>, bool);
        impl Visit for Calls<'_, '_> {
            fn expr(&mut self, e: &Expr) {
                if let E::Call { args, .. } = &e.kind {
                    self.1 |= args.first().is_some_and(|a| channel(self.0, a.ty));
                }
            }
        }
        let mut c = Calls(self.cx, false);
        walk::expr(e, &mut c);
        c.1
    }

    fn of_type(&self, mut ty: TyId) -> bool {
        while let TyKind::Option(t, _) = self.cx.ty.kind(ty) {
            ty = *t;
        }
        ty == self.ty
    }
}

impl Visit for Received<'_, '_> {
    fn stmt(&mut self, s: &Stmt) {
        if let S::Let {
            local,
            init: Some(e),
        } = &s.kind
        {
            if self.of_type(e.ty) && self.gives(e) {
                self.locals.push(*local);
            }
            // Another name of it, as after a test for `null`.
            if let Some((Whose::Local(l), of)) = place(self.cx, e) {
                if of.is_empty() && self.locals.contains(&l) {
                    self.locals.push(*local);
                }
            }
        }
    }

    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            E::Field { base, index, .. } if self.of_type(base.ty) => {
                let name = field_name(self.cx, base.ty, *index);
                self.read |= name == self.field && self.gives(base);
            }
            E::Match { scrutinee, arms } if self.of_type(scrutinee.ty) => {
                let got = match place(self.cx, scrutinee) {
                    Some((Whose::Local(l), of)) => of.is_empty() && self.locals.contains(&l),
                    _ => self.gives(scrutinee),
                };
                if got {
                    self.locals
                        .extend(arms.iter().flat_map(|a| bindings(&a.pat)));
                }
            }
            _ => {}
        }
    }
}

/// Is `ty` a library's `Channel`, or a `shared` one?
fn channel(cx: &Ctx, ty: TyId) -> bool {
    match cx.ty.kind(ty) {
        TyKind::Shared(t) => channel(cx, *t),
        TyKind::Adt(d, _) => (cx.adt(*d))
            .is_some_and(|a| cx.scopes[a.module].is_library && a.name.contains("Channel")),
        _ => false,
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
