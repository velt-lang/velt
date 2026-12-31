//! What the packages of a unit declare without code: functions, variables and constants of C, functions of the host.
//!
//! The compiler compares those of C with their headers, and reads the constants' values there, once the program is
//! checked (veltc `native`), by the program's definitions. A check that nothing lowers leaves out of these what it
//! never read of its unit, so it reads these first ([`read`]): else a wrong declaration of a package would be an error
//! only as long as the package is in no unit. std's own aren't compared there.

use std::collections::BTreeSet;

use rustc_hash::FxHashSet;

use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::{Def, DefId, TyId, TyKind};

/// Of the finished unit `cx`, in order: those, and the types they mention, with what a C struct among them has.
pub(super) fn of_unit(cx: &Ctx) -> Vec<DefId> {
    let of_package = |i: usize| {
        let (_, module) = super::place(&cx.info[i]);
        (cx.modules.get(module as usize)).is_some_and(|m| !m.is_std)
    };
    let (mut out, mut types) = (BTreeSet::new(), vec![]);
    for i in (0..cx.info.len()).filter(|&i| of_package(i)) {
        match &cx.defs[i] {
            Some(Def::ExternFn(f)) => types.extend(f.params.iter().copied().chain([f.ret])),
            Some(Def::Global(g)) if g.c_global.is_some() || g.c_const.is_some() => types.push(g.ty),
            _ => continue,
        }
        out.insert(DefId(i as u32));
    }
    let mut seen: FxHashSet<TyId> = FxHashSet::default();
    while let Some(t) = types.pop() {
        if !seen.insert(t) {
            continue;
        }
        match cx.ty.table.kind(t) {
            TyKind::Adt(d, args) => {
                types.extend(args);
                out.insert(*d);
                if let DefInfo::Adt(a) = &cx.info[d.0 as usize] {
                    let fields = a.fields.iter().filter(|_| a.c_struct);
                    types.extend(fields.map(|f| f.ty));
                }
            }
            TyKind::Ptr(t) | TyKind::Array(t) | TyKind::Option(t, _) => types.push(*t),
            TyKind::Tuple(ts) => types.extend(ts),
            TyKind::FnPtr { params, ret, .. } => {
                types.extend(params);
                types.push(*ret);
            }
            _ => {}
        }
    }
    out.into_iter().collect()
}

/// Reads them, before the definitions nobody read are left out of the program (`DefTable::absent_unread`).
pub(crate) fn read(cx: &Ctx) {
    for d in &cx.unit_sums.declared {
        let _ = &cx.defs[d.0 as usize];
    }
}
