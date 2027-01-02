//! Makes the graph of a body ([`super`]) in the order its parts run.

use velt_common::Span;

use crate::ctx::Ctx;
use crate::hir::{
    BinOp, Block, Callee, Def, DefId, Expr, ExprKind as E, Lit, LocalId, Pat, PatKind, Stmt,
    StmtKind as S, TyId, TyKind,
};

use super::super::super::changes::in_library;
use super::super::super::reach::bindings;
use super::super::body::locals_of;
use super::super::own_method::puts_back;
use super::super::touched::{
    changes_it, changes_length, container, element, element_params, given, is_method, object,
    Given, Into, ELEMENT,
};
use super::super::{keys, unshared, Whose};
use super::same::{by_name, Literals};
use super::{member, place, Access, Call, Flow, Loop, Node, Place, END};

/// The graph of `body`, and with `places` the places it reads and the calls it makes.
pub(super) fn build(
    cx: &Ctx,
    body: &Block,
    places: Option<Vec<Place>>,
) -> (Flow, Option<Vec<Place>>) {
    let mut b = Build {
        cx,
        places,
        flow: Flow::default(),
        cur: None,
        jumps: vec![],
        within: vec![],
        given: vec![],
        span: Span::DUMMY,
        literals: Literals::default(),
    };
    b.node();
    let start = b.node();
    b.cur = Some(start);
    b.block(body);
    b.to(END);
    b.same();
    (b.flow, b.places)
}

/// Where a jump out of a part of the body goes.
enum Jump {
    Loop {
        label: Option<String>,
        /// What `continue` and `break` go to.
        turn: Node,
        leave: Node,
    },
    /// Out of a `try` with a `catch`.
    Catch(Node),
    /// Out of a `try` with a `finally`, which runs first: its node, and where the jumps go on to.
    Finally(Node, Vec<Node>),
}

struct Build<'a, 'c> {
    cx: &'a Ctx<'c>,
    /// For [`Flow::places`].
    places: Option<Vec<Place>>,
    flow: Flow,
    /// The last node made, `None` where nothing leads here.
    cur: Option<Node>,
    jumps: Vec<Jump>,
    /// The `await`s and the locals of [`Call`], where the walk is.
    within: Vec<usize>,
    given: Vec<LocalId>,
    /// The expression the walk is in.
    span: Span,
    /// The literals assigned to fields, and those among what a new object is made of.
    literals: Literals,
}

impl Build<'_, '_> {
    fn same(&mut self) {
        self.flow.same = self.literals.same();
    }

    /// A new node nothing leads to yet.
    fn node(&mut self) -> Node {
        self.flow.next.push(vec![]);
        self.flow.next.len() - 1
    }

    fn edge(&mut self, a: Node, b: Node) {
        if !self.flow.next[a].contains(&b) {
            self.flow.next[a].push(b);
        }
    }

    /// Goes on to `n`, from where the walk is.
    fn to(&mut self, n: Node) {
        if let Some(c) = self.cur.take() {
            self.edge(c, n);
        }
    }

    /// The next step.
    fn step(&mut self) -> Node {
        let n = self.node();
        self.to(n);
        self.cur = Some(n);
        n
    }

    /// Goes on at `n`, where other ways may lead too.
    fn join(&mut self, n: Node) {
        self.to(n);
        self.cur = Some(n);
    }

    /// Leaves for `target`, a node outside of the innermost `inside` jumps, through each `finally`
    /// on the way.
    fn jump(&mut self, target: Node, inside: usize) {
        let outer = self.jumps.len() - inside;
        let through: Vec<usize> = (outer..self.jumps.len())
            .rev()
            .filter(|&i| matches!(self.jumps[i], Jump::Finally(..)))
            .collect();
        let node = |j: &Jump| match j {
            Jump::Finally(n, _) => *n,
            _ => END,
        };
        let first = through.first().map_or(target, |&i| node(&self.jumps[i]));
        for (k, &i) in through.iter().enumerate() {
            let on = through.get(k + 1).map_or(target, |&i| node(&self.jumps[i]));
            if let Jump::Finally(_, to) = &mut self.jumps[i] {
                to.push(on);
            }
        }
        self.to(first);
    }

    fn leave(&mut self, label: &Option<String>, turn: bool) {
        let found = self.jumps.iter().rev().position(|j| match j {
            Jump::Loop { label: own, .. } => label.is_none() || own == label,
            _ => false,
        });
        let target = found.map(|i| match &self.jumps[self.jumps.len() - 1 - i] {
            Jump::Loop { turn: t, leave, .. } => match turn {
                true => *t,
                false => *leave,
            },
            _ => END,
        });
        self.jump(target.unwrap_or(END), found.unwrap_or(self.jumps.len()));
    }

    fn throw(&mut self) {
        let found = (self.jumps.iter().rev()).position(|j| matches!(j, Jump::Catch(_)));
        let target = found.map(|i| match self.jumps[self.jumps.len() - 1 - i] {
            Jump::Catch(n) => n,
            _ => END,
        });
        self.jump(target.unwrap_or(END), found.unwrap_or(self.jumps.len()));
    }

    fn block(&mut self, b: &Block) {
        for s in &b.stmts {
            self.stmt(s);
        }
        if let Some(e) = &b.value {
            self.expr(e);
        }
    }

    fn declare(&mut self, locals: Vec<LocalId>) {
        for l in locals {
            self.write(Whose::Local(l), vec![], true);
        }
    }

    fn write(&mut self, v: Whose, fields: Vec<String>, declared: bool) {
        let at = self.step();
        let into = None;
        let method = false;
        let w = (
            Access {
                at,
                fields,
                into,
                method,
                span: self.span,
            },
            declared,
        );
        self.flow.writes.entry(v).or_default().push(w);
    }

    /// A change of `fields` of `v`.
    fn store(&mut self, v: Whose, fields: Vec<String>, adds: bool, method: bool) {
        let at = self.step();
        let into = None;
        let a = Access {
            at,
            fields,
            into,
            method,
            span: self.span,
        };
        self.flow.stores.push((v, a, adds));
    }

    fn read(&mut self, v: Whose, fields: Vec<String>, into: Option<Into>) {
        self.read_by(v, fields, into, false);
    }

    fn read_by(&mut self, v: Whose, fields: Vec<String>, into: Option<Into>, method: bool) {
        let at = self.step();
        let list = self.flow.reads.entry(v).or_default();
        list.push(Access {
            at,
            fields,
            into,
            method,
            span: self.span,
        });
    }

    /// What closure `k` captured is read here.
    fn captures(&mut self, k: DefId) {
        let of: Vec<(LocalId, LocalId)> = match &self.cx.defs[k.0 as usize] {
            Some(Def::Fn(k)) => k.captures.iter().map(|c| (c.outer, c.inner)).collect(),
            _ => vec![],
        };
        for (outer, inner) in of {
            let at = self.step();
            let list = self.flow.reads.entry(Whose::Local(outer)).or_default();
            list.push(Access {
                at,
                fields: vec![],
                into: Some((k, inner)),
                method: false,
                span: self.span,
            });
        }
    }

    fn stmt(&mut self, s: &Stmt) {
        match &s.kind {
            S::Let { local, init } => {
                if let Some(e) = init {
                    self.literals.made(*local, e);
                    self.given_to(Some(*local), |b| b.value(e));
                    if let E::Closure(k) = unshared(e).kind {
                        self.flow.closures.insert(*local, k);
                    }
                    if let Some(of) = place(self.cx, e).filter(|_| object(self.cx, e.ty)) {
                        self.flow.names(*local, of, self.cur);
                    }
                }
                self.declare(vec![*local]);
            }
            S::LetPat { pat, init } => {
                match place(self.cx, init) {
                    Some((v, fields)) if by_name(pat) => {
                        self.indexes(init);
                        self.named(v, &fields, pat, init.ty);
                    }
                    _ => self.expr(init),
                }
                self.declare(bindings(pat));
            }
            S::Expr(e) => {
                self.flow.dropped.insert(unshared(e).span);
                self.value(e);
            }
            S::Return(e) => {
                if let Some(e) = e {
                    self.expr(e);
                }
                self.jump(END, self.jumps.len());
            }
            S::Break(label) => self.leave(label, false),
            S::Continue(label) => self.leave(label, true),
            S::Block(b) => self.block(b),
            S::If { cond, then, els } => {
                self.expr(cond);
                self.either(
                    |b| b.block(then),
                    |b| {
                        if let Some(e) = els {
                            b.block(e);
                        }
                    },
                );
            }
            S::While {
                label,
                cond,
                body,
                step,
            } => {
                let forever = matches!(cond.kind, E::Lit(Lit::Bool(true)));
                self.looped(
                    label,
                    |b| b.expr(cond),
                    (None, body, step.as_deref()),
                    forever,
                );
            }
            S::ForOf {
                label,
                binding,
                iter,
                body,
                ..
            } => {
                // An element is read where its name is.
                let named = matches!(binding.kind, PatKind::Binding(..)) || by_name(binding);
                let of = element(self.cx, iter.ty).filter(|t| named && object(self.cx, *t));
                match (place(self.cx, iter), of) {
                    (Some((v, mut fields)), Some(of)) => {
                        self.indexes(iter);
                        fields.push(ELEMENT.to_string());
                        self.named(v, &fields, binding, of);
                        if let PatKind::Binding(l, _) = binding.kind {
                            self.flow.names(l, (v, fields), self.cur);
                        }
                    }
                    _ => self.expr(iter),
                }
                self.looped(label, |_| {}, (Some(binding), body, None), false);
            }
            S::Try {
                body,
                catch,
                finally,
            } => self.attempt(body, catch.as_ref(), finally.as_deref()),
        }
    }

    /// The fields `pat` names of the value of type `ty` at `fields` of `v`.
    fn named(&mut self, v: Whose, fields: &[String], pat: &Pat, ty: TyId) {
        let PatKind::Adt { fields: names } = &pat.kind else {
            return;
        };
        for (i, _) in names {
            let mut fields = fields.to_vec();
            fields.push(member(self.cx, ty, *i));
            self.read(v, fields, None);
        }
    }

    /// Runs `walk` on what `local` is given.
    fn given_to(&mut self, local: Option<LocalId>, walk: impl FnOnce(&mut Self)) {
        let n = self.given.len();
        self.given.extend(local);
        walk(self);
        self.given.truncate(n);
    }

    fn either(&mut self, then: impl FnOnce(&mut Self), els: impl FnOnce(&mut Self)) {
        let at = self.step();
        let end = self.node();
        self.step();
        then(self);
        self.to(end);
        self.cur = Some(at);
        self.step();
        els(self);
        self.join(end);
    }

    fn looped(
        &mut self,
        label: &Option<String>,
        cond: impl FnOnce(&mut Self),
        (binding, body, step): (Option<&Pat>, &Block, Option<&Expr>),
        forever: bool,
    ) {
        let from = self.step();
        let leave = self.node();
        let turn = self.node();
        cond(self);
        let test = self.step();
        let first = self.step();
        if let Some(p) = binding {
            self.declare(bindings(p));
        }
        self.jumps.push(Jump::Loop {
            label: label.clone(),
            turn,
            leave,
        });
        self.block(body);
        self.jumps.pop();
        self.join(turn);
        if let Some(e) = step {
            self.expr(e);
        }
        self.to(from);
        let to = self.flow.next.len();
        if !forever {
            self.edge(test, leave);
        }
        self.flow.loops.push(Loop {
            from,
            to,
            body: (test, first),
            exit: (!forever).then_some((test, leave)),
        });
        // Outside of the loop's own nodes.
        self.cur = Some(leave);
        self.step();
    }

    /// Anything in the body may throw: its `catch` runs without knowing how far that came.
    fn attempt(
        &mut self,
        body: &Block,
        catch: Option<&(Option<LocalId>, Block)>,
        finally: Option<&Block>,
    ) {
        let before = self.step();
        let end = self.node();
        let last = finally.map(|_| self.node());
        if let Some(n) = last {
            self.jumps.push(Jump::Finally(n, vec![]));
        }
        let caught = catch.map(|_| self.node());
        if let Some(n) = caught {
            self.jumps.push(Jump::Catch(n));
        }
        self.block(body);
        self.to(last.unwrap_or(end));
        if let (Some(n), Some((local, b))) = (caught, catch) {
            self.jumps.pop();
            self.edge(before, n);
            self.cur = Some(n);
            self.declare(local.iter().copied().collect());
            self.block(b);
            self.to(last.unwrap_or(end));
        }
        if let (Some(n), Some(b)) = (last, finally) {
            let on = match self.jumps.pop() {
                Some(Jump::Finally(_, to)) => to,
                _ => vec![],
            };
            self.cur = Some(n);
            self.block(b);
            if let Some(c) = self.cur {
                on.into_iter().for_each(|t| self.edge(c, t));
            }
            self.to(end);
        }
        self.cur = Some(end);
    }

    /// The indexes place `e` computes on the way.
    fn indexes(&mut self, e: &Expr) {
        match &unshared(e).kind {
            E::Field { base, .. } => self.indexes(base),
            E::Index { base, index, .. } => {
                self.indexes(base);
                self.expr(index);
            }
            E::UnwrapSome(x, _) | E::Downcast(x) => self.indexes(x),
            _ => {}
        }
    }

    /// Notes `e`, read here, and what it is a part of (`h` and `h.c` of `h.c.n`), each with the
    /// fields read of it, the last ones `more`.
    fn noted(&mut self, e: &Expr, more: Option<&str>, into: Option<Into>) {
        let (Some(n), Some(places)) = (self.cur, &mut self.places) else {
            return;
        };
        let mut part = Some(e);
        // From the last field on.
        let mut fields: Vec<String> = more.into_iter().map(str::to_string).collect();
        while let Some(x) = part {
            places.push(Place {
                at: n,
                expr: x.clone(),
                fields: fields.iter().rev().cloned().collect(),
                into,
            });
            match &x.kind {
                E::Field { base, index, .. } => fields.push(member(self.cx, base.ty, *index)),
                E::Index { .. } => fields.push(ELEMENT.to_string()),
                _ => {}
            }
            part = match &x.kind {
                E::Field { base, .. } | E::Index { base, .. } => Some(base),
                E::UnwrapSome(base, _) | E::Downcast(base) => Some(base),
                _ => None,
            };
        }
    }

    fn expr(&mut self, e: &Expr) {
        let outer = std::mem::replace(&mut self.span, e.span);
        self.parts_of(e);
        self.span = outer;
    }

    fn parts_of(&mut self, e: &Expr) {
        match &e.kind {
            E::Local(..) | E::Global(_) | E::Field { .. } | E::Index { .. } => {
                match place(self.cx, e) {
                    Some((v, fields)) => {
                        self.indexes(e);
                        self.flow.gives(v, &fields, self.cur);
                        self.read(v, fields, None);
                    }
                    None => self.operands(e),
                }
                self.noted(e, None, None);
            }
            // Which object a value is, not what is in it.
            E::Binary {
                op: BinOp::Eq | BinOp::NotEq,
                lhs,
                rhs,
            } => {
                self.value(lhs);
                self.value(rhs);
            }
            // It may never be called.
            E::Closure(k) => self.flow.makes(self.cx, *k),
            E::Assign { place: to, value } => {
                let at = place(self.cx, to);
                match at {
                    Some(_) => self.indexes(to),
                    None => self.expr(to),
                }
                let whole = match &at {
                    Some((Whose::Local(l), _)) => Some(*l),
                    _ => None,
                };
                self.given_to(whole, |b| b.expr(value));
                let all = at.as_ref().is_some_and(|(_, f)| f.is_empty());
                if let Some((v, fields)) = at.as_ref().filter(|(_, f)| !f.is_empty()) {
                    let dest = (*v, fields.clone(), &**to);
                    self.literals.assigned(self.cx, dest, value, e.span);
                }
                self.assigned(at, false);
                (self.flow).renews(self.cx, whole.filter(|_| all), value, self.cur);
            }
            E::CompoundAssign {
                op,
                place: to,
                value,
            } => {
                self.expr(to);
                self.expr(value);
                let at = place(self.cx, to);
                self.assigned(at, *op == BinOp::Add);
            }
            E::Call { callee, args } => {
                let before = self.step();
                let first = !self.flow.calls.contains_key(&e.span);
                let mut made = Call {
                    before,
                    at: before,
                    within: self.within.clone(),
                    given: self.given.clone(),
                };
                if first {
                    self.flow.calls.insert(e.span, made.clone());
                }
                self.flow.late |= matches!(self.cx.ty.kind(e.ty), TyKind::Promise(..));
                if let Callee::Indirect(c) = callee {
                    self.expr(c);
                }
                // `ts.push(spawn(…))`
                let holder = args.first().filter(|a| container(self.cx, a.ty));
                let holder = holder.and_then(|a| match place(self.cx, a) {
                    Some((Whose::Local(l), _)) => Some(l),
                    _ => None,
                });
                for (i, a) in args.iter().enumerate() {
                    let to = holder.filter(|_| i > 0);
                    self.given_to(to, |b| b.value(a));
                }
                // What the call does with them, once all are there.
                if let Callee::Indirect(c) = callee {
                    if let Some((Whose::Local(l), fields)) = place(self.cx, c) {
                        let at = self.step();
                        // Calling one reads what it captured.
                        let own = fields.is_empty();
                        self.flow.called.push((l, fields, at));
                        if let Some(k) = self.flow.closures.get(&l).copied().filter(|_| own) {
                            self.captures(k);
                        }
                    }
                }
                for (i, a) in args.iter().enumerate() {
                    self.argument(callee, args, i, a);
                }
                let call = self.step();
                if let Some((l, k)) = self.on_workers(callee, args) {
                    self.flow.on_workers.push((l, k, call));
                }
                if first {
                    made.at = call;
                    self.flow.calls.insert(e.span, made);
                }
                self.noted(e, None, None);
            }
            E::Logical { lhs, rhs, .. } => {
                self.expr(lhs);
                self.either(|b| b.expr(rhs), |_| {});
            }
            E::If { cond, then, els } => {
                self.expr(cond);
                self.either(|b| b.expr(then), |b| b.expr(els));
            }
            E::Match { scrutinee, arms } => {
                let of = place(self.cx, scrutinee).filter(|_| object(self.cx, scrutinee.ty));
                if let Some((v, fields)) = &of {
                    self.indexes(scrutinee);
                    for a in arms.iter().filter(|a| by_name(&a.pat)) {
                        self.named(*v, fields, &a.pat, scrutinee.ty);
                    }
                    // `null` or not: the value itself has the name then.
                    for a in arms {
                        let name = match &a.pat.kind {
                            PatKind::Some(p) => &p.kind,
                            p => p,
                        };
                        if let PatKind::Binding(l, _) = name {
                            self.flow.names(*l, (*v, fields.clone()), self.cur);
                        }
                    }
                } else {
                    self.expr(scrutinee);
                }
                let end = self.node();
                let mut test = self.step();
                for (i, a) in arms.iter().enumerate() {
                    let other = self.node();
                    if i + 1 < arms.len() {
                        self.edge(test, other);
                    }
                    self.cur = Some(test);
                    self.step();
                    self.declare(bindings(&a.pat));
                    if let Some(g) = &a.guard {
                        self.expr(g);
                        if let Some(c) = self.cur {
                            self.edge(c, other);
                        }
                    }
                    self.expr(&a.body);
                    self.to(end);
                    test = other;
                }
                self.cur = Some(end);
            }
            E::Await(x) => {
                let i = self.flow.awaits.len();
                self.flow.late = true;
                self.flow.awaits.push((END, locals_of(self.cx, x)));
                self.within.push(i);
                self.expr(x);
                self.within.pop();
                self.flow.awaits[i].0 = self.step();
            }
            E::Block(b) => self.block(b),
            E::Throw(x) => {
                self.expr(x);
                self.throw();
            }
            _ => self.operands(e),
        }
    }

    /// The install and the task's closure of a call of `Installed.spawnOn`.
    fn on_workers(
        &self,
        callee: &Callee,
        args: &[Expr],
    ) -> Option<(LocalId, (DefId, Option<LocalId>))> {
        let Callee::Def(d, _) = callee else {
            return None;
        };
        let Some(Def::Fn(f)) = &self.cx.defs[d.0 as usize] else {
            return None;
        };
        let own = f.self_ty.is_some() && in_library(self.cx, *d);
        if !own || !f.name.contains("spawnOn") {
            return None;
        }
        let Some((Whose::Local(l), fields)) = place(self.cx, args.first()?) else {
            return None;
        };
        let task = args[1..].iter().find_map(|a| match unshared(a).kind {
            E::Closure(k) => Some((k, None)),
            E::Local(x, _) => self.flow.closures.get(&x).map(|k| (*k, Some(x))),
            _ => None,
        });
        task.filter(|_| fields.is_empty()).map(|k| (l, k))
    }

    fn assigned(&mut self, at: Option<(Whose, Vec<String>)>, adds: bool) {
        let Some((v, fields)) = at else { return };
        if !fields.is_empty() {
            self.store(v, fields.clone(), adds, false);
        }
        // One element isn't all of them.
        if !fields.iter().any(|f| f == ELEMENT) {
            self.write(v, fields, false);
        }
    }

    fn argument(&mut self, callee: &Callee, args: &[Expr], i: usize, a: &Expr) {
        let of = place(self.cx, a).filter(|_| object(self.cx, a.ty));
        let Some((v, mut fields)) = of else {
            return;
        };
        if i == 0 && puts_back(self.cx, &self.flow, callee, args, (v, &fields)) {
            return;
        }
        if let Some(adds) = changes_it(self.cx, callee).filter(|_| i == 0) {
            if changes_length(self.cx, callee, args) {
                self.flow.lengths.insert(self.span);
            }
            if let Some(e) = keys::changes(self.cx, callee, args) {
                self.flow.entries.insert(self.span, e);
            }
            self.store(v, fields.clone(), adds, true);
        }
        if let Some(k) = keys::asks(self.cx, callee, args).filter(|_| i == 0) {
            self.flow.asked.insert(self.span, k);
        }
        let what = given(self.cx, callee, args, i);
        (self.flow).gives_to(&what, i, (v, &fields), self.cur);
        let (more, into) = match what {
            Given::Read(more) => (more, None),
            Given::Into(i) => (None, Some(i)),
            Given::Kept => {
                if i > 0 {
                    let at = self.step();
                    let (into, method, span) = (None, false, self.span);
                    let a = Access {
                        at,
                        fields,
                        into,
                        method,
                        span,
                    };
                    self.flow.kept.push((v, a));
                }
                return;
            }
            Given::Elements => {
                let at = self.step();
                self.flow.walk_through(v, at, fields.clone(), self.span);
                fields.push(ELEMENT.to_string());
                for x in &args[1..] {
                    if let E::Closure(k) = unshared(x).kind {
                        self.captures(k);
                    }
                }
                for p in element_params(self.cx, args).into_iter().flatten() {
                    self.read(v, fields.clone(), Some(p));
                }
                return;
            }
            Given::Unknown => {
                let at = self.step();
                let list = self.flow.unknown.entry(v).or_default();
                let (into, method) = (None, false);
                return list.push(Access {
                    at,
                    fields,
                    into,
                    method,
                    span: self.span,
                });
            }
        };
        fields.extend(more.map(str::to_string));
        // (An object literal's own method is a function in a field, called with the object first.)
        let own = matches!(callee, Callee::Indirect(_));
        let method = i == 0 && into.is_some_and(|(d, _)| own || is_method(self.cx, d));
        if !matches!(callee, Callee::Def(..)) {
            self.flow.unnamed.insert(self.span);
        }
        self.read_by(v, fields, into, method);
        self.noted(unshared(a), more, into);
    }

    /// `e`, of which only which object it is matters: another name of it, `typeof c`, a type test.
    fn value(&mut self, e: &Expr) {
        match place(self.cx, e) {
            Some(_) if object(self.cx, e.ty) => self.indexes(e),
            _ => self.expr(e),
        }
    }

    fn operands(&mut self, e: &Expr) {
        let mut parts = vec![];
        crate::ownership::local_closures::walk::children(e, &mut |x| parts.push(x.clone()));
        for x in &parts {
            self.expr(x);
        }
    }
}
