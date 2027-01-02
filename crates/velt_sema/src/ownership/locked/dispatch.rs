//! The methods a call through an interface, a virtual method or a type parameter's method may run
//! (`super::super::local_async::targets`), for the summaries and the promise checks of `with`
//! callbacks (#4363): such a call follows the summaries of the methods it may run, as a call by
//! name follows its callee's. When they are not known completely (an `any` converted to the
//! interface, an object literal storing another value), it may run every method of its name and
//! every function object literals store under that name (`targets_by_name`), and it also does
//! what an unknown callee may (known targets do only what their summaries say). A `new` runs its
//! class's constructor, followed as a call by name is.
//!
//! Only the bodies whose summaries the checks may read are resolved ([`Dispatch::reach`]): the
//! functions asked about, what they call by name or give as a value and what their dispatched
//! calls may run, to a fixed point, so a program's other dispatched calls cost nothing.

use std::cell::OnceCell;

use rustc_hash::{FxHashMap, FxHashSet};

use velt_common::Span;

use super::super::local_async::targets::{
    method_name, targets_by_name, targets_for, ByName, Literals, Target,
};
use super::hidden::Hidden;
use super::of_unit::Holding;
use crate::ctx::Ctx;
use crate::hir::{Callee, Def, DefId, Expr, ExprKind as E, TyId, TyKind};

/// Is the call of `callee` (on a receiver of type `recv`) one through an interface that the
/// program has no value of: no class or object type implements it (`Ctx::has_impl`) or an
/// interface below it or one whose values convert to it, no `any` is converted to one of them,
/// and no extern hands the program a value made outside it? Such a call never runs, so it has no
/// targets at all, which is another answer than targets that aren't known: std's interface for
/// the sessions of a TLS server, in a program that has std's TLS code for `fetch` and makes no
/// server, says nothing of the program's own methods of that name (#8397).
pub(in crate::ownership) fn never_runs(
    cx: &Ctx,
    lits: &Literals,
    callee: &Callee,
    recv: Option<TyId>,
) -> bool {
    let iface = match callee {
        Callee::ParamMethod { iface, .. } => *iface,
        Callee::Dyn { .. } => match recv.map(|t| cx.ty.kind(t)) {
            Some(TyKind::Dyn(iface, _)) => *iface,
            _ => return false,
        },
        _ => return false,
    };
    let (from_any, outside) = lits.made_elsewhere();
    if outside {
        return false;
    }
    // The interface, and those whose values convert to it.
    let mut wanted = cx.converting_to(iface);
    wanted.push(iface);
    // Is `have`, or an interface above it, one of them?
    let gives = |have: DefId| {
        let mut seen = vec![];
        let mut work = vec![have];
        while let Some(i) = work.pop() {
            if wanted.contains(&i) {
                return true;
            }
            if seen.contains(&i) {
                continue;
            }
            seen.push(i);
            if let Some(info) = cx.iface(i) {
                work.extend(info.parents.iter().map(|p| p.iface));
            }
        }
        false
    };
    !from_any.iter().any(|&i| gives(i))
        && !(cx.impls.iter()).any(|i| gives(i.iface) && cx.has_impl(i))
}

/// The functions and closures the program has, in definition order: by units, those of std's unit
/// its code reaches (`lazy_std::walks`), told without reading the others, which decodes them.
pub(super) fn program_fns(cx: &Ctx) -> Vec<DefId> {
    (cx.fn_defs.iter().copied())
        .filter(|d| crate::body::lazy_std::walks(cx, *d))
        .collect()
}

/// The targets of each dispatched call of the bodies resolved, by the call's span, and the
/// closures among them (an object literal's functions), which are summarized as functions are.
#[derive(Default)]
pub(super) struct Dispatch {
    calls: FxHashMap<Span, Vec<Target>>,
    /// The calls among those whose targets were found by name (`targets_by_name`): not known
    /// completely, they also do what an unknown callee may.
    by_name: FxHashSet<Span>,
    /// The constructor each `new` of the bodies resolved runs, with whether its first
    /// parameter is `this` (which no argument of the `new` gives) and its type.
    ctors: FxHashMap<Span, (DefId, usize, Option<TyId>)>,
    /// The unit type: the type of the fresh value a constructor call is given for `this`.
    unit: Option<TyId>,
    /// The closures among the targets, with how many captured variables come first among their
    /// parameters (no argument of the call is given to those).
    closures: FxHashMap<DefId, usize>,
    /// The method each call with closures among its targets runs (`Firer.fire`), which a
    /// message names: an object literal's function has no name of its own.
    shown: FxHashMap<Span, String>,
    /// The methods each call runs without naming them (`super::hidden`), with the argument each
    /// runs on.
    hidden: FxHashMap<Span, Vec<(DefId, usize)>>,
    /// The closures made in the bodies resolved, whose captures the summaries ask for.
    pub(super) made: FxHashSet<DefId>,
    /// The bodies resolved that name no function as a value.
    nameless: FxHashSet<DefId>,
}

impl Dispatch {
    /// `from` (every function when `None`), every function those call by name and every
    /// function their dispatched calls may run, directly or through others; and the targets of
    /// the dispatched calls in those bodies, but for the bodies `kept` has the summary of, which
    /// nothing looks into. Before any body is taken out of `cx.defs`.
    pub(super) fn reach(
        cx: &Ctx,
        from: Option<FxHashSet<DefId>>,
        kept: &Holding,
    ) -> (Option<FxHashSet<DefId>>, Dispatch) {
        let lits: OnceCell<Literals> = OnceCell::new();
        let by_name = ByName::default();
        let hidden = Hidden::default();
        let mut out = Dispatch {
            unit: Some(cx.ty.unit),
            ..Dispatch::default()
        };
        let Some(from) = from else {
            for d in program_fns(cx) {
                out.resolve(cx, (&lits, &by_name, &hidden), d, &mut |_| {});
            }
            return (None, out);
        };
        let mut todo: Vec<DefId> = from.iter().copied().collect();
        let mut seen = from;
        while let Some(d) = todo.pop() {
            if kept.get(cx, d).is_some() {
                continue;
            }
            out.resolve(cx, (&lits, &by_name, &hidden), d, &mut |g| {
                if seen.insert(g) {
                    todo.push(g);
                }
            });
        }
        (Some(seen), out)
    }

    /// Records the targets of body `d`'s dispatched calls, and gives `found` each function it
    /// calls by name, gives as a value or may run through such a call.
    fn resolve(
        &mut self,
        cx: &Ctx,
        (lits, by_name, hidden): (&OnceCell<Literals>, &ByName, &Hidden),
        d: DefId,
        found: &mut dyn FnMut(DefId),
    ) {
        let Some(Some(Def::Fn(f))) = cx.defs.get(d.0 as usize) else {
            return;
        };
        let mut nameless = true;
        crate::visit_ref::exprs(&f.body.block, &mut |e| {
            if let E::New { def, .. } = &e.kind {
                // `new C(…)` runs `C`'s constructor, followed as a call by name is.
                if let Some(c) = cx.adt(*def).and_then(|a| a.ctor) {
                    let (this, ty) = match cx.defs.get(c.0 as usize) {
                        Some(Some(Def::Fn(g))) if g.self_ty.is_some() => {
                            (1, g.params.first().map(|p| p.ty))
                        }
                        Some(Some(Def::Fn(_))) => (0, None),
                        _ => return,
                    };
                    self.ctors.insert(e.span, (c, this, ty));
                    found(c);
                }
                return;
            }
            if let E::Closure(c) = &e.kind {
                self.made.insert(*c);
                return;
            }
            // A function given as a value (`fnAddress(neverPolled)`): a call that takes it reads
            // its summary (`super::gives::passed_fns`).
            if let E::FnRef(g, _) = &e.kind {
                nameless = false;
                found(*g);
                return;
            }
            let E::Call { callee, args } = &e.kind else {
                return;
            };
            let runs = hidden.targets(cx, callee, args);
            if !runs.is_empty() {
                runs.iter().for_each(|r| found(r.0));
                self.hidden.insert(e.span, runs);
            }
            if let Callee::Def(g, _) = callee {
                found(*g);
                return;
            }
            if !dispatched(callee) || self.calls.contains_key(&e.span) {
                return;
            }
            let lits = lits.get_or_init(|| Literals::scan(cx));
            // Not known completely: what the call may run by its method's name.
            let recv = args.first().map(|a| a.ty);
            let t = match targets_for(cx, lits, callee, recv) {
                Some(t) => t,
                // Through an interface the program has no value of: it runs nothing.
                None if never_runs(cx, lits, callee, recv) => return,
                None => {
                    let Some(t) = targets_by_name(cx, (lits, by_name), callee, recv) else {
                        return;
                    };
                    self.by_name.insert(e.span);
                    t
                }
            };
            for &(g, _) in &t {
                if cx.fn_info(g).kind == crate::defs::FnKind::Closure {
                    let caps = match cx.defs.get(g.0 as usize) {
                        Some(Some(Def::Fn(f))) => f.captures.len(),
                        _ => 0,
                    };
                    self.closures.insert(g, caps);
                    if let Some((o, m)) = method_name(cx, callee, recv) {
                        self.shown.insert(e.span, format!("{o}.{m}"));
                    }
                }
                found(g);
            }
            self.calls.insert(e.span, t);
        });
        if nameless {
            self.nameless.insert(d);
        }
    }

    /// The methods the dispatched call at `span` may run, with how many of its arguments each
    /// does not take first; empty when they are not known.
    pub(super) fn targets(&self, span: Span) -> &[Target] {
        self.calls.get(&span).map_or(&[], |t| t.as_slice())
    }

    /// The methods the call at `span` runs without naming them, with the argument each runs on.
    pub(super) fn hidden(&self, span: Span) -> &[(DefId, usize)] {
        self.hidden.get(&span).map_or(&[], |t| t.as_slice())
    }

    /// Were the targets of the dispatched call at `span` found by name, so not known completely?
    pub(super) fn by_name(&self, span: Span) -> bool {
        self.by_name.contains(&span)
    }

    /// The constructor the `new` at `span` runs, with how many of its parameters (`this`) no
    /// argument of the `new` gives.
    pub(super) fn ctor(&self, span: Span) -> Option<(DefId, usize)> {
        self.ctors.get(&span).map(|&(c, this, _)| (c, this))
    }

    /// The types [`Dispatch::as_ctor_call`] gives the `new` at `span` beyond its arguments': the
    /// call's (the unit type) and the new object's, when a constructor runs.
    pub(super) fn ctor_call_types(&self, span: Span) -> Option<(TyId, TyId)> {
        let (&(_, _, ty), unit) = (self.ctors.get(&span)?, self.unit?);
        Some((unit, ty.unwrap_or(unit)))
    }

    /// `new C(args)` at `span` as the call by name of `C`'s constructor that it is, which every
    /// check follows as it follows any call by name: the callee, and `args` with the new object
    /// for `this` in front when the constructor takes one. That object holds the arguments
    /// `held` (indices into `args`, those the constructor stores into `this`): it reaches what
    /// they reach, so a promise on `this` uses them (`super::summary::call_flows` follows a
    /// store of `this` as one of them). `Err` gives `args` back when no constructor runs.
    pub(super) fn as_ctor_call(
        &self,
        span: Span,
        args: Vec<Expr>,
        held: &[usize],
    ) -> Result<(Callee, Vec<Expr>), Vec<Expr>> {
        let Some((c, this, made)) = self.ctor_object(span, &args, held) else {
            return Err(args);
        };
        let out: Vec<Expr> = std::iter::repeat_n(made, this).chain(args).collect();
        Ok((Callee::Def(c, vec![]), out))
    }

    /// The constructor the `new` at `span` runs, how many of its parameters (`this`) come before
    /// `args`, and the object given for those ([`Dispatch::as_ctor_call`]).
    pub(super) fn ctor_object(
        &self,
        span: Span,
        args: &[Expr],
        held: &[usize],
    ) -> Option<(DefId, usize, Expr)> {
        let (&(c, this, ty), unit) = (self.ctors.get(&span)?, self.unit?);
        let made = Expr {
            kind: E::Tuple(held.iter().filter_map(|&a| args.get(a).cloned()).collect()),
            ty: ty.unwrap_or(unit),
            span,
        };
        Some((c, this, made))
    }

    /// May the body of `d` name a function as a value? Not when it was looked through here and
    /// names none.
    pub(super) fn names_fns(&self, d: DefId) -> bool {
        !self.nameless.contains(&d)
    }

    /// The unit type, the type checks give a constructor call (which makes no promise of its
    /// own) and the new object of a constructor without a `this` parameter.
    pub(super) fn unit(&self) -> Option<TyId> {
        self.unit
    }

    /// Gives `f` the `new` at `span` with arguments `args` as [`Dispatch::as_ctor_call`]'s call,
    /// and puts back what `f` leaves in the arguments (the copies a check wraps them in).
    /// Nothing when no constructor runs.
    pub(super) fn with_ctor_call(
        &self,
        span: Span,
        args: &mut Vec<Expr>,
        held: &[usize],
        f: impl FnOnce(&Callee, &mut Vec<Expr>),
    ) {
        let taken = std::mem::take(args);
        *args = match self.as_ctor_call(span, taken, held) {
            Ok((callee, mut all)) => {
                f(&callee, &mut all);
                let this = self.ctors.get(&span).map_or(0, |c| c.1);
                all.drain(..this.min(all.len()));
                all
            }
            Err(back) => back,
        };
    }

    /// The method closure `d` runs as when the call at `span` runs it (`Sparker.spark`), for a
    /// message: an object literal's function has no name of its own.
    pub(super) fn shown(&self, d: DefId, span: Span) -> Option<&str> {
        if !self.closures.contains_key(&d) {
            return None;
        }
        self.shown.get(&span).map(String::as_str)
    }

    /// Is closure `d` a method a dispatched call may run (an object literal's function), which
    /// has a summary of its own?
    pub(super) fn runs_closure(&self, d: DefId) -> bool {
        self.closures.contains_key(&d)
    }

    /// The argument of a dispatched call that target `t`'s parameter `p` receives: the target skips
    /// the call's first `t.1` arguments (an object literal's function, the receiver), and a
    /// closure's captured variables, its first parameters, receive none.
    pub(super) fn arg_of(&self, (g, skip): Target, p: usize) -> Option<usize> {
        let caps = self.closures.get(&g).copied().unwrap_or(0);
        p.checked_sub(caps).map(|q| q + skip)
    }
}

/// A call through an interface, a virtual method or a type parameter's method.
pub(super) fn dispatched(callee: &Callee) -> bool {
    matches!(
        callee,
        Callee::Virtual { .. } | Callee::Dyn { .. } | Callee::ParamMethod { .. }
    )
}
