//! An override whose result is narrower than the one of the method it overrides (#5885), as
//! TypeScript allows: `get(): Dog` for `get(): Animal`, `find(): string` for
//! `find(): string | null`. What converts is what converts for an implementing method
//! (`super::covariant`).
//!
//! As a shorter override (`super::short_overrides`), it gets a vtable slot of its own, which
//! calls through its class or a subclass use, and the inherited slot gets a method of the class
//! that calls the new slot and converts the result.

use velt_common::Diagnostic;

use super::covariant::{conversion, converts_later, entry, Conv, Imp, Pending};
use super::lookup::Found;
use super::shapes::self_type;
use super::short_overrides::{forwarding, Takes};
use crate::body::expr::converted_results::ConvertedResult;
use crate::ctx::Ctx;
use crate::hir::{DefId, TyId, TyKind};

/// How the result of an override converts to the overridden method's.
pub(super) struct Narrower {
    conv: Conv,
    /// The override's own result.
    ret: TyId,
    /// Which of the overridden method's parameters it takes.
    takes: Takes,
    /// The error when the result turns out not to convert (`Conv::Later`).
    unless: Option<Diagnostic>,
}

impl Narrower {
    pub(super) fn taking(self, takes: Takes) -> Self {
        Self { takes, ..self }
    }
}

/// Does method `m` of class `d` give a narrower result than `want`, that of the method `base`
/// it overrides (in `d`'s terms)? Not for methods with type parameters of their own and those
/// returning `this`, nor while either result is still inferred.
pub(super) fn narrower(
    cx: &mut Ctx,
    of: (DefId, DefId),
    base: DefId,
    want: TyId,
) -> Option<Narrower> {
    result(cx, of, base, want, None)
}

/// The same for a result that none of the plain conversions fits: whether it converts, as a
/// call's result would, is found when bodies are checked, and `d` is the error if not.
pub(super) fn later(
    cx: &mut Ctx,
    of: (DefId, DefId),
    base: DefId,
    want: TyId,
    d: &Diagnostic,
) -> Option<Narrower> {
    result(cx, of, base, want, Some(d))
}

fn result(
    cx: &mut Ctx,
    (d, m): (DefId, DefId),
    base: DefId,
    want: TyId,
    unless: Option<&Diagnostic>,
) -> Option<Narrower> {
    let this = cx.fn_info(m).returns_this() || cx.fn_info(base).returns_this();
    let accessors = cx.fn_info(m).is_getter == cx.fn_info(base).is_getter;
    if this
        || !accessors
        || own_generics(cx, m)
        || own_generics(cx, base)
        || super::ret_infer::is_pending(cx, base)
    {
        return None;
    }
    let n = cx.adt(d)?.generics.len();
    let self_ty = self_type(cx, d, n);
    let TyKind::Adt(_, owner_args) = cx.ty.kind(self_ty).clone() else {
        return None;
    };
    let ret = cx.fn_info(m).ret;
    let imp = Imp {
        def: m,
        owner_args: &owner_args,
        self_ty,
    };
    let (conv, unless) = match unless {
        None => (conversion(cx, imp, want)?, None),
        Some(d) if converts_later(cx, imp, want) => (Conv::Later(want), Some(d.clone())),
        Some(_) => return None,
    };
    Some(Narrower {
        conv,
        ret,
        takes: Takes::first(0),
        unless,
    })
}

/// Has method `def` type parameters of its own (after its class's)?
fn own_generics(cx: &Ctx, def: DefId) -> bool {
    let f = cx.fn_info(def);
    let owner = (f.owner.and_then(|o| cx.adt(o))).map_or(0, |a| a.generics.len());
    f.generics.len() != owner
}

/// What class `d` puts into the inherited slot of the method `base` that its method `m`
/// overrides with a narrower result, `m` having slot `slot`.
pub(super) fn adapter(
    cx: &mut Ctx,
    d: DefId,
    m: DefId,
    base: &Found,
    (slot, n): (u32, Narrower),
    pending: &mut Vec<Pending>,
) -> DefId {
    let call = forwarding(cx, d, m, base, (slot, n.takes), n.ret);
    let info = cx.fn_info(base.def());
    let name = info.name.rsplit('.').next().unwrap_or("").to_string();
    let of = (info.owner.and_then(|o| cx.adt(o))).map_or(String::new(), |a| a.name.clone());
    if cx.fn_info(m).is_generator {
        // Creating a generator throws nothing, and the overridden method's result says that
        // its values throw nothing either (`throws/checks.rs`).
        cx.fn_info_mut(call).throw_srcs = vec![];
        cx.iface_generators.push((m, format!("{of}.{name}")));
    }
    let count = cx.adt(d).map_or(0, |a| a.generics.len());
    let self_ty = self_type(cx, d, count);
    let owner_args = match cx.ty.kind(self_ty) {
        TyKind::Adt(_, args) => args.clone(),
        _ => vec![],
    };
    let imp = Imp {
        def: call,
        owner_args: &owner_args,
        self_ty,
    };
    let e = entry(cx, (d, imp), (&of, &name), call, n.conv, pending);
    if let Some(unless) = n.unless {
        let r = ConvertedResult {
            entry: e,
            method: m,
            site: cx.fn_info(base.def()).ret_span,
            unless,
        };
        cx.converted_results.push(r);
    }
    e
}
