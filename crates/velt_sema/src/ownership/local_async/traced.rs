//! The functions an installed value holds, where the code that makes it says them one by one
//! (#5224): `serve(options, compress()(handler))` installs the closure `compress()` returns made
//! for this `handler`, and no other handler `compress()` was ever given. A type says less: every
//! function of the program that is a `Handler` could be the one that closure captured.
//!
//! Followed: a closure and what it captured, a declared function, a `const`, a parameter of a
//! function followed by its call, one of the function that installs by every call of that
//! (`serveApp(options, render)`; with none, nothing is installed there), a call of a function or of a
//! function value followed itself, and either side of a conditional. Anything else (a field, an element, a `let`, a method) says
//! nothing, and then the types do (`super::holds`).

use std::rc::Rc;

use rustc_hash::{FxHashMap, FxHashSet};

use velt_common::Span;

use crate::ctx::Ctx;
use crate::hir::{Block, Callee, Def, DefId, Expr, ExprKind as E, LocalId, TyId};
use crate::ownership::local_closures::walk::{self, Visit};

use super::holds::library_fn;
use super::module_installs::{initializer, Lets, Returned};
use super::targets::Literals;
use super::types;
use super::worker_uses::{shared, Code, Uses, Way};
use super::ValueInstall;

/// Calls and captures deeper than this are not followed.
const MAX_DEPTH: u32 = 16;
/// How many values are followed for one installed value.
const MAX_VALUES: usize = 256;

/// What an installed value holds.
#[derive(Clone, Default)]
pub(super) struct Traced {
    /// Its functions: the value itself, and those they captured.
    pub(super) fns: Vec<DefId>,
    /// The types of what else they captured.
    pub(super) types: Vec<TyId>,
}

/// The function values an expression may be; `None`: not known.
type Vals = Option<Vec<Val>>;

/// A function, with what the captures of a function type of a closure hold.
#[derive(Clone)]
struct Val {
    def: DefId,
    held: Rc<Bound>,
}

/// The locals of a body whose function values are known: its parameters and captures.
type Bound = FxHashMap<LocalId, Vals>;

/// What the values installed by `installs`, all those of the program, hold, if it is known of each.
pub(super) fn traced_installs<'a>(
    cx: &Ctx,
    (lits, uses): (&Literals, &Uses),
    installs: impl Iterator<Item = &'a ValueInstall>,
) -> Option<Vec<Traced>> {
    let mut at: FxHashSet<Span> = FxHashSet::default();
    for x in installs {
        // Beside a function, an object with functions may be installed.
        if !x.types.iter().all(|&t| types::fn_like(cx, t)) {
            return None;
        }
        at.insert(x.at);
    }
    let mut out = vec![];
    let mut found: FxHashSet<Span> = FxHashSet::default();
    for i in cx.unit_defs() {
        let d = DefId(i as u32);
        if let (true, Some(init)) = (cx.global(d).is_some(), initializer(cx, d)) {
            let mut calls = CallsAt(&at, vec![]);
            walk::expr(init, &mut calls);
            let known = Bound::default();
            values_of(cx, calls.1, (None, &known), &mut found, &mut out)?;
        }
    }
    for d in fns_with(cx, &at) {
        if let Some(Def::Fn(f)) = &cx.defs[d.0 as usize] {
            let mut calls = CallsAt(&at, vec![]);
            walk::block(&f.body.block, &mut calls);
            if calls.1.is_empty() {
                continue;
            }
            let known = Trace { cx, values: 0 }.outer(d, (lits, uses), 0);
            values_of(
                cx,
                calls.1,
                (Some(&f.body.block), &known),
                &mut found,
                &mut out,
            )?;
        }
    }
    (found.len() == at.len()).then_some(out)
}

/// Those of `spans` where an install is made. The flow also names a call of the program's own
/// function that installs what it is given, or gives it back made into what is installed
/// (`compress()(handler)`): that is followed into the function, whose own install is another.
pub(super) fn made_here(cx: &Ctx, spans: Vec<Span>) -> Vec<Span> {
    let at: FxHashSet<Span> = spans.iter().copied().collect();
    let mut follows: FxHashSet<Span> = FxHashSet::default();
    let mut made: FxHashSet<Span> = FxHashSet::default();
    for d in fns_with(cx, &spans) {
        let Some(Def::Fn(f)) = &cx.defs[d.0 as usize] else {
            continue;
        };
        let mut calls = CallsAt(&at, vec![]);
        walk::block(&f.body.block, &mut calls);
        for c in calls.1 {
            let E::Call { callee, .. } = &c.kind else {
                continue;
            };
            let own = match callee {
                Callee::Def(k, _) => !library_fn(cx, *k),
                Callee::Indirect(fv) => fns_of(cx, fv, &f.body.block)
                    .is_some_and(|fns| !fns.iter().any(|&k| library_fn(cx, k))),
                _ => false,
            };
            match own {
                true => follows.insert(c.span),
                false => made.insert(c.span),
            };
        }
    }
    let real = |s: &Span| !follows.contains(s) || made.contains(s);
    match spans.iter().any(real) {
        true => spans.into_iter().filter(real).collect(),
        false => spans,
    }
}

/// The functions of the modules that calls at one of `at` are in.
pub(super) fn fns_with<'s>(cx: &Ctx, at: impl IntoIterator<Item = &'s Span>) -> Vec<DefId> {
    let files: FxHashSet<_> = at.into_iter().map(|s| s.file).collect();
    let mut fns = cx.unit_fns();
    fns.retain(|&d| files.contains(&cx.modules[cx.fn_info(d).module].file));
    fns
}

/// Adds what the functions given to `calls`, of body `body`, whose parameters and captures `known`
/// says, hold.
fn values_of(
    cx: &Ctx,
    calls: Vec<Expr>,
    body: (Option<&Block>, &Bound),
    found: &mut FxHashSet<Span>,
    out: &mut Vec<Traced>,
) -> Option<()> {
    for c in calls {
        let E::Call { args, .. } = &c.kind else {
            continue;
        };
        for a in args.iter().filter(|a| types::fn_like(cx, a.ty)) {
            out.push(traced(cx, a, body)?);
            found.insert(c.span);
        }
    }
    Some(())
}

/// The calls at the spans given.
struct CallsAt<'a>(&'a FxHashSet<Span>, Vec<Expr>);

impl Visit for CallsAt<'_> {
    fn expr(&mut self, e: &Expr) {
        if matches!(e.kind, E::Call { .. }) && self.0.contains(&e.span) {
            self.1.push(e.clone());
        }
    }
}

/// What the function value `e`, an expression of `body` (none: of an initializer), whose parameters
/// and captures `known` says, holds, if it is known.
fn traced(cx: &Ctx, e: &Expr, (body, known): (Option<&Block>, &Bound)) -> Option<Traced> {
    let mut trace = Trace { cx, values: 0 };
    let vals = trace.eval(e, body, known, 0)?;
    let mut out = Traced::default();
    let mut work = vals;
    while let Some(v) = work.pop() {
        if out.fns.len() > MAX_VALUES {
            return None;
        }
        out.fns.push(v.def);
        let Some(Def::Fn(f)) = &cx.defs[v.def.0 as usize] else {
            return None;
        };
        for c in &f.captures {
            match v.held.get(&c.inner) {
                Some(vals) => work.extend(vals.clone()?),
                None => out.types.push(f.body.locals[c.inner.0 as usize].ty),
            }
        }
    }
    let mut seen = FxHashSet::default();
    out.fns.retain(|&d| seen.insert(d));
    out.types.sort_unstable_by_key(|t| t.0);
    out.types.dedup();
    Some(out)
}

/// The functions the value `e`, an expression of `body`, may be, if they are known.
pub(super) fn fns_of(cx: &Ctx, e: &Expr, body: &Block) -> Option<Vec<DefId>> {
    let mut trace = Trace { cx, values: 0 };
    let vals = trace.eval(e, Some(body), &Bound::default(), 0)?;
    Some(vals.into_iter().map(|v| v.def).collect())
}

/// The functions variable `l` of `body` may be, if they are known.
pub(super) fn fns_in(cx: &Ctx, l: LocalId, body: &Block) -> Option<Vec<DefId>> {
    let mut trace = Trace { cx, values: 0 };
    let vals = trace.local(l, Some(body), &Bound::default(), 0)?;
    Some(vals.into_iter().map(|v| v.def).collect())
}

struct Trace<'a, 'm> {
    cx: &'a Ctx<'m>,
    values: usize,
}

impl Trace<'_, '_> {
    /// What the function-typed parameters and captures of body `d` hold, by all the calls of it.
    fn outer(&mut self, d: DefId, (lits, uses): (&Literals, &Uses), depth: u32) -> Bound {
        let cx = self.cx;
        let mut out = Bound::default();
        let Some(Def::Fn(f)) = &cx.defs[d.0 as usize] else {
            return out;
        };
        let fn_like = |l: LocalId| types::fn_like(cx, f.body.locals[l.0 as usize].ty);
        let made = lits
            .made_in
            .get(&d)
            .and_then(|p| match &cx.defs[p.0 as usize] {
                Some(Def::Fn(pf)) => Some((*p, &pf.body.block)),
                _ => None,
            });
        let mut caught = f.captures.iter().filter(|c| fn_like(c.inner)).peekable();
        if caught.peek().is_some() && depth < MAX_DEPTH {
            if let Some((p, block)) = made {
                let known = self.outer(p, (lits, uses), depth + 1);
                for c in caught {
                    let v = self.local(c.outer, Some(block), &known, depth + 1);
                    out.insert(c.inner, v);
                }
            }
        }
        for (i, p) in f.params.iter().skip(f.captures.len()).enumerate() {
            if fn_like(p.local) {
                let v = match f.body.locals[p.local.0 as usize].mutable {
                    true => None,
                    false => self.given(d, i, (lits, uses), depth),
                };
                out.insert(p.local, v);
            }
        }
        out
    }

    /// What the calls of function `d` give its parameter `i`.
    fn given(&mut self, d: DefId, i: usize, (lits, uses): (&Literals, &Uses), depth: u32) -> Vals {
        let cx = self.cx;
        if depth >= MAX_DEPTH || cx.c_exports.iter().any(|e| e.def == d) {
            return None;
        }
        let mut out = vec![];
        for u in uses.of(Code::Fn(d)) {
            if u.way != Way::Call {
                return None;
            }
            let at = FxHashSet::from_iter([u.span]);
            let mut calls = CallsAt(&at, vec![]);
            let (body, known) = match u.from {
                Code::Fn(c) => {
                    let Some(Def::Fn(f)) = &cx.defs[c.0 as usize] else {
                        return None;
                    };
                    walk::block(&f.body.block, &mut calls);
                    (Some(&f.body.block), self.outer(c, (lits, uses), depth + 1))
                }
                Code::Slot(g) => {
                    walk::expr(initializer(cx, g)?, &mut calls);
                    (None, Bound::default())
                }
                Code::Fields(_) => return None,
            };
            // Another call may be written at the same place: each is one of `d`, or not known.
            let mut any = false;
            for c in &calls.1 {
                let E::Call { callee, args } = &c.kind else {
                    continue;
                };
                match callee {
                    Callee::Def(k, _) if *k == d => {}
                    Callee::Indirect(_) => {}
                    _ => continue,
                }
                any = true;
                out.extend(self.eval(args.get(i)?, body, &known, depth + 1)?);
            }
            if !any {
                return None;
            }
        }
        Some(out)
    }

    /// The functions `e` may be, in body `b`, whose locals `known` says.
    fn eval(&mut self, e: &Expr, b: Option<&Block>, known: &Bound, depth: u32) -> Vals {
        self.values += 1;
        if depth > MAX_DEPTH || self.values > MAX_VALUES {
            return None;
        }
        let cx = self.cx;
        let e = shared(e);
        match &e.kind {
            E::Closure(k) => {
                let Some(Def::Fn(f)) = &cx.defs[k.0 as usize] else {
                    return None;
                };
                let mut held = Bound::default();
                for c in &f.captures {
                    if types::fn_like(cx, f.body.locals[c.inner.0 as usize].ty) {
                        held.insert(c.inner, self.local(c.outer, b, known, depth + 1));
                    }
                }
                Some(vec![Val {
                    def: *k,
                    held: Rc::new(held),
                }])
            }
            E::FnRef(d, _) => Some(vec![Val {
                def: *d,
                held: Rc::default(),
            }]),
            E::Lit(_) | E::Throw(_) => Some(vec![]),
            E::Local(l, _) => self.local(*l, b, known, depth),
            E::Global(d) if cx.global(*d).is_some_and(|g| !g.mutable) => {
                self.eval(initializer(cx, *d)?, None, &Bound::default(), depth + 1)
            }
            E::Call { callee, args } => match callee {
                Callee::Def(d, _) => self.call(*d, &Bound::default(), args, (b, known), depth),
                Callee::Indirect(fv) => {
                    let mut out = vec![];
                    for v in self.eval(fv, b, known, depth + 1)? {
                        out.extend(self.call(v.def, &v.held, args, (b, known), depth)?);
                    }
                    Some(out)
                }
                _ => None,
            },
            E::If { then, els, .. } => {
                let mut out = self.eval(then, b, known, depth + 1)?;
                out.extend(self.eval(els, b, known, depth + 1)?);
                Some(out)
            }
            E::Block(inner) => self.eval(inner.value.as_deref()?, b, known, depth + 1),
            E::WrapSome(x) | E::UnwrapSome(x, _) | E::Upcast(x) => {
                self.eval(x, b, known, depth + 1)
            }
            _ => None,
        }
    }

    /// The functions local `l` of body `b` may be: a parameter or capture that `known` says, or a
    /// variable never assigned again.
    fn local(&mut self, l: LocalId, b: Option<&Block>, known: &Bound, depth: u32) -> Vals {
        if let Some(v) = known.get(&l) {
            return v.clone();
        }
        let lets = Lets::of(self.cx, b?);
        let init = lets.only(l)?;
        self.eval(init, b, known, depth + 1)
    }

    /// The functions a call of `d` (`held`: what it captured) with `args`, expressions of the body
    /// `from` says, may return.
    fn call(
        &mut self,
        d: DefId,
        held: &Bound,
        args: &[Expr],
        (b, known): (Option<&Block>, &Bound),
        depth: u32,
    ) -> Vals {
        let cx = self.cx;
        let Some(Def::Fn(f)) = &cx.defs[d.0 as usize] else {
            return None;
        };
        if f.is_async || f.is_generator {
            return None;
        }
        let mut inner = held.clone();
        for (p, a) in f.params.iter().skip(f.captures.len()).zip(args) {
            let local = &f.body.locals[p.local.0 as usize];
            if types::fn_like(cx, local.ty) {
                let v = match local.mutable {
                    true => None,
                    false => self.eval(a, b, known, depth + 1),
                };
                inner.insert(p.local, v);
            }
        }
        let body = &f.body.block;
        let mut r = Returned(vec![]);
        walk::block(body, &mut r);
        r.0.extend(body.value.as_deref().cloned());
        let mut out = vec![];
        for x in &r.0 {
            out.extend(self.eval(x, Some(body), &inner, depth + 1)?);
        }
        Some(out)
    }
}
