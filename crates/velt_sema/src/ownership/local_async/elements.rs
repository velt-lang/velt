//! Which graph nodes cross with a particular field of a crossing object.
//! An array or string-keyed map of functions uses the same alias groups and
//! escapes as a container of dynamic values. A direct function field shared by
//! name can sometimes be split into disjoint sets of literal stores.

use rustc_hash::{FxHashMap, FxHashSet};

use super::containers::Containers;
use super::graph::{Graph, Node};
use super::types;
use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::{AdtKind, DefId, TyId, TyKind};

pub(super) type Elements = FxHashMap<(DefId, u32), Vec<usize>>;

pub(super) fn container(cx: &Ctx, ty: TyId) -> bool {
    let v = match cx.ty.kind(ty) {
        TyKind::Array(v) => v,
        TyKind::Map(k, v) if matches!(cx.ty.kind(*k), TyKind::Str) => v,
        TyKind::Adt(d, args)
            if matches!(args.as_slice(), [k, _] if matches!(cx.ty.kind(*k), TyKind::Str))
                && Some(*d) == cx.prelude_adt("Map") =>
        {
            &args[1]
        }
        _ => return false,
    };
    matches!(cx.ty.kind(*v), TyKind::FnPtr { .. })
}

/// Split only when every store is a closure literal and both the stores and
/// every declaration require one of these disjoint primitive arguments. A
/// wider signature, a view or an indirect store keeps the whole name together.
fn argument(cx: &Ctx, t: TyId) -> Option<std::mem::Discriminant<TyKind>> {
    let TyKind::FnPtr { params, .. } = cx.ty.kind(t) else {
        return None;
    };
    let k = cx.ty.kind(*params.first()?);
    match k {
        TyKind::Str | TyKind::Bool | TyKind::Float(_) => Some(std::mem::discriminant(k)),
        _ => None,
    }
}

pub(super) fn find(
    cx: &mut Ctx,
    g: &Graph,
    below: &FxHashMap<DefId, Vec<DefId>>,
    groups: &mut Option<Containers>,
) -> Elements {
    let mut result = Elements::default();
    let mut direct = FxHashMap::default();
    for (name, n) in g.fn_fields.direct_fields(g) {
        let mut by_arg = FxHashMap::default();
        for &(m, site) in &g.srcs[n] {
            if let (Node::Lit(_), None, Some(arg)) = (g.nodes[m], site, argument(cx, g.tys[m])) {
                by_arg.entry(arg).or_insert_with(Vec::new).push(m);
            } else {
                by_arg.clear();
                break;
            }
        }
        if by_arg.len() > 1 {
            direct.insert(name, by_arg);
        }
    }
    let mut names: FxHashSet<_> = g.fn_fields.containers.iter().map(String::as_str).collect();
    if names.is_empty() && direct.is_empty() {
        return result;
    }

    // One container group per name. Check all declarations before using any
    // of them, including inherited fields and aliases through interfaces.
    let mut classes = vec![];
    let mut objects = vec![];
    for i in crate::body::lazy_std::walked(cx, cx.info.len()) {
        match &cx.info[i] {
            DefInfo::Adt(a) => {
                let class = a.kind == AdtKind::Class;
                let std = cx.scopes[a.module].is_std;
                for (j, f) in a.fields.iter().enumerate() {
                    let name = f.name.as_str();
                    let id = (DefId(i as u32), j as u32);
                    if let Some(&key) = names.get(name) {
                        if class
                            && !std
                            && f.default.is_some()
                            && container(cx, f.ty)
                            && !types::mentions_param(cx, f.ty)
                        {
                            classes.push((id, key));
                        } else {
                            names.remove(name);
                        }
                    }
                    if let Some((&key, _)) = direct.get_key_value(name) {
                        if let Some(arg) = argument(cx, f.ty).filter(|_| !class && !std) {
                            objects.push((id, key, arg));
                        } else {
                            direct.remove(name);
                        }
                    }
                }
            }
            DefInfo::Iface(a) => {
                for m in &a.methods {
                    let name = m
                        .name
                        .strip_prefix("get ")
                        .or_else(|| m.name.strip_prefix("set "))
                        .unwrap_or(&m.name);
                    names.remove(name);
                    direct.remove(name);
                }
            }
            _ => {}
        }
    }
    for (id, name, arg) in objects {
        if let Some(nodes) = direct.get(name).and_then(|by_arg| by_arg.get(&arg)) {
            result.insert(id, nodes.clone());
        }
    }
    if !names.is_empty() {
        let held = groups.get_or_insert_with(|| Containers::find(cx, g, below));
        for (id, name) in classes {
            if !names.contains(name) {
                continue;
            }
            if let Some(nodes) = held.field(name) {
                if !nodes.iter().any(|&n| g.fn_fields.open_node(n)) {
                    result.insert(id, nodes);
                }
            }
        }
    }
    result
}
