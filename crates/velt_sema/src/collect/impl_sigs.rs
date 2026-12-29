//! The signature of a method that implements an interface method, compared with that method's
//! (`super::impls` builds the implementations).

use velt_common::Diagnostic;

use super::short_overrides::{may_widen, Takes};
use crate::ctx::Ctx;
use crate::defs::{Bound, IfaceMethod};
use crate::hir::{DefId, TyId};

/// Checks `def` against interface method `m`; returns `m`'s result type in the implementing
/// type's context (`None` after a mismatch of the type parameters). With `shorter`, `def` may
/// take only the first of `m`'s parameters, as TypeScript allows: how many is put there, for
/// the caller to make the entry that drops the rest (`short_overrides`).
pub(super) fn check_method_sig(
    cx: &mut Ctx,
    def: DefId,
    owner_args: &[TyId],
    (m, iname): (&IfaceMethod, &str),
    iface_args: &[TyId],
    covariant: Option<super::covariant::Imp>,
    shorter: Option<&mut Option<Takes>>,
) -> Option<TyId> {
    let (ps, span, is_getter, is_generator, rest) = {
        let f = cx.fn_info(def);
        (
            f.params.iter().map(|p| p.ty).collect::<Vec<_>>(),
            f.name_span,
            f.is_getter,
            f.is_generator,
            f.rest,
        )
    };
    super::unsafe_methods::implements(cx, def, &format!("`{iname}.{}`", m.name));
    // The parameter types it writes hold what the interface's do (`throws::written_params`).
    let own: Vec<velt_common::Span> = cx.fn_info(def).params.iter().map(|p| p.span).collect();
    for (ip, op) in m.params.iter().zip(own) {
        // Unpaired, the signatures differ and the check below refuses the method.
        let _ = cx.link_written_params(ip.span, op);
    }
    let iface_args = own_generics_match(cx, def, owner_args.len(), m, iface_args, iname)?;
    let iface_args = &iface_args[..];
    let ps: Vec<TyId> = ps.into_iter().map(|t| cx.subst(t, owner_args)).collect();
    let want_ps: Vec<TyId> = m
        .params
        .iter()
        .map(|p| cx.subst(p.ty, iface_args))
        .collect();
    let want_ret = cx.subst(m.ret, iface_args);
    let name = &m.name;
    let message = format!("method `{name}` has a different signature than required by `{iname}`");
    // Whether the result converts is known once bodies are checked (`Conv::Later`).
    let mut later = false;
    let ret_ok = if is_generator {
        // A generator's signature keeps its result with `E = never` and a written `E` as its
        // `throws` (collect/generator_sig.rs): compare the result as written.
        super::ret_infer::generator_ret(cx, (def, owner_args), want_ret);
        let declared = cx.fn_info(def).declared_throws;
        if declared.is_none() {
            cx.iface_generators
                .push((def, format!("{iname}.{}", m.name)));
        }
        let e = declared.and_then(|t| t.ty);
        let ret = cx.fn_info(def).ret;
        let ret = cx.with_generator_error(ret, e.unwrap_or(cx.ty.never));
        let r = cx.subst(ret, owner_args);
        // `Generator<T>` for an `Iterator<T>` or `Iterable<T>`: the table entry converts it.
        let same = cx.same_result(r, want_ret);
        let converts = !same
            && covariant
                .is_some_and(|imp| super::covariant::conversion(cx, imp, want_ret).is_some());
        same || converts
    } else if promise_results_unify(cx, (def, owner_args), m, iface_args, want_ret) {
        true
    } else if covariant.is_some_and(|imp| {
        cx.ty.promise_payload(want_ret).is_none()
            && super::covariant::conversion(cx, imp, want_ret).is_some()
    }) {
        // The table entry converts the result (`super::covariant`).
        true
    } else {
        super::ret_infer::impl_ret(cx, (def, owner_args), want_ret, (span, message.clone()))
    };
    // A rest parameter takes the arguments one by one, an array parameter as one array.
    let rest_ok = rest == m.rest;
    let first = match shorter.is_some() {
        true => super::short_overrides::implements_first(cx, (def, &ps), (m, &want_ps)),
        false => None,
    }
    .map(Takes::first);
    let ps_ok = first.is_some() || (cx.same_params(&ps, &want_ps) && rest_ok);
    if let (false, Some(imp)) = (ret_ok, covariant) {
        later = is_getter == m.is_getter && super::covariant::converts_later(cx, imp, want_ret);
    }
    if !ps_ok || !ret_ok {
        let mut d = Diagnostic::error(message, span);
        if !rest_ok {
            let decl = format!("`{iname}.{name}`");
            let (has, lacks) = match m.rest {
                true => (decl.as_str(), "this method"),
                false => ("this method", decl.as_str()),
            };
            d = d.with_note(format!("{has} ends in a rest parameter (`...xs: T[]`) and {lacks} does not: one takes the arguments one by one, the other one array"));
        } else if is_generator && ps_ok {
            let want = cx.display(want_ret);
            let why = match crate::throws::common::common().types {
                true => "",
                false => ": its error type is part of the result type",
            };
            d = d.with_note(format!("declare the generator's result as `{want}`{why}"));
        } else if name == "return" && ps_ok && matches!(iname, "Iterator" | "AsyncIterator") {
            // `return(): void`: an iterator's early exit returns a finished result, as in TS.
            let t = iface_args.first().map_or("T".into(), |t| cx.display(*t));
            let want = match iname {
                "Iterator" => format!("return(): IteratorResult<{t}>"),
                _ => format!("async return(): Promise<IteratorResult<{t}>>"),
            };
            d = d.with_note(format!(
                "`return()` returns a finished result, as in TypeScript: declare it `{want}` and end it with `return {{ done: true }};`"
            ));
        } else if let Some(note) =
            crate::body::defaults::applied_default_note(cx, [(def, &ps, &want_ps); 2])
        {
            d = d.with_note(note);
        } else if let Some(note) = cx.mutable_param_note(&ps, &want_ps) {
            d = d.with_note(note);
        }
        // Whether wider parameters take the interface's is known once bodies are checked.
        let takes = match ps_ok {
            true => first,
            false if shorter.is_none() || is_getter || m.is_getter || m.generics.len() > 0 => None,
            false => may_widen(cx, (def, &ps), (&want_ps, m.rest), &d),
        };
        if !(ret_ok || later) || !(ps_ok || takes.is_some()) {
            cx.error(d);
            return Some(want_ret);
        }
        if !ret_ok {
            cx.unless_converts = Some(d);
        }
        if let Some(out) = shorter {
            *out = takes;
        }
    } else if is_getter != m.is_getter {
        let what = if m.is_getter { "a getter" } else { "a method" };
        cx.err(
            format!("`{name}` must be {what} to implement `{iname}.{name}`"),
            span,
        );
    } else if let Some(out) = shorter {
        *out = first;
    }
    Some(want_ret)
}

/// A generic interface method is implemented by a method with as many own type params and the
/// same bounds on them. Returns `iface_args` extended so the interface method's own params map
/// onto the implementing method's (`None` after reporting a mismatch).
fn own_generics_match(
    cx: &mut Ctx,
    def: DefId,
    n_owner: usize,
    m: &IfaceMethod,
    iface_args: &[TyId],
    iname: &str,
) -> Option<Vec<TyId>> {
    let f = cx.fn_info(def);
    let (span, total) = (f.name_span, f.generics.len());
    let own_bounds: Vec<Vec<Bound>> = f
        .generics
        .bounds
        .get(n_owner..)
        .unwrap_or_default()
        .to_vec();
    let own = m.generics.len();
    let name = &m.name;
    if total.saturating_sub(n_owner) != own {
        cx.err(
            format!(
                "method `{name}` must have {own} type parameter(s) to implement `{iname}.{name}`"
            ),
            span,
        );
        return None;
    }
    let mut args = iface_args.to_vec();
    args.extend((0..own as u32).map(|k| cx.ty.param(n_owner as u32 + k)));
    let want: Vec<Vec<Bound>> = m
        .generics
        .bounds
        .iter()
        .map(|bs| {
            bs.iter()
                .map(|b| Bound {
                    iface: b.iface,
                    args: b.args.iter().map(|t| cx.subst(*t, &args)).collect(),
                })
                .collect()
        })
        .collect();
    if want != own_bounds {
        cx.err(
            format!(
                "the type parameters of `{name}` must have the same bounds as in `{iname}.{name}`"
            ),
            span,
        );
        return None;
    }
    Some(args)
}

/// A method returning a `Promise<T>` implements an interface method returning one: with the
/// interface's error written out (`next(): Promise<IteratorResult<T>, E>` without `async`), or
/// without an error type, when the two reject with what either is given (`throws::promise_sites`).
fn promise_results_unify(
    cx: &mut Ctx,
    (def, owner_args): (DefId, &[TyId]),
    m: &IfaceMethod,
    iface_args: &[TyId],
    want: TyId,
) -> bool {
    let (ret, ret_span) = (cx.fn_info(def).ret, cx.fn_info(def).ret_span);
    let have_site = ret_span.and_then(|s| cx.site_in(s, ret));
    let have = cx.subst(ret, owner_args);
    // The interface method's promise error is its `throws` (`collect::sigs::promise_throws`),
    // in the implementing type's context (`AsyncIterator<T, E>.next()` rejects with its `E`).
    let want = match (cx.ty.promise_payload(want), m.throws.and_then(|t| t.ty)) {
        (Some(v), Some(e)) => {
            let e = cx.subst(e, iface_args);
            cx.ty.promise_rejecting(v, e)
        }
        _ => want,
    };
    // A narrower value converts in the table entry (`Conv::Promise`).
    let have = super::covariant::promise_as(cx, have, want).unwrap_or(have);
    let (have, want) = cx.result_pair(have, want);
    if have == want {
        return true;
    }
    let want_site = cx.written_promise_site(m.span, want);
    cx.unify_promise_results((have, have_site), (want, want_site))
}
