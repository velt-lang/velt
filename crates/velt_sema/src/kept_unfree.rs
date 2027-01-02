//! Which literal made a save of values more than one, and why (`velt dev -v`): the value was changed where the
//! check or a pass may read it (`crate::kept_literals`).

use crate::ctx::Ctx;
use crate::hir::{Callee, Expr, ExprKind as E, Lit, TyKind};
use crate::kept_literals::Body;
use velt_common::Span;

/// A literal of a body: its place, its value, and what it is given to.
type Said = (Span, String, Option<String>);

/// Of the bodies `was` and `now`, which have other values at the same places: the first that isn't among those
/// `free` (by its place in `was`), as it was and is, and what may read it. `None`: more than literals differs.
pub(crate) fn unfree(cx: &Ctx, was: &Body, now: &Body, free: &[Span]) -> Option<String> {
    let (was, now) = (literals(cx, was), literals(cx, now));
    if was.len() != now.len() {
        return None;
    }
    let mut others = (was.iter().zip(&now)).filter(|(a, b)| a.1 != b.1 && !free.contains(&a.0));
    let ((_, old, _), (_, new, given)) = others.next()?;
    let reader = match given {
        Some(to) => format!("it is given to {to}, which the compiler may read"),
        None => "the compiler may read it: a key, an index, a pattern, a type".into(),
    };
    Some(format!("{new} was {old}: {reader}"))
}

fn literals(cx: &Ctx, body: &Body) -> Vec<Said> {
    let mut out: Vec<Said> = vec![];
    let mut given: Vec<(Span, String)> = vec![];
    let mut each = |e: &Expr| match &e.kind {
        E::Call { callee, args } => {
            let to = called(cx, callee, args);
            given.extend(args.iter().map(|a| (value(a).span, to.clone())));
        }
        E::New { def, args, .. } => {
            let class = cx.adt(*def).map_or("a class", |a| a.name.as_str());
            given.extend(
                args.iter()
                    .map(|a| (value(a).span, format!("`new {class}`"))),
            );
        }
        E::Lit(l) => {
            let shown = match l {
                Lit::Int(n) => n.get().to_string(),
                Lit::Float(n) => n.to_string(),
                Lit::Str(s) => format!("{s:?}"),
                _ => return,
            };
            out.push((e.span, shown, None));
        }
        _ => {}
    };
    match body {
        Body::Fn(f) => crate::visit_ref::exprs(&f.body.block, &mut each),
        Body::Init(e) => crate::visit_ref::exprs_in(e, &mut each),
    }
    for (span, _, to) in &mut out {
        *to = (given.iter().find(|(at, _)| at == span)).map(|(_, to)| to.clone());
    }
    out
}

/// The value that `e` gives, without what is made of it on the way.
fn value(e: &Expr) -> &Expr {
    match &e.kind {
        E::WrapSome(x) | E::Upcast(x) | E::ToDyn { expr: x, .. } | E::Cast(x) => value(x),
        E::Unary { expr: x, .. } => value(x),
        _ => e,
    }
}

/// What a call calls, for the user.
fn called(cx: &Ctx, callee: &Callee, args: &[Expr]) -> String {
    let method = |iface, slot: u32| {
        let named = cx
            .iface(iface)
            .and_then(|i| i.methods.get(slot as usize))
            .map(|m| m.name.as_str());
        format!("the method `{}`", named.unwrap_or("?"))
    };
    match callee {
        Callee::Def(d, _) => match cx.try_fn(*d) {
            Some(f) => format!("`{}`", f.name),
            None => "a function".into(),
        },
        Callee::Dyn { slot, .. } => match args.first().map(|a| cx.ty.kind(a.ty)) {
            Some(TyKind::Dyn(d, _)) => method(*d, *slot),
            _ => "a method".into(),
        },
        Callee::ParamMethod { iface, slot, .. } => method(*iface, *slot),
        Callee::Virtual { .. } => "a method of a class".into(),
        Callee::Indirect(_) => "a function value".into(),
        Callee::Intrinsic(i) => format!("what the compiler does itself ({i:?})"),
    }
}
