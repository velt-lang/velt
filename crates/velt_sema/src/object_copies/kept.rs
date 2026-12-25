//! Optional fields lost on the way (#7055): `A -> B -> C`, each a copy of the fields its type has,
//! where `B` lacks a field that `A` has and `C` names again. Node passes one object, which still has
//! it; the copy into `C` would have none, without a word. `B` keeps such a field, one no code can
//! name (`FIELD`), from the next round on.

use rustc_hash::FxHashMap;

use super::Copy;
use crate::ctx::Ctx;
use crate::hir::{TyId, TyKind};

/// The fields that types on the way lose, by type: each with the types the sources give it.
#[derive(Default, Debug)]
pub(super) struct Lost {
    pub fields: Vec<(TyId, String, Vec<TyId>, Vec<TyId>)>,
}

fn field(cx: &mut Ctx, t: TyId, name: &str) -> Option<TyId> {
    let TyKind::Adt(d, args) = cx.ty.kind(t).clone() else {
        return None;
    };
    let ty = cx.adt(d)?.fields.iter().find(|f| f.name == name)?.declared;
    Some(cx.subst(ty, &args))
}

fn names(cx: &Ctx, t: TyId) -> Vec<String> {
    let TyKind::Adt(d, _) = cx.ty.kind(t) else {
        return vec![];
    };
    (cx.adt(*d).into_iter())
        .flat_map(|a| a.fields.iter().map(|f| f.name.clone()))
        .collect()
}

/// Which types lose a field that a copy of theirs names again.
pub(super) fn lost(cx: &mut Ctx, copies: &[Copy]) -> Lost {
    // The conversions out of each type.
    let mut out: FxHashMap<TyId, Vec<TyId>> = FxHashMap::default();
    let mut any_absent = false;
    for c in copies.iter().filter(|c| !c.record && !c.assign) {
        let to = out.entry(c.from).or_default();
        if !to.contains(&c.to) {
            to.push(c.to);
        }
        any_absent |= !c.absent.is_empty();
    }
    let mut lost = Lost::default();
    if !any_absent {
        return lost;
    }
    let mut froms: Vec<TyId> = out.keys().copied().collect();
    froms.sort_unstable();
    for a in froms {
        for f in names(cx, a) {
            let Some(ty) = field(cx, a, &f) else { continue };
            // From `a` through types without `f`, to one with it: those on a way there keep it.
            let mut paths: Vec<Vec<TyId>> = vec![vec![a]];
            let mut seen = vec![a];
            while let Some(p) = paths.pop() {
                let at = *p.last().unwrap_or(&a);
                for &to in out.get(&at).into_iter().flatten() {
                    if let Some(want) = field(cx, to, &f) {
                        for &m in &p[1..] {
                            let i = lost.fields.iter().position(|l| l.0 == m && l.1 == f);
                            let i = i.unwrap_or_else(|| {
                                lost.fields.push((m, f.clone(), vec![], vec![]));
                                lost.fields.len() - 1
                            });
                            let l = &mut lost.fields[i];
                            for (v, t) in [(0, ty), (1, want)] {
                                let v = if v == 0 { &mut l.2 } else { &mut l.3 };
                                if !v.contains(&t) {
                                    v.push(t);
                                }
                            }
                        }
                    } else if !p.contains(&to) && (!seen.contains(&to) || p.len() < 4) {
                        seen.push(to);
                        paths.push([&p[..], &[to]].concat());
                    }
                }
            }
        }
    }
    lost
}

pub(super) fn debug(cx: &mut Ctx, copies: &[Copy]) {
    if std::env::var_os("KEPT").is_none() {
        return;
    }
    for (t, f, from, to) in lost(cx, copies).fields {
        let show = |cx: &Ctx, ts: &[TyId]| {
            ts.iter()
                .map(|t| cx.display(*t))
                .collect::<Vec<_>>()
                .join(" / ")
        };
        let TyKind::Adt(d, args) = cx.ty.kind(t).clone() else {
            continue;
        };
        let std = cx.adt(d).is_some_and(|a| cx.scopes[a.module].is_std);
        eprintln!(
            "KEPT {} . {f} : from {} to {} generic={} std={std}",
            cx.display(t),
            show(cx, &from),
            show(cx, &to),
            !args.is_empty()
        );
    }
}
