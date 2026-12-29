//! Which implementations of a live interface are live ([`super`]).

use rustc_hash::FxHashSet;

use super::roots::{kind_bit, DYNAMIC};
use super::{loaded_for, mark};
use crate::ctx::Ctx;
use crate::hir::{DefId, TyKind};

/// The implementations of a live interface for a live type: their methods are (lowering calls
/// them through a bound or a table). An interface is live where live code holds a value of it or
/// calls its methods on a type parameter's value; every one is once live code holds an `any`,
/// whose tables reach them. A type parameter's implementation (`impl<T> any for T`) is for every
/// type. An interface adapter's (`iface_adapt`) is once live code holds an `any` and the
/// interface: lowering wraps what an `any` converted to the interface holds in one, a type no
/// code names (#4216: `x as Iterable<any>` in std code). In a check nothing lowers no code calls the
/// methods std has for an `any` alone: what they throw is asked of each where something calls it.
pub(super) fn live_impls(cx: &mut Ctx) {
    let mut marked = vec![];
    let whole = cx.units_stage != crate::units::Stage::App;
    let idle = whole && !super::super::lowers(cx) && crate::std_known::in_use(cx);
    let of_std = |m: DefId| cx.try_fn(m).is_some_and(|f| cx.modules[f.module].is_std);
    let live = &cx.lazy.live;
    let adapters: FxHashSet<usize> = (cx.iface_adapters.values())
        .map(|a| a.impl_index as usize)
        .collect();
    for (k, imp) in cx.impls.iter().enumerate() {
        if live.impls.contains(&k)
            || !(live.kinds & DYNAMIC != 0 || live.ifaces.contains(&imp.iface))
        {
            continue;
        }
        // (Considered again once live code has the interface.)
        if idle && !live.ifaces.contains(&imp.iface) && imp.methods.iter().all(|&m| of_std(m)) {
            continue;
        }
        let adapted =
            adapters.contains(&k) && live.kinds & DYNAMIC != 0 && live.ifaces.contains(&imp.iface);
        let (for_live_type, owner) = match cx.ty.kind(imp.ty) {
            TyKind::Adt(d, _) => (adapted || live.adts.contains(d), Some(*d)),
            k => match kind_bit(k) {
                0 => (true, None),
                bit => (live.kinds & bit != 0, None),
            },
        };
        // Not marked: considered again when its module is loaded (`units_loaded_more`).
        let loaded = (imp.methods.first()).is_none_or(|&m| loaded_for(cx, m, owner));
        if for_live_type && loaded {
            marked.push((k, imp.methods.clone()));
        }
    }
    for (k, ms) in marked {
        cx.lazy.live.impls.insert(k);
        for m in ms {
            mark(cx, m);
        }
    }
}

/// Before a walk goes on from an earlier one, as a walk from the roots has them: the
/// implementations made since, also where no type or interface came with them (`super::open`), and
/// the methods the live ones were given since (the setters of an interface's fields, once it is
/// written through, `crate::iface_writes`).
pub(super) fn impls_again(cx: &mut Ctx) {
    cx.lazy.live.opened = None;
    let live = &cx.lazy.live;
    let mut added: Vec<_> = (live.impls.iter())
        .filter_map(|&k| cx.impls.get(k))
        .flat_map(|i| i.methods.iter().copied())
        .filter(|m| !live.live.contains(m))
        .collect();
    added.sort_unstable();
    for m in added {
        mark(cx, m);
    }
}
