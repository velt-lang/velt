//! The JSON-relevant uses of one expression (`check_json_types`' collection).

use crate::hir::{Callee, DefId, Expr, ExprKind as E, Intrinsic, Pat, PatKind, TyId, TyKind};
use crate::object_copies::Seen;
use rustc_hash::FxHashSet;

use super::{Need, PtrUse, Uses};

/// The qualified name's end of the generated function `JSON.parse<T>` calls.
pub(super) const PARSE_TOP: &str = "::parseJsonTop";

/// The decoding calls, generic calls and closures of one expression, and with `looks` its
/// `console.log` and `===` calls. `parsers`: the generated `parseJsonTop` (a call of it
/// decodes its `T`).
pub(super) fn uses_of(
    tys: &crate::types::Types,
    u: &mut Uses,
    e: &Expr,
    looks: bool,
    parsers: &FxHashSet<DefId>,
    record: Option<DefId>,
) {
    // A type parameter read without a lock: whatever it is instantiated with may hold one.
    let unlocked = match &e.kind {
        E::ToDyn { expr, .. } => Some(expr.as_ref()),
        E::Call {
            callee:
                Callee::Intrinsic(
                    Intrinsic::Print
                    | Intrinsic::PrintErr
                    | Intrinsic::ToString
                    | Intrinsic::ConcatToString
                    | Intrinsic::TemplateToString
                    // A generic value spread into `unknown` arguments (`body::expr::spread_param`).
                    | Intrinsic::SpreadParam,
                ),
            args,
        } => args.first(),
        _ => None,
    };
    if let E::Call {
        callee: Callee::Intrinsic(Intrinsic::Print | Intrinsic::PrintErr),
        args,
    } = &e.kind
    {
        for a in args.iter().skip(1).filter(|a| tys.mentions_param(a.ty)) {
            u.direct.push((a.ty, a.span, Need::NoLock));
        }
    }
    if let Some(a) = unlocked.filter(|a| tys.mentions_param(a.ty)) {
        u.direct.push((a.ty, a.span, Need::NoLock));
    }
    // A type parameter converted to or from `any`, or to text: it can't be a C pointer; one read
    // or written through a pointer must be laid out as C's (#3094).
    let converted = match &e.kind {
        E::ToDyn { expr, .. } => Some((expr.ty, expr.span, PtrUse::ToDyn)),
        E::Call {
            callee:
                Callee::Intrinsic(
                    Intrinsic::ToString | Intrinsic::TemplateToString | Intrinsic::ConcatToString,
                ),
            args,
        } => args.first().map(|a| (a.ty, a.span, PtrUse::ToText)),
        // Only where an instance could put a pointer: the parameter itself or an element of
        // it, which a view reads through `any` (`a as T`, `a as T[]`, `a as Record<string,
        // T>`). Recording an object type (`o as Box<T>`, a literal's view) would substitute,
        // and so make, every instance of it at every call.
        // Not a nothing written as an `any` (`x!` of a `T | undefined`, `param_present.rs`).
        E::Call {
            callee: Callee::Intrinsic(Intrinsic::AnyTo),
            args,
        } if param_element(tys, record, e.ty) && !args.first().is_some_and(nothing) => {
            Some((e.ty, e.span, PtrUse::FromDyn))
        }
        // `ptrRead<S>(p, i)` and `ptrWrite<S>(p, i, s)`: `S` is `p`'s pointee.
        E::Call {
            callee: Callee::Intrinsic(Intrinsic::PtrRead | Intrinsic::PtrWrite),
            args,
        } => match args.first().map(|p| tys.kind(p.ty)) {
            Some(TyKind::Ptr(s)) => Some((*s, e.span, PtrUse::Memory)),
            _ => None,
        },
        // `arrayDataAddress<T>(xs)`: the elements' bytes, for C.
        E::Call {
            callee: Callee::Intrinsic(Intrinsic::ArrayDataAddress | Intrinsic::ArrayReadAddress),
            args,
        } => {
            (args.first().and_then(|xs| tys.array_elem(xs.ty))).map(|t| (t, e.span, PtrUse::Bytes))
        }
        _ => None,
    };
    if let Some((t, span, how)) = converted.filter(|(t, ..)| tys.mentions_param(*t)) {
        u.direct.push((t, span, Need::NoPtr(how)));
    }
    match &e.kind {
        E::Call {
            callee: Callee::Def(d, _),
            ..
        } if parsers.contains(d) => u.direct.push((e.ty, e.span, Need::Json(true))),
        E::Call {
            callee:
                Callee::Intrinsic(
                    i @ (Intrinsic::Print
                    | Intrinsic::PrintErr
                    | Intrinsic::Same
                    | Intrinsic::SameValue
                    | Intrinsic::KeyEq
                    | Intrinsic::IncludesEq),
                ),
            args,
        } if looks => {
            let how = match i {
                // `IncludesEq`: `includes`; `KeyEq`: `Map` keys, which `Hash` shows too.
                Intrinsic::Same
                | Intrinsic::SameValue
                | Intrinsic::KeyEq
                | Intrinsic::IncludesEq => Seen::Identity,
                _ => Seen::Printed,
            };
            for a in args {
                u.direct.push((a.ty, a.span, Need::Seen(how)));
            }
        }
        E::Call {
            callee: Callee::Def(d, targs),
            ..
        } if !targs.is_empty() => u.calls.push((*d, targs.clone(), e.span)),
        // A generic function used as a value (`const f: (s: string) => T = decode`) needs what
        // its calls would need at those type arguments.
        E::FnRef(d, targs) if !targs.is_empty() => u.calls.push((*d, targs.clone(), e.span)),
        E::Closure(c) => u.closures.push(*c),
        _ => {}
    }
}

/// The value converted to `any` in `e` that is only asked what it holds, which reads nothing in it:
/// a test for a promise or a class (`r instanceof Promise` of an `r: R`), and the promise an `R` is
/// found to hold taken out of it (`body::expr::param_promise`). Lowering answers from the type for
/// an `R` that can hold none, so a value with a lock, or a C pointer, is never boxed there.
pub(super) fn asked<'e>(tys: &crate::types::Types, e: &'e Expr) -> Option<&'e Expr> {
    let boxed = match &e.kind {
        E::Call {
            callee: Callee::Intrinsic(i @ (Intrinsic::AnyIsPromise | Intrinsic::AnyTo)),
            args,
        } => {
            let boxed = args.first()?;
            let E::ToDyn { expr, .. } = &boxed.kind else {
                return None;
            };
            let promise = || tys.promise_payload(e.ty) == Some(expr.ty);
            (matches!(i, Intrinsic::AnyIsPromise) || promise()).then_some(boxed)?
        }
        // `r instanceof C`: a match for the class alone, whose arms are its answers.
        E::Match { scrutinee, arms }
            if arms.iter().all(|a| {
                let answer = matches!(a.body.kind, E::Lit(crate::hir::Lit::Bool(_)));
                a.guard.is_none() && answer && asks_class(&a.pat)
            }) =>
        {
            scrutinee
        }
        _ => return None,
    };
    matches!(boxed.kind, E::ToDyn { .. }).then_some(boxed)
}

/// Does `p` look at nothing but the class of the value matched?
fn asks_class(p: &Pat) -> bool {
    match &p.kind {
        PatKind::InstanceOf(_) | PatKind::Wildcard => true,
        PatKind::Or(alts) => alts.iter().all(asks_class),
        _ => false,
    }
}

/// Is `e` the literal `null` or `undefined` as an `any`?
fn nothing(e: &Expr) -> bool {
    matches!(&e.kind, E::ToDyn { expr, .. } if matches!(expr.kind, E::Lit(crate::hir::Lit::Null)))
}

/// Is `t` a type parameter, or an array, tuple or option with one as an element, or a `Record`
/// (`record`) with one as its value type, at any depth?
fn param_element(tys: &crate::types::Types, record: Option<DefId>, t: TyId) -> bool {
    match tys.kind(t) {
        TyKind::Param(_) => true,
        TyKind::Array(e) | TyKind::Option(e, _) => param_element(tys, record, *e),
        TyKind::Tuple(es) => es.iter().any(|&e| param_element(tys, record, e)),
        TyKind::Adt(d, args) if Some(*d) == record => {
            args.get(1).is_some_and(|&v| param_element(tys, record, v))
        }
        _ => false,
    }
}
