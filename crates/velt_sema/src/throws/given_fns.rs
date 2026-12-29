//! What a call of a std function throws that only the functions given to it throw
//! (`xs.sort((a, b) => a - b)`, `xs.forEach(show)`). Std writes no `throws` clause on a function that
//! takes one, and one error type for all says that every call may throw (`throws::common`). For a
//! caller written `throws never`, the functions given at the call say it: an arrow or a function by
//! name is looked into like any other callee ([`given_at`]), if the std function throws nothing of its
//! own ([`Walk`]).
//!
//! Read from the bodies as they were checked, once what throws is known: nothing here asks for
//! another check.

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::Span;

use super::own_clauses::shown_srcs;
use crate::ctx::Ctx;
use crate::defs::ThrowSrc;
use crate::hir::{self, Callee, Def, DefId, ExprKind as E, Intrinsic, LocalId, TyKind};

/// The parameters of a function (as positions of a call's arguments) through which it throws.
type Params = FxHashSet<usize>;

/// The functions whose errors are all that the call of std's `g` at `span` in the body of `d` throws,
/// each as a call of it; `None` where it may throw anything else.
pub(super) fn given_at(cx: &mut Ctx, d: DefId, g: DefId, span: Span) -> Option<Vec<ThrowSrc>> {
    let through = Walk::default().through_params(cx, g)?;
    let mut out = vec![];
    for args in calls_at(cx, d, g, span)? {
        for &p in &through {
            let arg = args.get(p)?;
            let held = held_fn(cx, d, arg);
            let arg = peel(held.as_ref().unwrap_or(arg));
            match &arg.kind {
                E::Closure(f) => out.push(ThrowSrc::Call(*f, vec![], arg.span)),
                E::FnRef(f, targs) => out.push(ThrowSrc::Call(*f, targs.clone(), arg.span)),
                // Left out: nothing to call.
                E::Lit(hir::Lit::Null) => {}
                _ => return None,
            }
        }
    }
    Some(out)
}

/// What the `const` `x` of the body of `d` holds (`const desc = (a, b) => b - a; xs.sort(desc)`).
fn held_fn(cx: &Ctx, d: DefId, x: &hir::Expr) -> Option<hir::Expr> {
    let E::Local(l, _) = peel(x).kind else {
        return None;
    };
    let Some(Def::Fn(f)) = &cx.defs[d.0 as usize] else {
        return None;
    };
    if f.body.locals[l.0 as usize].mutable {
        return None;
    }
    struct Init(LocalId, Option<hir::Expr>);
    impl crate::visit_ref::Visit for Init {
        fn stmt(&mut self, s: &hir::Stmt) {
            if let hir::StmtKind::Let { local, init } = &s.kind {
                if *local == self.0 {
                    self.1.clone_from(init);
                }
            }
        }
    }
    let mut init = Init(l, None);
    crate::visit_ref::block(&f.body.block, &mut init);
    init.1
}

/// The locals of `f` that its body assigns.
pub(crate) fn assigned(f: &hir::FnDef) -> FxHashSet<LocalId> {
    let mut out = FxHashSet::default();
    crate::visit_ref::exprs(&f.body.block, &mut |e| {
        if let E::Assign { place, .. } = &e.kind {
            if let E::Local(l, _) = place.kind {
                out.insert(l);
            }
        }
    });
    out
}

/// Is what is awaited at `span` in the body of `d` a promise that std made of a value, which never
/// rejects (`await Promise.resolve()`)?
pub(super) fn awaits_value(cx: &Ctx, d: DefId, span: Span) -> bool {
    let mut found = None;
    each_call(cx, d, span, &mut |callee, args| {
        let of = |name| matches!(callee, Callee::Def(g, _) if Some(*g) == cx.prelude_fn(name));
        // A value with a `then` of its own is followed, and an `any` may not be of the type asked for.
        let plain = |x: &hir::Expr| {
            let mut dynamic = false;
            crate::visit_ref::exprs_in(x, &mut |e| dynamic |= cx.dynamic(e.ty).is_some());
            if dynamic {
                return false;
            }
            let t = cx.ty.core(x.ty).unwrap_or(x.ty);
            let k = cx.ty.kind(t);
            cx.ty.is_numeric(t) || matches!(k, TyKind::Str | TyKind::Bool | TyKind::Array(_))
        };
        let value = of("promiseResolveVoid") || of("promiseResolve") && args.iter().all(plain);
        found = Some(found.unwrap_or(true) && value);
    });
    found == Some(true)
}

/// The locals of a function that hold a parameter of the std function looked at, each with that
/// parameter's position in a call: its own parameters, or what a closure in it captured of them.
type Held = FxHashMap<LocalId, usize>;

/// Std's sort by a comparator (std/lang/sort/stable.velt): it throws what its comparator, the second
/// parameter, threw, once the array is as it was.
const SORTS: (&str, usize) = ("std/lang/sort/stable::stableSort", 1);

/// The walk through std's functions from one of them.
#[derive(Default)]
struct Walk {
    open: FxHashSet<DefId>,
    done: FxHashMap<DefId, Option<Params>>,
}

impl Walk {
    /// The parameters of `g`, a function of std, through which it throws, if it throws nothing else.
    fn through_params(&mut self, cx: &mut Ctx, g: DefId) -> Option<Params> {
        if let Some(known) = self.done.get(&g) {
            return known.clone();
        }
        if cx.fn_info(g).name == SORTS.0 {
            return Some(Params::from_iter([SORTS.1]));
        }
        self.open.insert(g);
        let held = param_locals(cx, g);
        // Through none of them: what it throws isn't seen here (what it returns rejects).
        let out = self.through(cx, g, &held).filter(|ps| !ps.is_empty());
        self.open.remove(&g);
        self.done.insert(g, out.clone());
        out
    }

    /// Those that what `f`, the function itself or a closure in it, calls through `held` are.
    fn through(&mut self, cx: &mut Ctx, f: DefId, held: &Held) -> Option<Params> {
        let mut out = Params::default();
        for s in shown_srcs(cx, f) {
            let at = s.span();
            match s {
                ThrowSrc::Direct(t, _) if cx.ty.is_bottom(t) => {}
                // `throw` of an error of its own (`own_clauses::mark`).
                ThrowSrc::Through(t, _) if t == cx.ty.never => return None,
                ThrowSrc::Direct(..) | ThrowSrc::Through(..) | ThrowSrc::Indirect(..) => {
                    out.extend(called_params(cx, f, at, held)?);
                }
                ThrowSrc::Call(h, _, _) => {
                    if cx.fn_throws(h).is_none_or(|t| cx.ty.is_bottom(t)) {
                        continue;
                    }
                    // One that is being looked at already may throw through any function it is given.
                    let through = match self.open.contains(&h) {
                        true => None,
                        false => Some(self.through_params(cx, h)?),
                    };
                    for args in calls_at(cx, f, h, at)? {
                        for (i, x) in args.iter().enumerate() {
                            let asked = match &through {
                                Some(ps) => ps.contains(&i),
                                None => holds_fn(cx, x),
                            };
                            if asked {
                                out.extend(self.of_arg(cx, x, held)?);
                            }
                        }
                    }
                }
                ThrowSrc::Slot { .. } | ThrowSrc::AnyCall(_) | ThrowSrc::Defaults(..) => {
                    return None
                }
            }
        }
        Some(out)
    }

    /// The parameters through which the function value `x`, given on by std's code, throws.
    fn of_arg(&mut self, cx: &mut Ctx, x: &hir::Expr, held: &Held) -> Option<Params> {
        match &peel(x).kind {
            E::Local(l, _) => held.get(l).map(|&p| Params::from_iter([p])),
            E::Lit(hir::Lit::Null) => Some(Params::default()),
            E::FnRef(f, _) => {
                let quiet = cx.fn_throws(*f).is_none_or(|t| cx.ty.is_bottom(t));
                quiet.then(Params::default)
            }
            E::Closure(c) => {
                let captured = match &cx.defs[c.0 as usize] {
                    Some(Def::Fn(f)) => (f.captures.iter())
                        .filter_map(|c| Some((c.inner, *held.get(&c.outer)?)))
                        .collect(),
                    _ => return None,
                };
                self.through(cx, *c, &captured)
            }
            _ => None,
        }
    }
}

fn holds_fn(cx: &Ctx, x: &hir::Expr) -> bool {
    let t = cx.ty.core(x.ty).unwrap_or(x.ty);
    matches!(cx.ty.kind(t), TyKind::FnPtr { .. })
}

/// The parameters in `held` that the calls at `span` in the body of `f` call; `None` where one calls
/// something else, or there is none.
fn called_params(cx: &Ctx, f: DefId, span: Span, held: &Held) -> Option<Params> {
    let (mut out, mut all) = (Params::default(), true);
    each_call(cx, f, span, &mut |callee, _| {
        let param = match callee {
            Callee::Indirect(f) => match peel(f).kind {
                E::Local(l, _) => held.get(&l).copied(),
                _ => None,
            },
            _ => None,
        };
        all &= param.is_some();
        out.extend(param);
    });
    (all && !out.is_empty()).then_some(out)
}

/// The parameters of `g` that are never written.
fn param_locals(cx: &Ctx, g: DefId) -> Held {
    let Some(Def::Fn(f)) = &cx.defs[g.0 as usize] else {
        return Held::default();
    };
    let written = assigned(f);
    let locals = f.params.iter().map(|p| p.local).enumerate();
    locals
        .filter(|(_, l)| !written.contains(l))
        .map(|(i, l)| (l, i))
        .collect()
}

/// The arguments of each call of `g` at `span` in the body of `d`; `None` without one.
fn calls_at(cx: &Ctx, d: DefId, g: DefId, span: Span) -> Option<Vec<Vec<hir::Expr>>> {
    let mut out = vec![];
    each_call(cx, d, span, &mut |callee, args| {
        if matches!(callee, Callee::Def(h, _) if *h == g) {
            out.push(args.to_vec());
        }
    });
    (!out.is_empty()).then_some(out)
}

/// `look` at each call at `span` in the body of `d` that is no intrinsic.
fn each_call(cx: &Ctx, d: DefId, span: Span, look: &mut dyn FnMut(&Callee, &[hir::Expr])) {
    let Some(Def::Fn(f)) = &cx.defs[d.0 as usize] else {
        return;
    };
    crate::visit_ref::exprs(&f.body.block, &mut |e| {
        if let E::Call { callee, args } = &e.kind {
            if e.span == span && !matches!(callee, Callee::Intrinsic(_)) {
                look(callee, args);
            }
        }
    });
}

/// `e` without what a function value passes through on its way into a call.
pub(crate) fn peel(mut e: &hir::Expr) -> &hir::Expr {
    loop {
        e = match &e.kind {
            E::WrapSome(x) | E::UnwrapSome(x, _) => x,
            E::Call {
                callee: Callee::Intrinsic(Intrinsic::Share | Intrinsic::Transfer),
                args,
            } if args.len() == 1 => &args[0],
            _ => return e,
        }
    }
}
