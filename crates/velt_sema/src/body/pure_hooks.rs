//! The purity of a prebuilt hook (velt_common `std_hooks/prebuilt.rs`) as a module constant's
//! initializer may call it. A `hookCall` of one reaches it in one of three forms: its entry, a
//! declared function with no body, where the build links the hook's object
//! (`lazy_std::hook_stubs::declared`); its stub, a function with no body either, while its module
//! is not loaded (`lazy_std::hook_stubs::stub`); or its definition, once the module is. Walked
//! as they are, the three disagreed: the entry called an external function, the stub had no body
//! to find an effect in, the definition works on raw memory. So `const pad = "7".padStart(3, "0")`
//! was module state in one build and a value evaluated at each use in another: a program whose
//! `with` callback reads it compiled only without the objects, and `velt dev` restarted the
//! program at the reload that took the hook library (the module state gained a slot).
//!
//! So a prebuilt hook is pure in every form exactly when the table marks it pure
//! (`prebuilt::pure`), and an unmarked one is not, in any form.

use std::sync::OnceLock;

use rustc_hash::FxHashSet;
use velt_common::std_hooks::{prebuilt, HOOKS};

use crate::ctx::{Ctx, Item};
use crate::defs::FnKind;
use crate::hir::DefId;

/// The purity of prebuilt hook `f` (its entry, stub or definition) as the table marks it, which
/// `pure_init::decide` takes for any call of it; `None` where
/// `f` is none of these.
pub(crate) fn of_hook(cx: &Ctx, f: DefId) -> Option<bool> {
    let info = cx.fn_info(f);
    if info.kind == FnKind::Extern {
        return prebuilt::of_symbol(&info.name).map(|i| prebuilt::pure(&HOOKS[i]));
    }
    if let Some(i) = super::lazy_std::stub_hook(cx, f) {
        return HOOKS[i].prebuilt.then(|| prebuilt::pure(&HOOKS[i]));
    }
    // A definition: only a function of a prebuilt hook's module can be one.
    let module = &cx.modules[info.module];
    if !module.is_std || !prebuilt_modules().contains(module.path.as_str()) {
        return None;
    }
    let hook = (HOOKS.iter()).find(|h| {
        h.prebuilt
            && h.module() == module.path
            && matches!(cx.std_def(h.qualified()), Some(Item::Def(d)) if d == f)
    });
    hook.map(prebuilt::pure)
}

/// The canonical paths of the modules that define prebuilt hooks.
fn prebuilt_modules() -> &'static FxHashSet<&'static str> {
    static MODULES: OnceLock<FxHashSet<&'static str>> = OnceLock::new();
    MODULES.get_or_init(|| {
        (HOOKS.iter().filter(|h| h.prebuilt))
            .map(|h| h.module())
            .collect()
    })
}

/// A call's arguments as the marks of [`velt_common::pure_std`] read them: each an integer
/// literal's value (through casts), `None` for any other expression.
pub(crate) fn literal_args(args: &[crate::hir::Expr]) -> Vec<Option<u128>> {
    use crate::hir::{ExprKind as E, Lit};
    fn literal(e: &crate::hir::Expr) -> Option<u128> {
        match &e.kind {
            E::Lit(Lit::Int(v)) => Some(v.get()),
            E::Cast(inner) => literal(inner),
            _ => None,
        }
    }
    args.iter().map(literal).collect()
}

/// The purity of a call of `f` with arguments `literals` ([`literal_args`]) where `f` is a std
/// function marked pure (`velt_common::pure_std`): whether its arguments pass its own checks;
/// `None` for any other function.
pub(crate) fn of_std_call(cx: &Ctx, f: DefId, literals: &[Option<u128>]) -> Option<bool> {
    let info = cx.try_fn(f)?;
    if !cx.modules[info.module].is_std {
        return None;
    }
    // A std function's name is its qualified name (`std/lang/number/to_fixed::f64.toFixed`).
    let marked = (velt_common::pure_std::PURE_STD.iter()).find(|p| p.qualified == info.name)?;
    Some(velt_common::pure_std::call_passes(marked, literals))
}
