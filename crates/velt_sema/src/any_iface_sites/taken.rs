//! What a value held as `any` converts an `any` to when it is used through it (#5360): a call
//! converts each argument to the function's or method's parameter type, a write to the field's or
//! the setter's. velt_vir makes these conversions in the `any` tables, where no `Intrinsic::AnyTo`
//! says so.

use super::key_sources::{fields, methods, signature, Reached};
use crate::ctx::Ctx;
use crate::hir::{TyId, TyKind};

/// The types an `any` is converted to.
#[derive(Default)]
pub(crate) struct Targets {
    pub(crate) types: Vec<TyId>,
    /// Any type may be one: more values than are looked at are held.
    pub(crate) any: bool,
}

impl Targets {
    pub(crate) fn is_none(&self) -> bool {
        self.types.is_empty() && !self.any
    }
}

/// The types the values of the types `held`, and what is read from them, convert an `any` to:
/// each parameter of a function or method, the elements of an array, what a map, a set or a record
/// holds, and each field and setter whose name is `written` through `any` (`None`: any name may
/// be).
pub(crate) fn targets(cx: &mut Ctx, held: &[TyId], written: &[Option<String>]) -> Targets {
    let is_written = |name: &str| (written.iter()).any(|k| k.as_deref().is_none_or(|k| k == name));
    let mut out = vec![];
    let mut reached = Reached::new(held.iter().copied());
    while let Some(t) = reached.next(cx, |_, _| false) {
        match cx.ty.kind(t).clone() {
            TyKind::FnPtr { params, .. } => out.extend(params),
            // `a.push(v)`, `a[0] = v`.
            TyKind::Array(e) => out.push(e),
            // A map's `set(k, v)`, a set's `add(v)`, a key of a record written.
            TyKind::Adt(d, args) if super::std_def(cx, d) => out.extend(args),
            TyKind::Adt(d, args) => {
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
    Targets {
        types: out,
        any: reached.cut,
    }
}
