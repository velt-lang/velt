//! `crate::value_params` while the program is being checked: which params may reach a function
//! value, from what each body passes on, or what std's unit keeps of that (`units::code`).

use super::let_borrow::Checking;
use crate::body::lazy_std;
use crate::ctx::Ctx;
use crate::hir::{Def, DefId};
use crate::value_params::{self, Of, Passes, ValueParams};

/// What the body of `d` passes on of its params.
fn read<'c>(cx: &'c Ctx, d: DefId) -> Option<Passes<&'c str>> {
    let captures = |c: DefId| match &cx.defs[c.0 as usize] {
        Some(Def::Fn(f)) => f.captures.iter().map(|c| c.outer).collect(),
        _ => vec![],
    };
    match &cx.defs[d.0 as usize] {
        Some(Def::Fn(f)) => Some(value_params::passes((d, f), &Checking(cx), &captures)),
        _ => None,
    }
}

/// The same, for std's unit to keep.
pub(crate) fn kept(cx: &Ctx, d: DefId) -> Option<Passes> {
    read(cx, d).map(Passes::kept)
}

/// The params of the program's functions that may reach a function value.
pub(super) fn value_params(cx: &Ctx) -> ValueParams {
    // In a check by units, std's code the program has (`lazy_std::walks`, made ready by
    // `param_stores`), asked before a definition is read (reading decodes it).
    let walked = lazy_std::walked(cx, cx.defs.len());
    value_params::compute(walked.into_iter().filter_map(|i| {
        let d = DefId(i as u32);
        let Some(code) = cx.kept_code(d) else {
            return Some((d, Of::Read(read(cx, d)?)));
        };
        if lazy_std::kept_check() {
            assert_eq!(code.passes, kept(cx, d), "ICE: the passes kept of {i}");
        }
        Some((d, Of::Kept(code.passes.as_ref()?)))
    }))
}
