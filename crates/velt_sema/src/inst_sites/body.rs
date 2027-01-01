//! What one body says of instantiations ([`Body`]), and with it what that is in the program at hand
//! ([`Uses`]).
//!
//! Five passes ask it of every body of the program, some twice, and a save under `velt dev` leaves all but a
//! few bodies as they were. It is of the body alone, so a kept check keeps it with the definition until that is
//! written (`DefTable::kept_sites`, #7066).

use std::rc::Rc;

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::Span;

use super::{constructed, guards_of, site, ParamCall, Site};
use crate::ctx::Ctx;
use crate::hir::{self, Callee, DefId, Expr, ExprKind as E, TyId, TyKind};
use crate::types::Types;

/// A definition instantiated: its type arguments, and where.
pub(crate) type Call = (DefId, Vec<TyId>, Span);

/// The requirements of the conversions between types whose fields are known only per instantiation
/// (`crate::generic_spread`), which each body has some of: by the two types and the place.
pub(crate) type Converts = FxHashMap<(TyId, TyId, Span), TyId>;

/// The types one function body (or one type's field initializers) mentions, and the definitions it
/// instantiates. (A type's kind never changes, so it is the same wherever the body is.)
#[derive(Clone, Default, PartialEq, Debug)]
pub(crate) struct Body {
    /// Every type mentioned (expressions, locals, type arguments), with its first span.
    types: Vec<(TyId, Span)>,
    /// The definitions it names with type arguments, but for what `news` make, each with its guard bits
    /// ([`super::carry_guard`]).
    calls: Vec<(Call, u64)>,
    /// The types it constructs ([`constructed`]).
    news: Vec<(Call, u64)>,
    pub closures: Vec<DefId>,
    /// The guard bits of each of `closures`, where the closure is made.
    pub closure_guards: Vec<u64>,
    /// The conversions to an interface value or a dynamic type: `ToDyn` of any value, and an
    /// `Upcast` whose operand is already an interface value (to `any` or a wider interface; a
    /// `ToDyn` made that interface value). The type converted, the type it converts to, and
    /// the span.
    pub converts: Vec<(TyId, TyId, Span)>,
    pub param_calls: Vec<(ParamCall, Span)>,
}

impl Body {
    /// What function body `body` says; without `types`, not which types it mentions.
    pub(super) fn of(tys: &Types, body: &hir::Body, types: bool, converts: &Converts) -> Body {
        let mut b = Body::default();
        let mut seen: FxHashSet<TyId> = FxHashSet::default();
        for l in body.locals.iter().filter(|_| types) {
            if seen.insert(l.ty) {
                b.types.push((l.ty, l.span));
            }
        }
        let guards = guards_of(tys, &body.block);
        crate::visit_ref::exprs(&body.block, &mut |e: &Expr| {
            let guard = guards.get(&(e as *const Expr)).copied().unwrap_or(0);
            b.add(tys, types.then_some(&mut seen), e, guard, converts);
        });
        b
    }

    /// Adds what expression `e` says; `seen`: the types mentioned so far, `None` where nobody asks for
    /// them; `guard`: its guard bits.
    pub(super) fn add(
        &mut self,
        tys: &Types,
        mut seen: Option<&mut FxHashSet<TyId>>,
        e: &Expr,
        guard: u64,
        converts: &Converts,
    ) {
        add_site(tys, self, seen.as_deref_mut(), e, guard);
        if let Some(seen) = seen.filter(|_| !converts.is_empty()) {
            convert_site(self, seen, e, converts);
        }
    }
}

/// What a unit of code says ([`Body`]), with what other definitions make of it.
#[derive(Clone, Default)]
pub(crate) struct Uses {
    body: Rc<Body>,
    /// Without it nobody is told of `types`: the calls are all that was asked for.
    typed: bool,
    /// The types of the parameters and the result, each once, where they were asked for.
    signature: Vec<(TyId, Span)>,
    /// What the types it constructs instantiate ([`constructed`]).
    made: Vec<(Call, u64)>,
    /// The methods the class types among [`Uses::types`] dispatch dynamically to, with those types'
    /// arguments and the span of the type (filled by the pass: `dispatch::Dispatch`).
    pub dyn_calls: Vec<Call>,
}

impl std::ops::Deref for Uses {
    type Target = Body;

    fn deref(&self) -> &Body {
        &self.body
    }
}

impl Uses {
    pub(super) fn of(body: Rc<Body>, typed: bool) -> Uses {
        Uses {
            body,
            typed,
            ..Uses::default()
        }
    }

    /// Adds the types of a signature, at `span`.
    pub(super) fn sign(&mut self, types: impl Iterator<Item = TyId>, span: Span) {
        for t in types {
            if !self.signature.iter().any(|(s, _)| *s == t) {
                self.signature.push((t, span));
            }
        }
    }

    /// Adds what the types it constructs instantiate.
    pub(super) fn construct(&mut self, cx: &mut Ctx) {
        for ((c, targs, span), guard) in &self.body.news {
            let of = constructed(cx, *c, targs.clone()).into_iter();
            self.made
                .extend(of.map(|(callee, args)| ((callee, args, *span), *guard)));
        }
    }

    /// Every type mentioned, with its first span.
    pub(crate) fn types(&self) -> impl Iterator<Item = &(TyId, Span)> {
        let other = |(t, _): &&(TyId, Span)| !self.signature.iter().any(|(s, _)| s == t);
        let own = self.body.types.iter().filter(|_| self.typed);
        self.signature.iter().chain(own.filter(other))
    }

    /// The definitions it instantiates, each with its guard bits ([`super::carry_guard`]).
    pub(crate) fn calls(&self) -> impl Iterator<Item = (&Call, u64)> {
        let all = self.body.calls.iter().chain(&self.made);
        all.map(|(call, guard)| (call, *guard))
    }

    /// The defs whose requirements this unit's requirements are made of (those of param calls
    /// are found during the visits: [`super::resolve_param_calls`]).
    pub(crate) fn reads(&self) -> impl Iterator<Item = DefId> + '_ {
        let calls = self.calls().map(|(c, _)| c.0);
        let dyn_calls = self.dyn_calls.iter().map(|(d, _, _)| *d);
        calls.chain(self.closures.iter().copied()).chain(dyn_calls)
    }

    /// The work of one visit, for [`crate::dispatch::instantiation_work`].
    pub(crate) fn size(&self) -> u64 {
        let n = self.types().count() + self.calls().count() + self.closures.len();
        (n + self.dyn_calls.len() + self.param_calls.len()) as u64
    }

    /// Adds the methods the types mentioned dispatch to.
    pub(crate) fn dispatch(&mut self, cx: &mut Ctx, dispatch: &mut crate::dispatch::Dispatch) {
        let mut found = vec![];
        for (t, span) in self.types() {
            let targets = dispatch.targets(cx, *t).into_iter();
            found.extend(targets.map(|(m, args)| (m, args, *span)));
        }
        self.dyn_calls.extend(found);
    }

    /// Adds the methods a dynamic value of the types mentioned runs by name ([`crate::glue_reach`]).
    pub(crate) fn dispatch_named(&mut self, cx: &mut Ctx, reach: &mut crate::glue_reach::Reach) {
        let mut found: Vec<Call> = vec![];
        for (t, span) in self.types() {
            let targets = reach.named(cx, *t).into_iter();
            found.extend(targets.map(|(m, args)| (m, args, *span)));
        }
        let mut known: FxHashSet<(DefId, Vec<TyId>)> = (self.dyn_calls.iter())
            .map(|(m, args, _)| (*m, args.clone()))
            .collect();
        found.retain(|(m, args, _)| known.insert((*m, args.clone())));
        self.dyn_calls.extend(found);
    }

    /// For tests: one that instantiates `calls` and makes `closures`.
    #[cfg(test)]
    pub(crate) fn for_test(calls: Vec<Call>, closures: Vec<DefId>) -> Uses {
        let body = Body {
            calls: calls.into_iter().map(|c| (c, 0)).collect(),
            closures,
            ..Body::default()
        };
        Uses::of(Rc::new(body), true)
    }
}

/// Records the requirement (`TyOp::Convert`) of conversion `e` (an `Upcast` between two types
/// whose fields are known only per instantiation, `crate::generic_spread`) as a type `e`
/// mentions, so each instantiation reduces it.
fn convert_site(b: &mut Body, seen: &mut FxHashSet<TyId>, e: &Expr, converts: &Converts) {
    use crate::hir::{ExprKind as H, Intrinsic};
    let mut note = |key: (TyId, TyId, Span)| {
        if let Some(&op) = converts.get(&key) {
            if seen.insert(op) {
                b.types.push((op, e.span));
            }
        }
    };
    let key = match &e.kind {
        H::Upcast(inner) => Some((inner.ty, e.ty, e.span)),
        // A value of a generic body boxed as a dynamic type (`never_call_requirement`).
        H::ToDyn { expr, .. } => Some((expr.ty, e.ty, e.span)),
        H::Call {
            callee: crate::hir::Callee::Intrinsic(Intrinsic::KeyRead | Intrinsic::KeyWrite),
            args,
        } => Some((args[0].ty, args[1].ty, e.span)),
        H::Call {
            callee: crate::hir::Callee::Intrinsic(Intrinsic::SpreadObject),
            args,
        } => {
            // Of an `Object.assign`: what its sources must not be (`object_assign_new`).
            if let Some(first) = args.first() {
                note((first.ty, first.ty, e.span));
            }
            Some((e.ty, e.ty, e.span))
        }
        // A member of an intersection's part (`crate::part_access`).
        H::Call {
            callee: Callee::ParamMethod { .. },
            args,
        } => args.first().map(|recv| (recv.ty, e.ty, e.span)),
        _ => None,
    };
    if let Some(key) = key {
        note(key);
    }
}

/// Records what expression `e` mentions and instantiates in `b` (`guard`: its guard bits).
fn add_site(
    tys: &Types,
    b: &mut Body,
    mut seen: Option<&mut FxHashSet<TyId>>,
    e: &Expr,
    guard: u64,
) {
    let mut mention = |b: &mut Body, ts: &[TyId]| {
        let Some(seen) = seen.as_deref_mut() else {
            return;
        };
        for t in ts {
            if seen.insert(*t) {
                b.types.push((*t, e.span));
            }
        }
    };
    mention(b, &[e.ty]);
    match site(tys, e) {
        Some(Site::Call(d, targs)) => {
            mention(b, &targs);
            b.calls.push(((d, targs, e.span), guard));
        }
        Some(Site::Closure(c)) => {
            b.closures.push(c);
            b.closure_guards.push(guard);
        }
        Some(Site::New(d, targs)) => b.news.push(((d, targs, e.span), guard)),
        Some(Site::Param(p)) => {
            mention(b, &p.margs);
            b.param_calls.push((p, e.span));
        }
        None => {}
    }
    match &e.kind {
        E::ToDyn { expr, .. } => b.converts.push((expr.ty, e.ty, e.span)),
        E::Upcast(inner) if matches!(tys.kind(inner.ty), TyKind::Dyn(..)) => {
            b.converts.push((inner.ty, e.ty, e.span))
        }
        _ => {}
    }
}
