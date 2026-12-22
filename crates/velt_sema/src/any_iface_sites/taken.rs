//! What a value held as `any` converts an `any` to when it is used through it (#5360): a call
//! converts each argument to the function's or method's parameter type, a write to the field's or
//! the setter's. velt_vir makes these conversions in the `any` tables, where no `Intrinsic::AnyTo`
//! says so.

use rustc_hash::FxHashSet;

use super::key_sources::{fields, methods, parts, signature};
use crate::ctx::Ctx;
use crate::hir::{TyId, TyKind};

/// As many types as are looked at for one definition's values: past them the rest is left out.
const MAX_TYPES: usize = 4096;

/// The types the values of the types `held`, and what is read from them, convert an `any` to:
/// each parameter of a function or method, and each field and setter whose name is `written`
/// through `any` (`None`: any name may be).
pub(crate) fn targets(cx: &mut Ctx, held: &[TyId], written: &[Option<String>]) -> Vec<TyId> {
    let is_written = |name: &str| (written.iter()).any(|k| k.as_deref().is_none_or(|k| k == name));
    let mut out = vec![];
    let mut seen: FxHashSet<TyId> = FxHashSet::default();
    let mut todo = held.to_vec();
    while let Some(t) = todo.pop() {
        if !seen.insert(t) {
            continue;
        }
        if seen.len() > MAX_TYPES {
            break;
        }
        todo.extend(parts(cx, t));
        match cx.ty.kind(t).clone() {
            TyKind::FnPtr { params, .. } => out.extend(params),
            TyKind::Adt(d, args) if !super::std_def(cx, d) => {
                let Some(a) = cx.adt(d) else { continue };
                let mut own: Vec<TyId> = (fields(cx, d).into_iter())
                    .filter(|(name, _)| is_written(name))
                    .map(|(_, t)| t)
                    .collect();
                for (name, m) in methods(cx, a) {
                    if name.strip_prefix("set ").is_none_or(is_written) {
                        own.extend(signature(cx, m).0);
                    }
                }
                for p in own {
                    out.push(match args.is_empty() {
                        true => p,
                        false => cx.subst(p, &args),
                    });
                }
            }
            _ => {}
        }
    }
    out
}
