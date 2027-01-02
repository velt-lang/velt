//! A generic maker can put a callback in a field declared as T. Neither the name of
//! the field nor the type of the callback tells which call supplied the one sent.
//! Follow just that call's actual arguments, and only report a changed variable
//! that the caller is certain to use again. This adds evidence to the usual check,
//! without changing how it treats an unknown value or a complete handover.

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::Span;

use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::{
    Block, Callee, Def, DefId, Expr, ExprKind as E, FnDef, Intrinsic, Lit, LocalId, PatKind,
    StmtKind as S, UnOp,
};

use super::super::{
    graph::{Boundary, Graph, Node, Why, CROSSES},
    reports, Propagation,
};
use super::{flow::Flow, touched::Touch, Spawned, Whose};

#[inline(never)]
pub(in crate::ownership::local_async) fn check_sent(
    cx: &mut Ctx,
    g: &Graph,
    p: &Propagation,
    reported: &FxHashSet<DefId>,
) {
    // Walk back from sends, only through calls we can follow in the forward walk.
    // Most parents with a changing closure have no such call in their body.
    let sends = cx.channel_sends();
    let mut work: Vec<_> = sends
        .iter()
        .flat_map(|f| g.callers.get(f).into_iter().flatten().copied())
        .collect();
    work.extend(&g.spawn_parents);
    let mut eligible = FxHashSet::default();
    while let Some(d) = work.pop() {
        if eligible.insert(d) {
            if let Some(sites) = g.insts.get(&d) {
                work.extend(sites.iter().map(|(owner, _)| *owner));
            }
        }
    }
    if eligible.is_empty() {
        return;
    }
    let mut owners = vec![];
    for (&c, &d) in &g.parent {
        if !eligible.contains(&d)
            || reported.contains(&c)
            || g.ids
                .get(&Node::Lit(c))
                .is_some_and(|&n| p.flags[n] & CROSSES != 0)
        {
            continue;
        }
        let Some(info) = cx.try_fn(c) else { continue };
        if !info.mutated_captures.is_empty() && !cx.scopes[info.module].is_library {
            owners.push(d);
        }
    }
    if owners.is_empty() {
        return;
    }
    check_owners(cx, g, p, reported, &sends, owners);
}

// A caller must both create a changing closure and have a route to a send.
// Keep the body walk off the path taken by the rest of the program.
#[cold]
fn check_owners(
    cx: &mut Ctx,
    g: &Graph,
    p: &Propagation,
    reported: &FxHashSet<DefId>,
    sends: &[DefId],
    mut owners: Vec<DefId>,
) {
    owners.sort_unstable();
    owners.dedup();
    for d in owners {
        let Some(Def::Fn(f)) = &cx.defs[d.0 as usize] else {
            continue;
        };
        let mut walk = Walk {
            cx,
            sends,
            left: 1024,
            sent: vec![],
            flow: None,
        };
        walk.block(&f.body.block, &mut Locals::new(f), 0, None);
        if walk.left == 0 || walk.sent.is_empty() || walk.sent.len() > 24 {
            continue;
        }
        let flow = walk.flow.unwrap_or_else(|| Flow::new(cx, &f.body.block));
        for (c, w) in walk.sent {
            if g.parent.get(&c) != Some(&d)
                || reported.contains(&c)
                || g.ids
                    .get(&Node::Lit(c))
                    .is_some_and(|&n| p.flags[n] & CROSSES != 0)
            {
                continue;
            }
            let Some(Def::Fn(lit)) = &cx.defs[c.0 as usize] else {
                continue;
            };
            if w.boundary == Boundary::Spawn && !lit.is_async {
                continue;
            }
            let changed = cx
                .fn_info(c)
                .mutated_captures
                .iter()
                .filter(|(name, _)| {
                    lit.captures.iter().any(|k| {
                        let var = Whose::Local(k.outer);
                        let s = Spawned {
                            loose: false,
                            precise: false,
                            results: false,
                            at: w.span,
                            fields: &[],
                            whole: true,
                            early: true,
                            written: None,
                        };
                        lit.body.locals[k.inner.0 as usize].name == *name
                            && (flow.assigned_after(var, w.span).is_some()
                                || flow
                                    .after(var, s, &mut |_, _| Touch {
                                        reads: true,
                                        writes: false,
                                    })
                                    .is_some())
                    })
                })
                .cloned()
                .collect();
            let what = if lit.is_async {
                "async closure"
            } else {
                "closure"
            };
            reports::report_changes(cx, c, Some(w), what, changed);
        }
    }
}

struct Walk<'a, 'm> {
    cx: &'a Ctx<'m>,
    sends: &'a [DefId],
    left: usize,
    sent: Vec<(DefId, Why)>,
    flow: Option<Flow>,
}

struct Locals<'f> {
    function: &'f FnDef,
    values: FxHashMap<LocalId, Value>,
}

impl<'f> Locals<'f> {
    fn new(body: &'f FnDef) -> Self {
        Self {
            function: body,
            values: FxHashMap::default(),
        }
    }

    fn bind(&mut self, l: LocalId, v: Value) {
        let local = &self.function.body.locals[l.0 as usize];
        if !local.mutable && !local.boxed && !matches!(v, Value::Unknown) {
            self.values.insert(l, v);
        }
    }

    fn escape(&mut self) {
        self.values.retain(|_, v| matches!(v, Value::Function(..)));
    }
}

/// Keep the positions: sending one field need not send the others. A container
/// is followed only on its first use, before another reference can change it.
#[derive(Default, PartialEq)]
enum Value {
    #[default]
    Unknown,
    Function(DefId, bool),
    Parts(Vec<Value>),
}

impl Value {
    fn part(self, i: usize) -> Value {
        if let Value::Parts(mut fields) = self {
            if i < fields.len() {
                return fields.swap_remove(i);
            }
        }
        Value::Unknown
    }

    fn each(&mut self, f: &mut impl FnMut(DefId, &mut bool)) {
        match self {
            Value::Function(c, passed) => f(*c, passed),
            Value::Parts(v) => v.iter_mut().for_each(|x| x.each(f)),
            Value::Unknown => {}
        }
    }
}

impl Walk<'_, '_> {
    // A second use can change an aggregate via another name. An empty
    // slot marks the first use, even when the value is now in another call.
    fn take(&mut self, locals: &mut Locals<'_>, l: LocalId) -> Value {
        match locals.values.get_mut(&l) {
            Some(Value::Function(c, p)) => Value::Function(*c, *p),
            Some(Value::Unknown) => {
                self.left = 0;
                Value::Unknown
            }
            Some(v) => std::mem::take(v),
            None => Value::Unknown,
        }
    }

    fn block(
        &mut self,
        b: &Block,
        locals: &mut Locals<'_>,
        depth: usize,
        at: Option<Span>,
    ) -> Value {
        if depth > 24 || b.stmts.len() > self.left {
            self.left = 0;
            return Value::Unknown;
        }
        self.left -= b.stmts.len();
        for (index, s) in b.stmts.iter().enumerate() {
            match &s.kind {
                S::Let {
                    local,
                    init: Some(e),
                } => {
                    let v = self.value(e, locals, depth, at);
                    let l = &locals.function.body.locals[local.0 as usize];
                    if at.is_none() && l.mutable && !l.boxed && matches!(v, Value::Parts(_)) {
                        // A let is as good as a const when nothing assigns
                        // it. Reuse the same graph for the later-use check.
                        let flow = self
                            .flow
                            .get_or_insert_with(|| Flow::new(self.cx, &locals.function.body.block));
                        if !flow.reassigned(*local) || self.sent_next(&b.stmts[index + 1..], *local)
                        {
                            locals.values.insert(*local, v);
                        }
                    } else {
                        locals.bind(*local, v);
                    }
                }
                S::Expr(e) => {
                    self.value(e, locals, depth, at);
                }
                S::Return(Some(e)) => return self.value(e, locals, depth, at),
                S::If { cond, then, els } if at.is_none() => {
                    // Flow checks later uses from the call itself, even in one arm.
                    if !matches!(cond.kind, E::Lit(Lit::Bool(false))) {
                        self.arm(then, locals, depth);
                    }
                    if let Some(other) = els {
                        if !matches!(cond.kind, E::Lit(Lit::Bool(true))) {
                            self.arm(other, locals, depth);
                        }
                    }
                    locals.escape();
                }
                S::While { body, cond, .. } if at.is_none() => {
                    if !matches!(cond.kind, E::Lit(Lit::Bool(false))) {
                        self.arm(body, locals, depth);
                    }
                    locals.escape();
                }
                S::ForOf { body, .. } if at.is_none() => {
                    self.arm(body, locals, depth);
                }
                S::Block(body) if at.is_none() => {
                    self.arm(body, locals, depth);
                }
                S::Try {
                    body,
                    catch,
                    finally,
                } if at.is_none() => {
                    self.arm(body, locals, depth);
                    if let Some((_, b)) = catch {
                        self.arm(b, locals, depth);
                    }
                    if let Some(b) = finally {
                        self.arm(b, locals, depth);
                    }
                }
                S::If { then, els, .. } => {
                    // Inside a maker we need its result on *both* paths.
                    let other = els.as_ref().map_or(&b.stmts[index + 1..], |b| &b.stmts[..]);
                    let ([a], [b]) = (&then.stmts[..], other) else {
                        return Value::Unknown;
                    };
                    let (S::Return(Some(a)), S::Return(Some(b))) = (&a.kind, &b.kind) else {
                        return Value::Unknown;
                    };
                    locals.escape();
                    let before = self.sent.len();
                    let a = self.value(a, locals, depth, at);
                    let b = self.value(b, locals, depth, at);
                    self.sent.truncate(before);
                    return if a == b { a } else { Value::Unknown };
                }
                _ => {
                    locals.escape();
                    return Value::Unknown;
                }
            }
        }
        b.value
            .as_ref()
            .map(|v| self.value(v, locals, depth, at))
            .unwrap_or_default()
    }

    // Even a reassigned binding still has its initial value at a
    // send immediately after the declaration. Require a plain receiver:
    // computing the channel itself could change what the argument holds.
    fn sent_next(&self, rest: &[crate::hir::Stmt], local: LocalId) -> bool {
        let Some(S::Expr(e)) = rest.first().map(|s| &s.kind) else {
            return false;
        };
        let E::Call {
            callee: Callee::Def(d, _),
            args,
        } = &e.kind
        else {
            return false;
        };
        let [receiver, value] = args.as_slice() else {
            return false;
        };
        self.sends.contains(d)
            && matches!(receiver.kind, E::Local(..))
            && matches!(value.kind, E::Local(l, _) if l == local)
    }

    // A branch or a turn of a loop can change a container. Carry only
    // immutable function bindings across that boundary.
    fn arm(&mut self, body: &Block, locals: &mut Locals<'_>, depth: usize) {
        locals.escape();
        self.block(body, locals, depth + 1, None);
        locals.escape();
    }

    fn send(&mut self, mut value: Value, w: Why) {
        value.each(&mut |c, through| {
            if *through {
                self.sent.push((c, w));
            }
        });
    }

    fn value(
        &mut self,
        e: &Expr,
        locals: &mut Locals<'_>,
        depth: usize,
        at: Option<Span>,
    ) -> Value {
        use Value::{Function, Parts, Unknown};
        if depth > 24 || self.left == 0 {
            self.left = 0;
            return Unknown;
        }
        self.left -= 1;
        let depth = depth + 1;
        match &e.kind {
            E::Closure(c) => {
                if let Some(Def::Fn(f)) = &self.cx.defs[c.0 as usize] {
                    for cap in &f.captures {
                        self.take(locals, cap.outer);
                    }
                }
                if at.is_none()
                    && self
                        .cx
                        .try_fn(*c)
                        .is_some_and(|i| !i.mutated_captures.is_empty())
                {
                    Function(*c, false)
                } else {
                    Unknown
                }
            }
            E::Local(l, _) => self.take(locals, *l),
            E::Field { base, index, .. } => {
                self.value(base, locals, depth, at).part(*index as usize)
            }
            E::Index { base, index, .. } => {
                let i = match index.kind {
                    E::Lit(Lit::Int(i)) => usize::try_from(i.get()).ok(),
                    E::Lit(Lit::Float(i)) if i >= 0.0 && i.fract() == 0.0 => Some(i as usize),
                    _ => None,
                };
                let Some(i) = i else {
                    locals.escape();
                    return Unknown;
                };
                self.value(base, locals, depth, at).part(i)
            }
            E::ArrayLit(fields) | E::AdtLit { fields, .. } | E::Tuple(fields)
                if fields.len() <= self.left =>
            {
                let mut v = Parts(
                    fields
                        .iter()
                        .map(|e| self.value(e, locals, depth, at))
                        .collect(),
                );
                if at.is_some() && matches!(e.kind, E::AdtLit { .. }) {
                    v.each(&mut |_, p| *p = true);
                }
                v
            }
            E::Block(b) => self.block(b, locals, depth, at),
            E::If { cond, then, els } if at.is_none() => {
                locals.escape();
                if !matches!(cond.kind, E::Lit(Lit::Bool(false))) {
                    self.value(then, locals, depth, at);
                }
                locals.escape();
                if !matches!(cond.kind, E::Lit(Lit::Bool(true))) {
                    self.value(els, locals, depth, at);
                }
                locals.escape();
                Unknown
            }
            E::Match { scrutinee, arms } if at.is_some() && passes_present(arms) => {
                // A known function cannot take the default of x ?? null.
                match self.value(scrutinee, locals, depth, at) {
                    f @ Function(..) => f,
                    _ => Unknown,
                }
            }
            E::ToDyn { expr: x, .. }
            | E::WrapSome(x)
            | E::UnwrapSome(x, _)
            | E::Await(x)
            | E::Cast(x) => self.value(x, locals, depth, at),
            E::Call {
                callee: Callee::Def(d, _),
                args,
            } if self.sends.contains(d) => {
                if let [recv, arg] = args.as_slice() {
                    self.value(recv, locals, depth, at);
                    let sent = self.value(arg, locals, depth, at);
                    // A direct send consumes the proof. A later use of this
                    // same binding cannot change what was already sent.
                    if let (Value::Parts(_), E::Local(l, _)) = (&sent, &arg.kind) {
                        locals.values.remove(l);
                    }
                    self.send(sent, Why::at(at.unwrap_or(e.span)));
                }
                Unknown
            }
            E::Call {
                callee: Callee::Intrinsic(Intrinsic::Spawn | Intrinsic::SpawnHandled),
                args,
            } => {
                if let Some(Expr {
                    kind: E::Closure(c),
                    ..
                }) = args.first()
                {
                    if let Some(Def::Fn(f)) = &self.cx.defs[c.0 as usize] {
                        for k in &f.captures {
                            let value = self.take(locals, k.outer);
                            self.send(
                                value,
                                Why {
                                    boundary: Boundary::Spawn,
                                    ..Why::at(at.unwrap_or(e.span))
                                },
                            );
                        }
                    }
                }
                Unknown
            }
            E::Call {
                callee: Callee::Def(d, _),
                args,
            } => self.call(*d, args, locals, depth, (at, e.span), false),
            E::New { def, args, .. } => {
                if let DefInfo::Adt(a) = &self.cx.info[def.0 as usize] {
                    if let Some(d) = a.ctor {
                        return self.call(d, args, locals, depth, (at, e.span), true);
                    }
                }
                if !args.is_empty() {
                    locals.escape();
                }
                Unknown
            }
            E::Lit(_) => Unknown,
            _ => {
                // Don't assume an aggregate stays unchanged across an unknown use.
                locals.escape();
                Unknown
            }
        }
    }

    fn call(
        &mut self,
        d: DefId,
        args: &[Expr],
        locals: &mut Locals<'_>,
        depth: usize,
        site: (Option<Span>, Span),
        ctor: bool,
    ) -> Value {
        if args.is_empty() {
            return Value::Unknown;
        }
        if args.len() > self.left {
            self.left = 0;
            return Value::Unknown;
        }
        let values: Vec<_> = args
            .iter()
            .map(|a| self.value(a, locals, depth, site.0))
            .collect();
        let at = site.0.unwrap_or(site.1);
        let Some(Def::Fn(f)) = &self.cx.defs[d.0 as usize] else {
            return Value::Unknown;
        };
        let formal = f.params.iter().skip(usize::from(ctor));
        if f.generics == 0
            || formal.len() != args.len()
            || self
                .cx
                .try_fn(d)
                .is_none_or(|i| self.cx.scopes[i.module].is_library)
        {
            return Value::Unknown;
        }
        let mut inner = Locals::new(f);
        for (p, v) in formal.zip(values) {
            inner.bind(p.local, v);
        }
        if inner.values.is_empty() {
            return Value::Unknown;
        }
        if ctor {
            if let [s] = f.body.block.stmts.as_slice() {
                if let S::Expr(Expr {
                    kind: E::Assign { place, value },
                    ..
                }) = &s.kind
                {
                    if let E::Field { base, index: 0, .. } = &place.kind {
                        if matches!(base.kind,E::Local(l,_) if f.params.first().is_some_and(|p| l==p.local))
                        {
                            return Value::Parts(vec![self.value(
                                value,
                                &mut inner,
                                depth,
                                Some(at),
                            )]);
                        }
                    }
                }
            }
            return Value::Unknown;
        }
        self.block(&f.body.block, &mut inner, depth, Some(at))
    }
}

/// The present arm of an optional argument's default returns the bound
/// value itself. In a generic body it may also test that T isn't null.
fn passes_present(arms: &[crate::hir::Arm]) -> bool {
    let [first, _] = arms else {
        return false;
    };
    let PatKind::Some(p) = &first.pat.kind else {
        return false;
    };
    let PatKind::Binding(l, _) = p.kind else {
        return false;
    };
    let is_bound = |e: &Expr| matches!(e.kind, E::Local(id, _) if id == l);
    let body = &first.body;
    let returns = is_bound(body) || matches!(&body.kind, E::WrapSome(x) if is_bound(x));
    returns
        && first.guard.as_ref().is_none_or(|g| {
            let E::Unary {
                op: UnOp::Not,
                expr,
            } = &g.kind
            else {
                return false;
            };
            matches!(&expr.kind, E::Call {callee:Callee::Intrinsic(Intrinsic::IsNullish),args}
            if matches!(args.as_slice(), [x] if is_bound(x)))
        })
}
