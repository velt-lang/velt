//! What one function says of the instances of generic code, for a reload that asks whether an edit changes
//! them (`crate::module_state::says_of_locks`).

use std::hash::BuildHasher;

use rustc_hash::FxBuildHasher;

use super::scan::Scanner;
use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::{DefId, TyId};

/// What the body of `d` says of which types generic code is instantiated with ([`super::collect`]), as
/// numbers: the generic definitions it names and the instances it makes, and which methods it calls through
/// an interface, a bound or a class table. The same said by another function is the same number, but where
/// it is about `d`'s own type parameters. Not of std's generic code, in which no conversion counts
/// (`crate::module_state`).
pub(crate) fn instances_said(cx: &mut Ctx, d: DefId) -> Vec<u64> {
    let scanner = Scanner::of(cx);
    cx.defs.kept_for(&scanner.key);
    let scan = |def: &Option<_>| scanner.def(&cx.ty, def.as_ref()?);
    let Some(scan) = cx.defs.kept(d.0 as usize, scan) else {
        return vec![];
    };
    // (No program shows this one: an edit that needs it has always brought a definition or a type as well,
    // and with those nothing kept is gone by.)
    let within = |types: &[TyId]| (types.iter().any(|t| cx.ty.mentions_param(*t))).then_some(d);
    let of_std = |g: DefId| match &cx.info[g.0 as usize] {
        DefInfo::Fn(f) => cx.modules[f.module].is_std,
        DefInfo::Adt(a) => cx.modules[a.module].is_std,
        _ => false,
    };
    let sites = (scan.sites.iter().map(|(_, s)| s))
        .filter(|(g, targs, _)| !targs.is_empty() && !of_std(*g))
        .map(|(g, targs, _)| FxBuildHasher.hash_one((0, within(targs), g, targs)));
    let through = scan.iface_calls.iter().map(|(iface, slot, of, own, _)| {
        let whose = within(of).or(within(own));
        FxBuildHasher.hash_one((1, whose, iface, slot, of, own))
    });
    let by_table = (scan.virtuals.iter())
        .map(|(class, slot)| FxBuildHasher.hash_one((2, within(&[*class]), class, slot)));
    sites.chain(through).chain(by_table).collect()
}
