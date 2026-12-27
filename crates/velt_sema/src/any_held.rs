//! What an `any` of the program can hold (`hir::Program::any_held`): the types of the values
//! converted to one, and those a read or a call through it gives. Lowering asks them whether a
//! function an `any` holds, or a member of what it holds, can throw (velt_vir `lower/can_throw`): only
//! then does a read of a member through `any` have an error to hand on, and a place that reports it,
//! which prints whatever an `any` can hold (#7066).

use rustc_hash::{FxHashMap, FxHashSet};

use crate::ctx::Ctx;
use crate::hir::{DefId, DynMember, TyId, TyKind};
use crate::throws::any_calls::{
    larger_than, std_class, subst, MAX_NESTING, MAX_TYPES, MAX_TYPE_SIZE,
};

/// The types, `members` being the members by name of the program's types (`Program::dyn_members`).
/// `None`: any type.
pub(crate) fn held(
    cx: &mut Ctx,
    members: Option<&FxHashMap<DefId, Vec<DynMember>>>,
) -> Option<Vec<TyId>> {
    let empty = FxHashMap::default();
    let members = members.unwrap_or(&empty);
    let below = subclasses(cx, members);
    let error = (cx.prelude_adt("Error")).map(|d| cx.ty.intern(TyKind::Adt(d, vec![])));
    let mut work: Vec<(TyId, u32)> = (crate::any_iface_sites::held_types(cx).into_iter())
        // What is thrown is an `any` in a `catch` of one, whichever class of the program it is of.
        .chain(error)
        .map(|t| (t, 0))
        .collect();
    let mut seen: FxHashSet<TyId> = FxHashSet::default();
    while let Some((t, n)) = work.pop() {
        if !seen.insert(t) {
            continue;
        }
        if seen.len() > MAX_TYPES || n > MAX_NESTING || larger_than(cx, t, MAX_TYPE_SIZE) {
            return None;
        }
        let k = cx.ty.kind(t).clone();
        match &k {
            // The arguments are converted from `any` to the parameter types: not held.
            TyKind::FnPtr { ret, .. } => work.push((*ret, n)),
            TyKind::Closure(d) => work.push((cx.fn_info(*d).ret, n)),
            TyKind::Adt(d, args) => {
                work.extend(args.iter().map(|&a| (a, n)));
                work.extend(cx.union_members(t).into_iter().flatten().map(|m| (m, n)));
                for &c in std::iter::once(d).chain(below.get(d).into_iter().flatten()) {
                    let mut parts: Vec<TyId> = (members.get(&c).into_iter().flatten())
                        .filter(|m| {
                            matches!(
                                cx.info.get(m.def.0 as usize),
                                Some(crate::defs::DefInfo::Fn(_))
                            )
                        })
                        .map(|m| cx.fn_info(m.def).ret)
                        .collect();
                    // A class of std keeps its fields to itself.
                    if !std_class(cx, c) {
                        parts.extend(
                            cx.adt(c)
                                .into_iter()
                                .flat_map(|a| a.fields.iter().map(|f| f.ty)),
                        );
                    }
                    if c != *d {
                        // Its own type, for its members: by a type without arguments.
                        let own = cx.ty.intern(TyKind::Adt(c, vec![]));
                        if cx.adt(c).is_some_and(|a| a.generics.len() == 0) {
                            work.push((own, n + 1));
                        } else {
                            return None;
                        }
                        continue;
                    }
                    let deeper = n + u32::from(!args.is_empty());
                    for p in parts {
                        let p = subst(cx, p, args);
                        work.push((p, deeper));
                    }
                }
            }
            TyKind::Dyn(i, args) => {
                work.extend(args.iter().map(|&a| (a, n)));
                if cx.dynamic(t).is_none() {
                    let impls: Vec<TyId> = cx
                        .impls
                        .iter()
                        .filter(|m| m.iface == *i)
                        .map(|m| m.ty)
                        .collect();
                    work.extend(impls.into_iter().map(|m| (m, n + 1)));
                }
            }
            _ => work.extend(crate::types::children(&k).into_iter().map(|c| (c, n))),
        }
    }
    let mut out: Vec<TyId> = (seen.into_iter())
        .filter(|&t| {
            matches!(
                cx.ty.kind(t),
                TyKind::Adt(..) | TyKind::FnPtr { .. } | TyKind::Closure(_)
            )
        })
        .collect();
    out.sort_unstable_by_key(|t| t.0);
    Some(out)
}

/// The classes with members that extend each class.
fn subclasses(
    cx: &Ctx,
    members: &FxHashMap<DefId, Vec<DynMember>>,
) -> FxHashMap<DefId, Vec<DefId>> {
    let base_of = |d: DefId| match cx.ty.kind(cx.adt(d)?.base?) {
        TyKind::Adt(b, _) => Some(*b),
        _ => None,
    };
    let mut out: FxHashMap<DefId, Vec<DefId>> = FxHashMap::default();
    for &d in members.keys() {
        // A chain in error (a class extending itself) ends too.
        let mut cur = d;
        for _ in 0..64 {
            let Some(b) = base_of(cur) else { break };
            out.entry(b).or_default().push(d);
            cur = b;
        }
    }
    out
}
