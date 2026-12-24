//! The off-task hub of shared promises (std/lang/hooks/share_off.velt, #2196 J): its hooks,
//! which lowering calls for a copy of a promise and its identity in a program that runs nothing
//! on the executor, are loaded once the program's own code holds a promise there; and in any
//! program with a function C calls (`@export`), where `velt_main` arms it for a share on a C
//! library's own thread (`shareOffArm`). Any other program loads none of it.

use rustc_hash::FxHashSet;

use crate::ctx::Ctx;
use crate::hir::{DefId, TyId, TyKind};

use super::demanded;
use super::live::Live;

/// The off-task hub's hooks (share_off.velt): lowering calls them for a copy of a promise and its
/// identity in a program that runs nothing on the executor (velt_vir `share_promise`, #2196 J).
pub(super) const SHARE_OFF_HOOKS: &[&str] = &[
    velt_common::std_hook!(share_off),
    velt_common::std_hook!(share_off_id),
    velt_common::std_hook!(share_off_arm),
];

impl Live {
    /// The program's live code holds a promise: a copy of one lowers a share
    /// ([`share_off_hooks`]). Std code that mentions promises (the formatting
    /// of one held as `any`) doesn't count: without the executor it holds none.
    pub(super) fn has_promises(&self) -> bool {
        self.promises
    }
}

/// Adds [`SHARE_OFF_HOOKS`] to `found` the first time, on a native target, when live code holds a
/// promise ([`Live::has_promises`]): any copy of one lowers a share. A program without
/// promises (hello) never loads their module.
pub(super) fn share_off_hooks(cx: &mut Ctx, found: &mut Vec<DefId>) {
    // With the executor live, its own hub shares every promise of a task: the off-task hub serves
    // only a C library's thread, which only a function C calls runs Velt code on.
    let live = &cx.lazy.live;
    let wanted = (live.has_promises() && !live.tasks) || exports_to_c(cx);
    if cx.lazy.share_off_hooks || !wanted {
        return;
    }
    if cx.lazy.live.finishing {
        // Reached by what the passes after the check made: the next round has it.
        cx.lazy.live.late.promises = true;
        return;
    }
    cx.lazy.share_off_hooks = true;
    cx.demand_std(velt_common::std_module!(lang_hooks_share_off));
    demanded::hooks(cx, SHARE_OFF_HOOKS, found);
}

/// Does code outside std have a function C calls (`@export`)? Std's own (its stdout's flush at
/// exit, the executor's monitor) share no promise on a C library's thread.
fn exports_to_c(cx: &Ctx) -> bool {
    (cx.c_exports.iter()).any(|e| match &cx.info[e.def.0 as usize] {
        crate::defs::DefInfo::Fn(f) => !cx.modules[f.module].is_std,
        _ => false,
    })
}

/// Does one of `types`, which the program's own code uses (a local, a class it makes, an object
/// literal), hold a promise, itself or in a part (an element, a field, a member of a tuple or of a
/// union, a `Map`'s key or value), within 8 levels: a copy of one lowers a share? When none does, adds them
/// to `none`, the types known to hold none. Each part is looked at once, nearest first: classes
/// that name each other have far more paths than types.
pub(super) fn holds_promise<'a>(cx: &'a Ctx, types: &[TyId], none: &mut FxHashSet<TyId>) -> bool {
    const LEVELS: u32 = 8;
    // A part with the type arguments its type parameters stand for.
    let mut seen: FxHashSet<(TyId, &'a [TyId])> = FxHashSet::default();
    let mut level: Vec<(TyId, &'a [TyId])> = vec![];
    for &t in types {
        if none.insert(t) {
            level.push((t, &[]));
        }
    }
    seen.extend(&level);
    for _ in 0..=LEVELS {
        let mut next = vec![];
        for (t, args) in level {
            let mut part = |p: TyId, args: &'a [TyId]| {
                // Found to hold none, or a source of this walk.
                let known = args.is_empty() && none.contains(&p);
                if !known && seen.insert((p, args)) {
                    next.push((p, args));
                }
            };
            match cx.ty.kind(t) {
                TyKind::Promise(..) => return true,
                TyKind::Param(i) => match args.get(*i as usize) {
                    Some(&a) if a != t => part(a, &[]),
                    _ => {}
                },
                TyKind::Array(e) | TyKind::Option(e, _) => part(*e, args),
                TyKind::Map(a, b) | TyKind::Result(a, b) => {
                    part(*a, args);
                    part(*b, args);
                }
                TyKind::Tuple(xs) => xs.iter().for_each(|x| part(*x, args)),
                TyKind::Adt(d, targs) => {
                    for f in cx.adt(*d).into_iter().flat_map(|a| &a.fields) {
                        part(f.ty, targs);
                    }
                    // A union's members, an enum's payloads: a copy of the value copies the one it has.
                    for v in cx.enum_info(*d).into_iter().flat_map(|e| &e.variants) {
                        v.payload.iter().for_each(|p| part(*p, targs));
                    }
                }
                _ => {}
            }
        }
        level = next;
    }
    false
}
