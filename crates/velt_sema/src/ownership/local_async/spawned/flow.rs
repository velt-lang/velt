//! The order a body runs in, for the check of spawned calls ([`super`]): a graph of what it reads,
//! assigns and calls, made once per body. A change a task makes is lost where the program reads
//! the value *after* the `spawn`, and that is asked of the paths through the body: a read in the
//! other branch of an `if`, or after an early `return`, is none, and neither is one of a variable
//! given another value in between.
//!
//! Only a use that is certain counts ([`Flow::certain`]): the read always follows the `spawn`, or
//! the `spawn` always comes before the read. Under two conditions the program may never do both.

use rustc_hash::FxHashMap;
use velt_common::Span;

use crate::ctx::Ctx;
use crate::hir::{Block, Def, DefId, Expr, ExprKind as E, Lit, LocalId, Pat, Stmt, StmtKind as S};

use super::super::change_messages::field_name;
use super::super::reach::bindings;
use super::{unshared, Whose};

type Node = usize;

/// The end of the body: a `return`, a `throw` nothing catches.
const END: Node = 0;
const START: Node = 1;

/// How many of a value's reads are asked about, at most.
const MAX_READS: usize = 24;

/// A read or an assignment of a part of a value: where, and the fields from the value on, as far as
/// they are known (none: the value itself).
struct Access {
    at: Node,
    fields: Vec<String>,
}

struct Loop {
    /// Its first node, which each turn starts at, and the one after its last.
    from: Node,
    to: Node,
    /// The edges into the body and out of the loop, where its condition is tested.
    body: (Node, Node),
    exit: Option<(Node, Node)>,
}

/// What reads the value of a local after a call ([`Flow::after`]).
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Read {
    Later,
    /// The call's own arguments, in the next turn of a loop.
    Again,
}

#[derive(Default)]
pub(super) struct Flow {
    next: Vec<Vec<Node>>,
    /// The first call at each span: the node before its operands and its own.
    calls: FxHashMap<Span, (Node, Node)>,
    reads: FxHashMap<Whose, Vec<Access>>,
    /// The values given to each as a whole, or to fields of it; `true` where it is declared.
    writes: FxHashMap<Whose, Vec<(Access, bool)>>,
    loops: Vec<Loop>,
}

/// A step of a search: from where, and what it doesn't go through.
struct Walk<'a> {
    from: &'a [Node],
    stop: &'a [Node],
    /// Edges not taken.
    cut: &'a [(Node, Node)],
}

impl Flow {
    pub fn new(cx: &Ctx, body: &Block) -> Flow {
        Flow::build(cx, body, None).flow
    }

    /// The places `body` reads and the calls it makes, by themselves, at the nodes
    /// [`new`](Self::new) gives them.
    pub fn places(cx: &Ctx, body: &Block) -> Vec<(Node, Expr)> {
        Flow::build(cx, body, Some(vec![]))
            .places
            .unwrap_or_default()
    }

    fn build<'a, 'c>(
        cx: &'a Ctx<'c>,
        body: &Block,
        places: Option<Vec<(Node, Expr)>>,
    ) -> Build<'a, 'c> {
        let mut b = Build {
            places,
            cx,
            flow: Flow::default(),
            cur: None,
            jumps: vec![],
            closures: FxHashMap::default(),
        };
        b.node();
        let start = b.node();
        b.cur = Some(start);
        b.block(body);
        b.to(END);
        b
    }

    /// Whether, and how, `v` is certain to be read after the call at `at`, at `fields` or at what
    /// holds or is held by that. `whole`: the task was given the value itself, not an element of it,
    /// of which the next turn of a loop may give another (`spawn(run(jobs[i]))`).
    pub fn after(&self, v: Whose, at: Span, fields: &[String], whole: bool) -> Option<Read> {
        let &(before, call) = self.calls.get(&at)?;
        let part = |a: &Access| a.fields.iter().zip(fields).all(|(x, y)| x == y);
        let reads: Vec<Node> = (self.reads.get(&v)?.iter())
            .filter(|r| part(r))
            .map(|r| r.at)
            .collect();
        // An assignment of all that was changed.
        let written: Vec<Node> = (self.writes.get(&v).into_iter().flatten())
            .filter(|(w, _)| w.fields.len() <= fields.len() && part(w))
            .map(|(w, _)| w.at)
            .collect();
        let r = self.first_certain(call, &reads, |_| written.clone(), whole)?;
        Some(match before < r && r < call {
            true => Read::Again,
            false => Read::Later,
        })
    }

    /// Is one of `reads`, nodes of [`places`](Self::places) with the locals each is read through, certain
    /// to follow the call at `at`?
    pub fn after_through(&self, at: Span, reads: &[(Node, Vec<LocalId>)]) -> bool {
        let Some(&(_, call)) = self.calls.get(&at) else {
            return false;
        };
        let nodes: Vec<Node> = reads.iter().map(|r| r.0).collect();
        let written = |r: Node| {
            let by = reads.iter().find(|x| x.0 == r).map(|x| x.1.as_slice());
            (by.unwrap_or_default().iter())
                .filter_map(|l| self.writes.get(&Whose::Local(*l)))
                .flatten()
                .filter(|(w, declared)| !declared && w.fields.is_empty())
                .map(|(w, _)| w.at)
                .collect()
        };
        self.first_certain(call, &nodes, written, false).is_some()
    }

    /// Is local `l` given another value somewhere?
    pub fn reassigned(&self, l: LocalId) -> bool {
        let writes = self.writes.get(&Whose::Local(l));
        (writes.into_iter().flatten()).any(|(w, declared)| !declared && w.fields.is_empty())
    }

    fn first_certain(
        &self,
        call: Node,
        reads: &[Node],
        written: impl Fn(Node) -> Vec<Node>,
        whole: bool,
    ) -> Option<Node> {
        // Of an element the next turn may give another: no way into the next turn of a loop.
        let cut: Vec<(Node, Node)> = match whole {
            true => vec![],
            false => (self.loops.iter())
                .filter(|l| l.has(call))
                .map(|l| l.body)
                .collect(),
        };
        if reads.is_empty() {
            return None;
        }
        let seen = self.walk(Walk {
            from: &self.next[call],
            stop: &[call],
            cut: &cut,
        });
        (reads.iter().copied().filter(|r| seen[*r]))
            .take(MAX_READS)
            .find(|&r| self.certain(call, r, &written(r), &cut))
    }

    /// Is the value the `spawn` at `call` gave a task read at `r`, wherever the two are run?
    fn certain(&self, call: Node, r: Node, written: &[Node], cut: &[(Node, Node)]) -> bool {
        let between = self.walk(Walk {
            from: &self.next[call],
            stop: &[call, r],
            cut,
        });
        // Another value may be there by then.
        let given: Vec<Node> = (written.iter().copied())
            .filter(|&w| w != r && w != call && between[w])
            .collect();
        if !given.is_empty() {
            let rest = self.walk(Walk {
                from: &given,
                stop: &[call],
                cut,
            });
            if rest[r] {
                return false;
            }
        }
        // The spawn always comes before the read.
        let without = self.walk(Walk {
            from: &[START],
            stop: &[call],
            cut: &[],
        });
        if !without[r] {
            return true;
        }
        // The read always follows the spawn, a loop around both taking another turn.
        let around = (self.loops.iter())
            .filter(|l| l.has(call) && l.has(r))
            .min_by_key(|l| l.to - l.from);
        let Some(l) = around else {
            return !between[END];
        };
        let turn = self.walk(Walk {
            from: &self.next[call],
            stop: &[call, r, l.from],
            cut,
        });
        if turn[END] {
            return false;
        }
        if !turn[l.from] {
            return true;
        }
        if cut.contains(&l.body) {
            return false;
        }
        let another: Vec<(Node, Node)> = l.exit.into_iter().collect();
        let next = self.walk(Walk {
            from: &self.next[l.from],
            stop: &[call, r, l.from],
            cut: &another,
        });
        !next[END] && !next[l.from] && !next[call]
    }

    /// The nodes a walk reaches, those it stops at too.
    fn walk(&self, w: Walk) -> Vec<bool> {
        let mut seen = vec![false; self.next.len()];
        let mut todo: Vec<Node> = w.from.to_vec();
        while let Some(n) = todo.pop() {
            if std::mem::replace(&mut seen[n], true) || w.stop.contains(&n) {
                continue;
            }
            let on = self.next[n].iter().copied();
            todo.extend(on.filter(|&m| !seen[m] && !w.cut.contains(&(n, m))));
        }
        seen
    }
}

impl Loop {
    fn has(&self, n: Node) -> bool {
        self.from <= n && n < self.to
    }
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
    places: Option<Vec<(Node, Expr)>>,
    flow: Flow,
    /// The last node made, `None` where nothing leads here.
    cur: Option<Node>,
    jumps: Vec<Jump>,
    /// The closures `const`s hold: reading one reads what it captured.
    closures: FxHashMap<LocalId, DefId>,
}

impl Build<'_, '_> {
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
        let w = (Access { at, fields }, declared);
        self.flow.writes.entry(v).or_default().push(w);
    }

    fn read(&mut self, v: Whose, fields: Vec<String>) {
        let at = self.step();
        if let Whose::Local(l) = v {
            if let Some(k) = self.closures.get(&l).copied() {
                self.captures(k);
            }
        }
        let list = self.flow.reads.entry(v).or_default();
        list.push(Access { at, fields });
    }

    /// What closure `k` captured is read here.
    fn captures(&mut self, k: DefId) {
        let outer: Vec<LocalId> = match &self.cx.defs[k.0 as usize] {
            Some(Def::Fn(k)) => k.captures.iter().map(|c| c.outer).collect(),
            _ => vec![],
        };
        for l in outer {
            let at = self.step();
            let list = self.flow.reads.entry(Whose::Local(l)).or_default();
            list.push(Access { at, fields: vec![] });
        }
    }

    fn stmt(&mut self, s: &Stmt) {
        match &s.kind {
            S::Let { local, init } => {
                if let Some(e) = init {
                    self.expr(e);
                    if let E::Closure(k) = unshared(e).kind {
                        self.closures.insert(*local, k);
                    }
                }
                self.declare(vec![*local]);
            }
            S::LetPat { pat, init } => {
                self.expr(init);
                self.declare(bindings(pat));
            }
            S::Expr(e) => self.expr(e),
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
                    (None, body, step.as_ref()),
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
                self.expr(iter);
                self.looped(label, |_| {}, (Some(binding), body, None), false);
            }
            S::Try {
                body,
                catch,
                finally,
            } => self.attempt(body, catch.as_ref(), finally.as_ref()),
        }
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

    /// The value place `e` is, or is a part of, and the fields on the way; `false` where a part of
    /// the way is no field (an element).
    fn place(&self, e: &Expr) -> Option<(Whose, Vec<String>, bool)> {
        match &unshared(e).kind {
            E::Local(l, _) => Some((Whose::Local(*l), vec![], true)),
            E::Global(g) => Some((Whose::Global(*g), vec![], true)),
            E::Field { base, index, .. } => {
                let (v, mut fields, exact) = self.place(base)?;
                // A tuple's have no names.
                let name = field_name(self.cx, base.ty, *index);
                let exact = exact && !name.is_empty();
                if exact {
                    fields.push(name);
                }
                Some((v, fields, exact))
            }
            E::Index { base, .. } => self.place(base).map(|(v, f, _)| (v, f, false)),
            E::UnwrapSome(x, _) | E::Downcast(x) => self.place(x),
            _ => None,
        }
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

    /// Notes `e`, read here, and what it is a part of (`h` and `h.c` of `h.c.n`).
    fn noted(&mut self, e: &Expr) {
        let (Some(n), Some(places)) = (self.cur, &mut self.places) else {
            return;
        };
        let mut part = Some(e);
        while let Some(x) = part {
            places.push((n, x.clone()));
            part = match &x.kind {
                E::Field { base, .. } | E::Index { base, .. } => Some(base),
                E::UnwrapSome(base, _) | E::Downcast(base) => Some(base),
                _ => None,
            };
        }
    }

    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            E::Local(..) | E::Global(_) | E::Field { .. } | E::Index { .. } => {
                match self.place(e) {
                    Some((v, fields, _)) => {
                        self.indexes(e);
                        self.read(v, fields);
                    }
                    None => self.operands(e),
                }
                self.noted(e);
            }
            E::Closure(k) => self.captures(*k),
            E::Assign { place, value } => {
                let at = self.place(place);
                match at {
                    Some(_) => self.indexes(place),
                    None => self.expr(place),
                }
                self.expr(value);
                if let Some((v, fields, true)) = at {
                    self.write(v, fields, false);
                }
            }
            E::CompoundAssign { place, value, .. } => {
                self.expr(place);
                self.expr(value);
                if let Some((v, fields, true)) = self.place(place) {
                    self.write(v, fields, false);
                }
            }
            E::Call { .. } => {
                let before = self.step();
                let first = !self.flow.calls.contains_key(&e.span);
                if first {
                    self.flow.calls.insert(e.span, (before, before));
                }
                self.operands(e);
                let call = self.step();
                if first {
                    self.flow.calls.insert(e.span, (before, call));
                }
                self.noted(e);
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
                self.expr(scrutinee);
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
            E::Block(b) => self.block(b),
            E::Throw(x) => {
                self.expr(x);
                self.throw();
            }
            _ => self.operands(e),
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
