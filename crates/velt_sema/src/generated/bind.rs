//! The instances the driver generated, bound to their definitions ([`super::phase`]): the
//! declared generated function and its type arguments identify the instance, the generated
//! function item is its body.

use rustc_hash::FxHashMap;

use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::{DefId, TyId};

/// `(generated function, concrete type arguments)` → the generated definition of its body.
pub(crate) type Bound = FxHashMap<(DefId, Vec<TyId>), DefId>;

/// A generated function and the bodies of its instances share one ABI, which callers were checked
/// against before the bodies were known: no body takes a parameter as its own (one that keeps or
/// moves its argument takes a share of it instead), as for a method in a vtable slot.
pub(crate) fn fix_modes(cx: &mut Ctx) {
    let pairs: Vec<(DefId, DefId)> = (cx.gen.binding.bound.iter())
        .map(|((g, _), body)| (*g, *body))
        .collect();
    // An instance calls the function values its declaration lists only as the declaration
    // says (`@lent`): generated code calls the instances themselves.
    for &(g, body) in &pairs {
        let own = cx.fn_info(g).lent_fn_params;
        if own != 0 && cx.fn_info(body).lent_fn_params != own {
            cx.fn_info_mut(body).lent_fn_params = own;
        }
    }
    let mut defs: Vec<DefId> = pairs.iter().flat_map(|&(g, body)| [g, body]).collect();
    // Std's unit, checked before any program: all it declares, as a program may reach each.
    if cx.units_stage == crate::units::Stage::Std {
        defs.extend(
            (cx.info.iter().enumerate())
                .filter(|(_, d)| matches!(d, DefInfo::Fn(f) if f.generator.is_some()))
                .map(|(i, _)| DefId(i as u32)),
        );
    }
    for d in defs {
        // Std's generated functions have it from std's own unit: nothing to write.
        if !cx.fn_info(d).fixed_modes {
            cx.fn_info_mut(d).fixed_modes = true;
        }
    }
}
