//! What one function says of the instances of generic code, for a reload that asks whether an edit changes
//! them (`crate::module_state::each_lock_fact`).

use super::scan::Scanner;
use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::{DefId, TyId};

/// What a body says of which types generic code is instantiated with ([`super::collect`]). `within`: the
/// body, where that is about its own type parameters.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Instance<'a> {
    /// It names a generic definition, or makes an instance of one.
    Of {
        within: Option<DefId>,
        def: DefId,
        targs: &'a [TyId],
    },
    /// It calls a generic method through an interface or a bound.
    Through {
        within: Option<DefId>,
        iface: DefId,
        slot: u32,
        args: &'a [TyId],
        own: &'a [TyId],
    },
    /// It calls a method through a class table.
    ByTable {
        within: Option<DefId>,
        class: TyId,
        slot: u32,
    },
}

/// Calls `say` with each [`Instance`] of the body of `d`. `true`: std's generic code, in which no conversion
/// counts (`crate::module_state`), but which calls methods of the program's (`a.intersection(b)`,
/// `b.has(x)`).
pub(crate) fn each_instance(cx: &mut Ctx, d: DefId, say: &mut dyn FnMut(&Ctx, bool, Instance)) {
    let scanner = Scanner::of(cx);
    cx.defs.kept_for(&scanner.key);
    let scan = |def: &Option<_>| scanner.def(&cx.ty, def.as_ref()?);
    let Some(scan) = cx.defs.kept(d.0 as usize, scan) else {
        return;
    };
    let cx = &*cx;
    // (No program shows this one, nor what is said of std's: an edit that needs them has always brought a
    // definition or a type as well, and with those nothing kept is gone by.)
    let within = |types: &[TyId]| (types.iter().any(|t| cx.ty.mentions_param(*t))).then_some(d);
    let of_std = |g: DefId| match &cx.info[g.0 as usize] {
        DefInfo::Fn(f) => cx.modules[f.module].is_std,
        DefInfo::Adt(a) => cx.modules[a.module].is_std,
        _ => false,
    };
    for (_, (def, targs, _)) in scan.sites.iter().filter(|(_, s)| !s.1.is_empty()) {
        let (within, def) = (within(targs), *def);
        say(cx, of_std(def), Instance::Of { within, def, targs });
    }
    for (iface, slot, args, own, _) in &scan.iface_calls {
        let through = Instance::Through {
            within: within(args).or(within(own)),
            iface: *iface,
            slot: *slot,
            args,
            own,
        };
        say(cx, false, through);
    }
    for (class, slot) in &scan.virtuals {
        let by_table = Instance::ByTable {
            within: within(&[*class]),
            class: *class,
            slot: *slot,
        };
        say(cx, false, by_table);
    }
}
