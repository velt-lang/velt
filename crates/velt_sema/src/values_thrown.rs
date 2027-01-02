//! The values that are no `Error` and that a program throws, or gives std to throw: each travels in a
//! `ThrownValue` (std/lang/hooks/thrown.velt, `throws::common`). Their types say what a caught error
//! may hold (`names_errors.rs`), and a program without any has nothing of that class: it reads what
//! it holds through `any`, about 200 KB of std's code (#7066). `thrownError` makes one only in a
//! program this finds one for; it is right to say yes too often, never no.

use crate::any_iface_sites::std_def;
use crate::ctx::Ctx;
use crate::defs::FieldInfo;
use crate::hir::{self, Callee, DefId, TyId};
use crate::names_errors::{each_expr, exprs_of};

/// The class of the error that carries a thrown value, and its field (std/lang/hooks/thrown.velt).
const CARRIER: &str = "ThrownValue";
const CARRIED: &str = "value";
/// The error that carries two (std/lang/suppressed_error), and its fields.
const PAIR: &str = "SuppressedError";
const PAIRED: &[&str] = &["error", "suppressed"];
/// The names of std's parameters for an error.
const REASONS: &[&str] = &["e", "err", "error", "reason", "suppressed"];
/// Its methods that take one.
pub(crate) const REJECTS: &[&str] = &["abort", "cancel", "error", "reject", "throw"];

/// Is `f` the field of a `ThrownValue` with what was thrown, or one of a `SuppressedError`'s?
pub(crate) fn carried(cx: &Ctx, f: &FieldInfo) -> bool {
    let of = match f.name.as_str() {
        CARRIED => CARRIER,
        n if PAIRED.contains(&n) => PAIR,
        _ => return false,
    };
    (cx.adt_defs().iter()).any(|&d| {
        let class = |a: &crate::defs::AdtInfo| {
            a.name == of && a.fields.iter().any(|own| own.span == f.span)
        };
        cx.adt(d).is_some_and(class) && cx.declared_in_std(d)
    })
}

/// May the program's code throw a value that is no `Error`, or give std one to throw?
pub(crate) fn carries_values(cx: &Ctx) -> bool {
    values_thrown(cx).is_none_or(|ts| !ts.is_empty())
}

/// The types of the values that are no `Error` and that the program's code throws, or gives std to
/// throw; `None` where one may be anything. Asked first while every body is in its definition: a check
/// may take the one it looks at out.
pub(crate) fn values_thrown<'c>(cx: &'c Ctx) -> Option<&'c Vec<TyId>> {
    // A unit is made without knowing the program.
    if cx.makes_unit() {
        return None;
    }
    (cx.values_thrown.get_or_init(|| find_thrown(cx))).as_ref()
}

fn find_thrown(cx: &Ctx) -> Option<Vec<TyId>> {
    let wrap = crate::throws::common::thrown_error(cx)?;
    let mut kept = false;
    for d in cx.defs_past_std_unit(crate::units::asked::Question::Pass) {
        kept |= !std_def(cx, d) && crate::rejecters::keeps(cx, d);
    }
    let mut out = Some(vec![]);
    each_expr(cx, &mut |f, e| {
        given(cx, f, e, wrap, &mut out);
        if kept {
            given_unnamed(cx, f, e, &mut out);
        }
    });
    out
}

/// What the code of definition `d` adds to [`values_thrown`], for a reload, which asks the edited ones alone: the
/// types it throws or gives std to throw, those it gives a function that may be a rejecter, and whether it keeps
/// one. Each `None` where one may be anything.
pub(crate) fn thrown_by(cx: &Ctx, d: DefId) -> Option<([Option<Vec<TyId>>; 2], bool)> {
    if std_def(cx, d) {
        return None;
    }
    let wrap = crate::throws::common::thrown_error(cx)?;
    let mut out = [Some(vec![]), Some(vec![])];
    exprs_of(cx, d, &mut |f, e| {
        given(cx, f, e, wrap, &mut out[0]);
        given_unnamed(cx, f, e, &mut out[1]);
    });
    for of in out.iter_mut().flatten() {
        of.sort_unstable_by_key(|t| t.0);
    }
    Some((out, crate::rejecters::keeps(cx, d)))
}

/// May the code of definition `d` give such a value to a function that may be a rejecter the program
/// keeps (`crate::rejecters`)?
pub(crate) fn may_reject_with_value(cx: &Ctx, d: DefId) -> bool {
    let mut out = Some(vec![]);
    exprs_of(cx, d, &mut |f, e| given_unnamed(cx, f, e, &mut out));
    out.is_none_or(|ts| !ts.is_empty())
}

/// [`given`], for the calls of a function nothing says is a rejecter.
fn given_unnamed(cx: &Ctx, f: Option<&hir::FnDef>, e: &hir::Expr, out: &mut Option<Vec<TyId>>) {
    let (given, any) = crate::rejecters::may_give(cx, e);
    if any {
        *out = None;
    }
    for x in given {
        count(cx, f, x, out);
    }
}

/// May the code of definition `d`, the program's own, throw such a value? Asked of each definition the
/// walk over live code meets: with it the class `ThrownValue` is live (`lazy_std::live_std_uses`).
pub(crate) fn throws_value(cx: &Ctx, d: DefId) -> bool {
    let Some(wrap) = crate::throws::common::thrown_error(cx) else {
        return false;
    };
    let mut out = Some(vec![]);
    exprs_of(cx, d, &mut |f, e| given(cx, f, e, wrap, &mut out));
    out.is_none_or(|ts| !ts.is_empty())
}

/// Adds to `out` the types of the values that are no `Error` and that `e`, in function `f`, throws or
/// gives std to throw; `None` where one may be anything.
fn given(
    cx: &Ctx,
    f: Option<&hir::FnDef>,
    e: &hir::Expr,
    wrap: DefId,
    out: &mut Option<Vec<TyId>>,
) {
    if gives_any_rejecter(cx, e) {
        *out = None;
    }
    for x in reasons_given(cx, e, wrap) {
        count(cx, f, x, out);
    }
}

/// Adds the type of `x`, given in function `f` to be thrown, to `out` if it is no `Error`.
fn count(cx: &Ctx, f: Option<&hir::FnDef>, x: &hir::Expr, out: &mut Option<Vec<TyId>>) {
    let x = crate::weak_threads::peel(x);
    // What a `catch` took is counted where it was thrown.
    // And of one that an error was reported for (`throw new Lost();`) nothing is known, nor needed.
    if was_caught(cx, f, x) || is_error(cx, x) || cx.ty.has_error(x.ty) {
        return;
    }
    let anything = cx.dynamic(x.ty).is_some() || cx.has_type_params(x.ty);
    match out {
        _ if anything => *out = None,
        Some(ts) if !ts.contains(&x.ty) => ts.push(x.ty),
        _ => {}
    }
}

/// Is `x`, in function `f`, what a `catch` took?
pub(crate) fn was_caught(cx: &Ctx, f: Option<&hir::FnDef>, x: &hir::Expr) -> bool {
    let x = crate::weak_threads::peel(x);
    match &x.kind {
        hir::ExprKind::Local(l, _) => f.is_some_and(|f| {
            let once = !f.body.locals[l.0 as usize].mutable;
            once && holds(&f.body.block, *l, &|x| takes_out(cx, x))
        }),
        _ => takes_out(cx, x),
    }
}

/// Is `x` what std's `thrownInside` takes out of a caught error?
fn takes_out(cx: &Ctx, x: &hir::Expr) -> bool {
    let inside = crate::throws::common::thrown_inside(cx);
    matches!(&crate::weak_threads::peel(x).kind, hir::ExprKind::Call { callee: Callee::Def(d, _), .. }
        if inside == Some(*d))
}

/// Does the call `e` give a function of the program's a type argument `any` for the parameter of a
/// function it takes (`run<any>(reject, 5)`)? Its body calls that with a value of a type parameter,
/// which says nothing.
fn gives_any_rejecter(cx: &Ctx, e: &hir::Expr) -> bool {
    let hir::ExprKind::Call {
        callee: Callee::Def(d, targs),
        ..
    } = &e.kind
    else {
        return false;
    };
    let dynamic = |t: &TyId| match cx.ty.kind(*t) {
        hir::TyKind::Param(i) => (targs.get(*i as usize)).is_some_and(|&t| cx.dynamic(t).is_some()),
        _ => false,
    };
    targs.iter().any(|&t| cx.dynamic(t).is_some())
        && !std_def(cx, *d)
        && cx.try_fn(*d).is_some_and(|f| {
            f.params.iter().any(|p| match cx.ty.kind(p.ty) {
                hir::TyKind::FnPtr { params, ret, .. } => {
                    params.len() == 1 && *ret == cx.ty.unit && params.iter().any(dynamic)
                }
                _ => false,
            })
        })
}

/// Is local `l` declared in `b` with a value that `with` says yes to?
fn holds(b: &hir::Block, l: hir::LocalId, with: &dyn Fn(&hir::Expr) -> bool) -> bool {
    struct Find<'a>(hir::LocalId, &'a dyn Fn(&hir::Expr) -> bool, bool);
    impl crate::visit_ref::Visit for Find<'_> {
        fn stmt(&mut self, s: &hir::Stmt) {
            if let hir::StmtKind::Let {
                local,
                init: Some(x),
            } = &s.kind
            {
                self.2 |= *local == self.0 && (self.1)(x);
            }
        }
    }
    let mut find = Find(l, with, false);
    crate::visit_ref::block(b, &mut find);
    find.2
}

/// What `e` throws through `wrap` (`thrownError`), or gives std that may throw it:
/// - an argument for a parameter of a dynamic type that says it is an error ([`REASONS`]):
///   `Promise.reject(x)`, `g.throw(x)`, `controller.abort(x)`, a stream's `error(x)` and `cancel(x)`;
/// - the arguments of a call through an `any` by such a method's name ([`REJECTS`]), or by none that is
///   known, and of an interface's method of such a name;
/// - the argument of a function value that takes one value of a dynamic type and returns nothing
///   (`reject` of a `new Promise`), or of an `any` called with one.
fn reasons_given<'e>(
    cx: &Ctx,
    e: &'e hir::Expr,
    wrap: DefId,
) -> impl Iterator<Item = &'e hir::Expr> {
    let (callee, args) = match &e.kind {
        hir::ExprKind::Call { callee, args } => (Some(callee), args.as_slice()),
        hir::ExprKind::New { args, .. } => (None, args.as_slice()),
        hir::ExprKind::Assign { place, value } => match &place.kind {
            hir::ExprKind::Field { base, index, .. } if pair_field(cx, base.ty, *index) => {
                (None, std::slice::from_ref(&**value))
            }
            _ => (None, &[][..]),
        },
        _ => (None, &[][..]),
    };
    let of = |d: DefId| {
        let f = cx.try_fn(d).filter(|_| std_def(cx, d))?;
        // The receiver comes first, and is no parameter.
        let skip = args.len().saturating_sub(f.params.len());
        let named = f.params.iter().enumerate().filter(|(_, p)| {
            let ty = cx.ty.opt_payload(p.ty).unwrap_or(p.ty);
            REASONS.contains(&p.name.as_str()) && cx.dynamic(ty).is_some()
        });
        Some(named.map(|(i, _)| i + skip).collect())
    };
    let made = |d: DefId| cx.adt(d).and_then(|a| a.ctor).and_then(of);
    let at: Vec<usize> = match callee {
        None => match &e.kind {
            hir::ExprKind::New { def, .. } => made(*def).unwrap_or_default(),
            _ => (0..args.len()).collect(),
        },
        Some(Callee::Def(d, _)) if *d == wrap => vec![0],
        Some(Callee::Def(d, _)) => of(*d).unwrap_or_default(),
        Some(Callee::Virtual { slot }) => {
            let class = args.first().and_then(|a| cx.class_of(a.ty));
            let table = class.and_then(|(c, _)| cx.vtable_of(c));
            let method = table.and_then(|t| t.get(*slot as usize).copied());
            method.and_then(of).unwrap_or_default()
        }
        // An interface's method that std may implement.
        Some(Callee::Dyn { slot, .. } | Callee::ParamMethod { slot, .. }) => {
            let iface = match (callee, args.first().map(|a| cx.ty.kind(a.ty))) {
                (Some(Callee::ParamMethod { iface, .. }), _) => Some(*iface),
                (_, Some(hir::TyKind::Dyn(d, _))) => Some(*d),
                _ => None,
            };
            let methods = iface.and_then(|d| cx.iface(d)).map(|i| &i.methods);
            let name = methods
                .and_then(|m| m.get(*slot as usize))
                .map(|m| m.name.as_str());
            let takes = |&i: &usize| {
                name.is_some_and(|n| REJECTS.contains(&n)) && cx.dynamic(args[i].ty).is_some()
            };
            (1..args.len()).filter(takes).collect()
        }
        Some(Callee::Indirect(_)) if e.ty == cx.ty.unit && args.len() == 1 => {
            vec![0; usize::from(cx.dynamic(args[0].ty).is_some())]
        }
        Some(Callee::Intrinsic(hir::Intrinsic::GeneratorThrow)) => vec![args.len() - 1],
        Some(Callee::Intrinsic(hir::Intrinsic::AnySet)) => {
            let key = args.get(1).map(|k| &k.kind);
            let known = matches!(key, Some(hir::ExprKind::Lit(hir::Lit::Str(s))) if PAIRED.contains(&s.as_str()));
            (2..args.len()).filter(|_| known).collect()
        }
        Some(Callee::Intrinsic(hir::Intrinsic::AnyCall)) => {
            let known = args.get(1).and_then(|k| match &k.kind {
                hir::ExprKind::Lit(hir::Lit::Str(s)) => Some(REJECTS.contains(&s.as_str())),
                _ => None,
            });
            (3..args.len()).filter(|_| known != Some(false)).collect()
        }
        _ => vec![],
    };
    at.into_iter().filter_map(move |i| args.get(i))
}

/// Is field `index` of a `t` one of a `SuppressedError`'s?
fn pair_field(cx: &Ctx, t: TyId, index: u32) -> bool {
    let class = cx.class_of(t).and_then(|(d, _)| cx.adt(d));
    class
        .and_then(|a| a.fields.get(index as usize))
        .is_some_and(|f| f.name != CARRIED && carried(cx, f))
}

/// Is `x`, before it became a value of a dynamic type, an `Error`?
fn is_error(cx: &Ctx, x: &hir::Expr) -> bool {
    let x = crate::weak_threads::peel(x);
    let error = cx.prelude_adt("Error");
    let class = cx.class_of(x.ty).map(|(d, _)| d);
    class.is_some_and(|d| error.is_some_and(|e| cx.class_extends(d, e)))
}
