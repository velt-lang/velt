//! The off-task hub of shared promises (std/lang/hooks/share_off.velt, #2196 J): its hooks,
//! which lowering calls for a copy of a promise and its identity in a program that runs nothing
//! on the executor, are loaded once the program's own code holds a promise there; and in any
//! program with a function C calls (`@export`), where `velt_main` arms it for a share on a C
//! library's own thread (`shareOffArm`). Any other program loads none of it.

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
    let wanted =
        cx.lazy.native_executor && ((live.has_promises() && !live.tasks) || exports_to_c(cx));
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
/// literal), hold a promise: a copy of one lowers a share?
pub(super) fn holds_promise(cx: &Ctx, types: &[TyId]) -> bool {
    types.iter().any(|&t| holds_promise_type(cx, t))
}

/// Does a value of `t` hold a promise, itself or in a part (an element, a field, a member of a
/// tuple, a `Map`'s key or value), within 8 levels: a copy of it shares the promise?
fn holds_promise_type(cx: &Ctx, t: TyId) -> bool {
    fn holds(cx: &Ctx, t: TyId, args: &[TyId], depth: u32) -> bool {
        if depth > 8 {
            return false;
        }
        match cx.ty.kind(t) {
            TyKind::Promise(..) => true,
            TyKind::Param(i) => match args.get(*i as usize) {
                Some(&a) if a != t => holds(cx, a, &[], depth + 1),
                _ => false,
            },
            TyKind::Array(e) | TyKind::Option(e, _) => holds(cx, *e, args, depth + 1),
            TyKind::Map(a, b) | TyKind::Result(a, b) => {
                holds(cx, *a, args, depth + 1) || holds(cx, *b, args, depth + 1)
            }
            TyKind::Tuple(xs) => xs.iter().any(|x| holds(cx, *x, args, depth + 1)),
            TyKind::Adt(d, targs) => match cx.adt(*d) {
                Some(a) => a.fields.iter().any(|f| holds(cx, f.ty, targs, depth + 1)),
                None => false,
            },
            _ => false,
        }
    }
    holds(cx, t, &[], 0)
}
