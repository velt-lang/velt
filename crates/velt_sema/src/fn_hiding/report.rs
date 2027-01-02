//! What the pass reports of a widening.

use velt_common::{Diagnostic, Span};

use crate::ctx::Ctx;
use crate::hir::{DefId, TyId, TyKind};

/// Function type `t` as the message shows it: an error set checking hasn't settled (a
/// callback's expected type, filled in from the call) is left out, as a type written without
/// `throws` shows.
fn shown(cx: &mut Ctx, t: TyId) -> String {
    let error = cx.ty.error;
    let never = cx.ty.never;
    let plain = match cx.ty.kind(t).clone() {
        TyKind::FnPtr {
            params,
            ret,
            throws,
            rest,
        } if throws == error => cx.ty.intern(TyKind::FnPtr {
            params,
            ret,
            throws: never,
            rest,
        }),
        _ => t,
    };
    cx.display(plain)
}

/// The names of the type parameters of body `d`, as its checking shows them.
fn param_names(cx: &Ctx, d: Option<DefId>) -> Vec<String> {
    match d.and_then(|d| cx.info.get(d.0 as usize)) {
        Some(crate::defs::DefInfo::Fn(f)) => f.generics.names.clone(),
        _ => vec![],
    }
}

/// Report widening `from` → `to` at `span` in body `within` of a type `hidden` a function is
/// hidden into at `at` in body `hid_in`; type parameters are shown by the names their bodies
/// give them. `mild`: a method read as a value, a warning (`Event::Hide`).
pub(super) fn report(
    cx: &mut Ctx,
    (from, to, span, within): (TyId, TyId, Span, Option<DefId>),
    (hidden, at, hid_in): (TyId, Span, Option<DefId>),
    mild: bool,
) {
    // A callback's result checking hasn't settled (`map`'s `U`) is the function's own.
    let to = match (cx.ty.kind(to).clone(), cx.ty.kind(from)) {
        (
            TyKind::FnPtr {
                params,
                ret,
                throws,
                rest,
            },
            TyKind::FnPtr { ret: own, .. },
        ) if ret == cx.ty.error => {
            let ret = *own;
            cx.ty.intern(TyKind::FnPtr {
                params,
                ret,
                throws,
                rest,
            })
        }
        _ => to,
    };
    let names = param_names(cx, within);
    let saved = std::mem::replace(&mut cx.display_params, names);
    let (f, t) = (shown(cx, from), shown(cx, to));
    cx.display_params = param_names(cx, hid_in);
    let h = shown(cx, hidden);
    cx.display_params = saved;
    if mild {
        let msg = format!(
            "a method with a default that is no literal, read as a `{f}`, doesn't get the arguments a `{t}` call adds: its default is used in their place"
        );
        let d = Diagnostic::warning(msg, span)
            .with_label(at, "the method is read as a value here")
            .with_note(format!(
                "JavaScript passes every argument on: give the method itself where the `{t}` is expected (`xs.map(o.m)`), or an arrow that calls it with the arguments it is to get"
            ));
        cx.error(d);
        return;
    }
    let d = Diagnostic::error(
        format!(
            "a `{f}` converts to `{t}` by passing it only the first arguments, and this program makes a `{f}` from a function taking parameters `{f}` doesn't list"
        ),
        span,
    )
    .with_label(
        at,
        format!("a function taking more parameters becomes a `{h}` here"),
    )
    .with_note(format!(
        "TypeScript allows both and Node passes a call's arguments on to the function itself; Velt calls a `{f}` with the arguments its type lists, so the function made one here would not get the ones a `{t}` call adds"
    ))
    .with_note(format!(
        "declare the parameters the function reads in `{f}` (optional ones as `x?: T`), or convert the function itself to `{t}`"
    ));
    cx.error(d);
}
