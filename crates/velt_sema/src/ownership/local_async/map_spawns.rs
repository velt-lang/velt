//! `jobs.map((j) => spawn(run(j)))`: the new array has the tasks' results, each a value of its own, and nothing of the
//! array it was made from. Only where the closure does nothing else with what it is given and captured: an element that
//! it gives back, or to another function, or keeps somewhere, may be read afterwards, where the task's change is missing.

use rustc_hash::FxHashSet;

use super::changes::{in_library, Memo, Roots};
use super::fn_names::callee_name;
use super::reach::plain;
use super::settled::{body, give_back};
use crate::ctx::Ctx;
use crate::hir::{Callee, Def, Expr, ExprKind as E, FnDef, Intrinsic, LocalId, TyId};
use crate::ownership::local_closures::walk::{self, Visit};

/// Is this call a library's `map` whose closure gives promises, and gives what may be the root only to the calls that
/// it spawns?
pub(super) fn maps_to_results(
    cx: &mut Ctx,
    callee: &Callee,
    args: &[Expr],
    taint: &Roots,
    memo: &mut Memo,
) -> bool {
    let (Callee::Def(d, _), [_, f]) = (callee, args) else {
        return false;
    };
    let E::Closure(k) = f.kind else {
        return false;
    };
    let ret = cx.fn_info(k).ret;
    if cx.ty.promise_payload(ret).is_none()
        || !in_library(cx, *d)
        || callee_name(cx, *d).is_none_or(|(n, _)| n != "map")
    {
        return false;
    }
    let Some(f) = body(cx, k, memo) else {
        return false;
    };
    let only = only_spawned(cx, &f, taint);
    give_back(cx, k, f, memo);
    only
}

/// Does closure `f` use its parameters, and what it captured of `taint`, for nothing but the arguments of the calls it
/// spawns and to read plain values?
fn only_spawned(cx: &mut Ctx, f: &FnDef, taint: &Roots) -> bool {
    let n = f.captures.len();
    let own = f.params.iter().skip(n).map(|p| p.local);
    let captured = f.captures.iter().filter(|c| taint.contains_key(&c.outer));
    let mut uses = Uses {
        of: own.chain(captured.map(|c| c.inner)).collect(),
        named: vec![],
        given: FxHashSet::default(),
        read: vec![],
        written: FxHashSet::default(),
        closures: vec![],
    };
    walk::block(&f.body.block, &mut uses);
    for k in uses.closures {
        let holds = match &cx.defs[k.0 as usize] {
            Some(Def::Fn(g)) => g.captures.iter().any(|c| uses.of.contains(&c.outer)),
            _ => true,
        };
        if holds {
            return false;
        }
    }
    for (root, ty) in uses.read {
        if !uses.written.contains(&root) && plain(cx, ty) {
            uses.given.insert(root);
        }
    }
    (uses.named.into_iter()).all(|(x, ty)| uses.given.contains(&x) || plain(cx, ty))
}

/// How a body uses the locals `of` and the module's variables.
struct Uses {
    of: FxHashSet<LocalId>,
    /// Where one is named, each with its type.
    named: Vec<(*const Expr, TyId)>,
    /// Those in an argument of a spawned call.
    given: FxHashSet<*const Expr>,
    /// Those a part is read of, with the part's type.
    read: Vec<(*const Expr, TyId)>,
    /// Those a part is written of.
    written: FxHashSet<*const Expr>,
    closures: Vec<crate::hir::DefId>,
}

/// The variable that place `e` is, or is a part of.
fn root(e: &Expr) -> Option<&Expr> {
    match &e.kind {
        E::Local(..) | E::Global(_) => Some(e),
        E::Field { base, .. } | E::Index { base, .. } => root(base),
        E::UnwrapSome(x, _) | E::Downcast(x) => root(x),
        _ => None,
    }
}

/// `e` without the shares and the conversions around it.
fn itself(e: &Expr) -> &Expr {
    match &e.kind {
        E::Call {
            callee: Callee::Intrinsic(Intrinsic::Share),
            args,
        } if args.len() == 1 => itself(&args[0]),
        E::Upcast(x) | E::WrapSome(x) | E::ToDyn { expr: x, .. } => itself(x),
        _ => e,
    }
}

impl Visit for Uses {
    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            E::Local(l, _) if self.of.contains(l) => self.named.push((e, e.ty)),
            E::Global(_) => self.named.push((e, e.ty)),
            E::Closure(k) => self.closures.push(*k),
            E::Field { .. } | E::Index { .. } => {
                self.read.extend(root(e).map(|x| (x as *const Expr, e.ty)));
            }
            E::Assign { place, .. } | E::CompoundAssign { place, .. } => {
                self.written.extend(root(place).map(|x| x as *const Expr));
            }
            E::Call {
                callee: Callee::Intrinsic(Intrinsic::Spawn | Intrinsic::SpawnHandled),
                args,
            } => {
                let Some(E::Call { args, .. }) = args.first().map(|a| &itself(a).kind) else {
                    return;
                };
                let given = args.iter().filter_map(|a| root(itself(a)));
                self.given.extend(given.map(|x| x as *const Expr));
            }
            _ => {}
        }
    }
}
