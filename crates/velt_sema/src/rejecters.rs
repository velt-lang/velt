//! May a function that rejects a promise be called where no name says so? A promise's `reject` that the
//! program only calls (`reject(x)`) is seen with what it is given (`values_thrown`). One it keeps, in a
//! variable, an object or an `any`, may be the function any call through an `any` calls (`o.stop(x)`),
//! or that std calls (`setTimeout(no, 1, x)`): with [`keeps`] somewhere in the program such calls
//! ([`may_give`]) count as giving std a value to throw, and without it none of them can.
//!
//! It is right to say yes too often, never no: a rejecter comes from
//! - the second parameter of a `new Promise`'s function, used other than to call it;
//! - `Promise.withResolvers()`, however its result is used;
//! - a `then(resolve, reject)` of the program's own, which a promise calls with its own;
//! - a method of std that ends something with an error, read from an `any` as a value
//!   (`const f = controller.error`). One read by a name known only at run time ends the program, as
//!   the method of such an object can't be a value yet (#924).

use crate::ctx::Ctx;
use crate::hir::{self, Callee, Def, DefId, ExprKind as E, Intrinsic, LocalId};
use crate::names_errors::exprs_of;
use crate::values_thrown::REJECTS;
use crate::weak_threads::peel;

const THEN: &str = "then";

/// Does the code of definition `d`, the program's own, have a rejecter it doesn't only call?
pub(crate) fn keeps(cx: &Ctx, d: DefId) -> bool {
    if let Some(Def::Fn(f)) = cx.defs.get(d.0 as usize).and_then(|d| d.as_ref()) {
        let of = |i: usize| f.params.get(f.captures.len() + i).map(|p| p.local);
        let info = cx.try_fn(d);
        // The function of a `new Promise` (`finish_promise_new`).
        if info.is_some_and(|i| i.keeps_fn_params) && of(1).is_some_and(|r| !called(cx, f, r, 0)) {
            return true;
        }
        if f.name.ends_with(".then") && f.params.len() > 2 {
            return true;
        }
    }
    // `(resolve, reject) => …`, looked at itself; `(...settle) => …` has both in one value.
    let two_params = |x: &hir::Expr| match &peel(x).kind {
        E::Closure(c) => match cx.defs.get(c.0 as usize).and_then(|d| d.as_ref()) {
            Some(Def::Fn(f)) => f.params.len() == f.captures.len() + 2,
            _ => false,
        },
        _ => false,
    };
    let resolvers = cx.prelude_fn("promiseWithResolvers");
    let new = cx.prelude_fn("promiseNew");
    let mut found = false;
    exprs_of(cx, d, &mut |_, e| {
        found |= match &e.kind {
            E::Lit(hir::Lit::Str(s)) => &**s == THEN,
            E::AdtLit { def, .. } => cx
                .adt(*def)
                .is_some_and(|a| a.fields.iter().any(|f| f.name == THEN)),
            E::Call {
                callee: Callee::Def(g, _),
                args,
            } => resolvers == Some(*g) || new == Some(*g) && !args.first().is_some_and(two_params),
            E::Call {
                callee: Callee::Intrinsic(Intrinsic::AnyGet),
                args,
            } => args.get(1).is_some_and(
                |k| matches!(&k.kind, E::Lit(hir::Lit::Str(s)) if REJECTS.contains(&&**s)),
            ),
            _ => false,
        }
    });
    found
}

/// Is local `r` of `f` only called, by the closures that capture it too?
fn called(cx: &Ctx, f: &hir::FnDef, r: LocalId, depth: u32) -> bool {
    if depth > 16 {
        return false;
    }
    let (mut uses, mut calls, mut kept) = (0, 0, false);
    crate::visit::exprs(&f.body.block, &mut |e| match &e.kind {
        E::Local(l, _) if *l == r => uses += 1,
        E::Call {
            callee: Callee::Indirect(c),
            ..
        } if matches!(&peel(c).kind, E::Local(l, _) if *l == r) => calls += 1,
        E::Closure(c) => match cx.defs.get(c.0 as usize).and_then(|d| d.as_ref()) {
            Some(Def::Fn(g)) => {
                for k in g.captures.iter().filter(|k| k.outer == r) {
                    kept |= !called(cx, g, k.inner, depth + 1);
                }
            }
            _ => kept = true,
        },
        _ => {}
    });
    !kept && uses == calls
}

/// What `e` gives a function that nothing says is a rejecter, but which may be one the program keeps
/// ([`keeps`]): the arguments of a call through an `any`, and what std may give a function it is handed
/// that takes any value. `true`: a value may be anything.
pub(crate) fn may_give<'e>(cx: &Ctx, e: &'e hir::Expr) -> (Vec<&'e hir::Expr>, bool) {
    let E::Call { callee, args } = &e.kind else {
        return (vec![], false);
    };
    let takes_any = |t: hir::TyId| {
        let t = cx.ty.opt_payload(t).unwrap_or(t);
        match cx.ty.kind(t) {
            hir::TyKind::FnPtr { params, .. } => {
                params.first().is_some_and(|p| cx.dynamic(*p).is_some())
            }
            _ => false,
        }
    };
    // An array may be spread (`o.stop(...xs)`): what is given is what it holds.
    let past = |n: usize| {
        let given: Vec<_> = args.get(n..).unwrap_or_default().iter().collect();
        let array = |x: &&hir::Expr| matches!(cx.ty.kind(peel(x).ty), hir::TyKind::Array(_));
        let any = given.iter().any(array);
        (given, any)
    };
    match callee {
        Callee::Intrinsic(Intrinsic::AnyApply) => past(2),
        Callee::Intrinsic(Intrinsic::AnyApplyThis | Intrinsic::AnyCall) => past(3),
        // (`xs.forEach(no)`, `Reflect.apply(o.stop, o, xs)`.) Of what it gives, no argument is the type.
        Callee::Def(d, _) if crate::any_iface_sites::std_def(cx, *d) => {
            let handed = args.iter().any(|a| takes_any(a.ty));
            let applies = (cx.try_fn(*d)).is_some_and(|f| f.name.ends_with("::Reflect.apply"));
            (vec![], handed || applies)
        }
        _ => (vec![], false),
    }
}
