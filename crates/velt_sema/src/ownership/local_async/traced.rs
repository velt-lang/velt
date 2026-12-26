//! The functions an installed value holds, where the code that makes it says them one by one
//! (#5224): `serve(options, compress()(handler))` installs the closure `compress()` returns made
//! for this `handler`, and no other handler `compress()` was ever given. A type says less: every
//! function of the program that is a `Handler` could be the one that closure captured.
//!
//! Followed: a closure and what it captured, a declared function, a `const`, a parameter of a
//! function followed by its call, a call of a function or of a function value followed itself,
//! and either side of a conditional. Anything else (a field, an element, a `let`, a method) says
//! nothing, and then the types do (`super::holds`).

use std::rc::Rc;

use rustc_hash::{FxHashMap, FxHashSet};

use velt_common::Span;

use crate::ctx::Ctx;
use crate::hir::{Block, Callee, Def, DefId, Expr, ExprKind as E, LocalId, TyId};
use crate::ownership::local_closures::walk::{self, Visit};

use super::module_installs::{initializer, Lets, Returned};
use super::types;
use super::worker_uses::shared;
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
            values_of(cx, calls.1, None, &mut found, &mut out)?;
        }
    }
    for d in fns_with(cx, &at) {
        if let Some(Def::Fn(f)) = &cx.defs[d.0 as usize] {
            let mut calls = CallsAt(&at, vec![]);
            walk::block(&f.body.block, &mut calls);
            values_of(cx, calls.1, Some(&f.body.block), &mut found, &mut out)?;
        }
    }
    (found.len() == at.len()).then_some(out)
}

/// The functions of the modules that calls at one of `at` are in.
pub(super) fn fns_with<'s>(cx: &Ctx, at: impl IntoIterator<Item = &'s Span>) -> Vec<DefId> {
    let files: FxHashSet<_> = at.into_iter().map(|s| s.file).collect();
    let mut fns = cx.unit_fns();
    fns.retain(|&d| files.contains(&cx.modules[cx.fn_info(d).module].file));
    fns
}

/// Adds what the functions given to `calls`, of body `body`, hold.
fn values_of(
    cx: &Ctx,
    calls: Vec<Expr>,
    body: Option<&Block>,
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

/// What the function value `e`, an expression of `body` (none: of an initializer), holds, if it is
/// known.
fn traced(cx: &Ctx, e: &Expr, body: Option<&Block>) -> Option<Traced> {
    let mut trace = Trace { cx, values: 0 };
    let vals = trace.eval(e, body, &Bound::default(), 0)?;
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

struct Trace<'a, 'm> {
    cx: &'a Ctx<'m>,
    values: usize,
}

impl Trace<'_, '_> {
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
        let mut lets = Lets::default();
        walk::block(b?, &mut lets);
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
