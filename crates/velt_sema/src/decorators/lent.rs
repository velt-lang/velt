//! `@lent("replacer")` on std's functions (std/lang/intrinsics/decorators.velt, the hook
//! `decorator_lent`; #3943): the function-valued parameters lent to the function, which it calls
//! only with values it makes itself (never with its other arguments or what they hold) and never
//! keeps.
//!
//! Two rules of ownership inference assume the worst of a function value passed with other
//! arguments. The callback rule (`ownership::patch`) lends the other arguments mutably, since the
//! callee might hand them to the function value, which might change them; and while a program
//! keeps borrowed function values (`ownership::kept_fns`), a closure passed to a callee with
//! fixed modes (a generated function) escapes, so it owns what it captures. `JSON.stringify`'s
//! walk gives its replacer only views read back from the value's text and keeps it nowhere: with
//! the rules, every walk took the value mutably and a replacer arrow had to own the variable it
//! captured, so one that only reads the value being written was refused. [`apply`] records the
//! listed parameters in `FnInfo::lent_fn_params`, which both rules read at the calls of the
//! function (and of a generated function's instances, `generated::bind`).

use velt_common::{std_hook, Diagnostic};
use velt_syntax::ast;

use crate::ctx::Ctx;
use crate::defs::{DefInfo, FnKind, FnSource};
use crate::hir::{DefId, TyKind};

/// The `declare decorator function lent`, when its module is loaded.
fn role(cx: &Ctx) -> Option<DefId> {
    match cx.std_def(std_hook!(decorator_lent)) {
        Some(crate::ctx::Item::Def(d)) => Some(d),
        _ => None,
    }
}

/// Run after signatures, for the definitions from `from`: each function decorated
/// `@lent` is checked to be a free function of std, and the function-valued
/// parameters it lists are recorded. A definition without decorators costs one look.
pub(crate) fn apply(cx: &mut Ctx, from: u32) {
    let mut want: Option<Option<DefId>> = None;
    for i in from as usize..cx.info.len() {
        let DefInfo::Fn(f) = &cx.info[i] else {
            continue;
        };
        let Some(FnSource::Decl(decl)) = f.source.get() else {
            continue;
        };
        if decl.sig.decorators.is_empty() {
            continue;
        }
        let m = f.module;
        let want = *want.get_or_insert_with(|| role(cx));
        let Some(want) = want else { return };
        let uses: Vec<&ast::Decorator> = (decl.sig.decorators.iter())
            .filter(|dec| super::known::written_def(cx, m, dec) == Some(want))
            .collect();
        let Some(first) = uses.first() else {
            continue;
        };
        if !cx.scopes[m].is_std || f.kind != FnKind::Free || f.this.is_some() {
            cx.error(
                Diagnostic::error("`@lent` is only for std's functions", first.span)
                    .with_note("it says which function values a function calls only with values it makes, and never keeps"),
            );
            continue;
        }
        let names: Vec<(String, velt_common::Span)> = (uses.iter())
            .flat_map(|dec| match &dec.expr.kind {
                ast::ExprKind::Call { args, .. } => args.iter().collect::<Vec<_>>(),
                _ => vec![],
            })
            .filter_map(|a| match &a.kind {
                ast::ExprKind::Lit(ast::Lit::Str(s)) => Some((s.clone(), a.span)),
                _ => None,
            })
            .collect();
        let params: Vec<(String, crate::hir::TyId)> =
            f.params.iter().map(|p| (p.name.clone(), p.ty)).collect();
        let mut bits = 0u64;
        for (name, at) in names {
            match params.iter().position(|(p, _)| *p == name) {
                Some(k) if k < 64 && matches!(cx.ty.kind(params[k].1), TyKind::FnPtr { .. }) => {
                    bits |= 1 << k;
                }
                Some(_) => cx.error(Diagnostic::error(
                    format!("`@lent`: the parameter `{name}` is not a function value"),
                    at,
                )),
                None => cx.error(Diagnostic::error(
                    format!("`@lent`: the function has no parameter `{name}`"),
                    at,
                )),
            }
        }
        if let DefInfo::Fn(f) = &mut cx.info[i] {
            f.lent_fn_params |= bits;
        }
    }
}
