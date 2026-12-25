//! The groups with what checking a body made since they were built: an implementation of an
//! interface (an adapter, an object literal's), whose methods join the groups of the interface's
//! slots. Building all groups anew for each was 4% of the check of a page of sigx (#7066).

use super::{set_bound, Group, GroupBound, GroupOwner, Groups};
use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::DefId;

impl Ctx<'_> {
    /// Implementation `i` got its methods: the groups that were built gain them. Where that would
    /// join two groups they are dropped, and built again on next use.
    pub(crate) fn groups_gain(&mut self, i: u32) {
        if let Some(mut g) = self.groups.take() {
            if since(self, &mut g) && gain(self, &mut g, i) {
                // TEMPORARY
                static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
                if *ON.get_or_init(|| std::env::var_os("VELT_CHECK_GROUPS").is_some()) {
                    let (new, old) = (super::build(self).shape(), g.shape());
                    let a: Vec<_> = new.iter().filter(|x| !old.contains(x)).take(3).collect();
                    let b: Vec<_> = old.iter().filter(|x| !new.contains(x)).take(3).collect();
                    if a.is_empty() && b.is_empty() {
                        eprintln!("GROUPS SAME");
                    } else {
                        eprintln!("GROUPS DIFFER new {a:?} old {b:?}");
                    }
                }
                self.groups = Some(g);
            }
        }
    }
}

/// Adds what else was made since `g` was built, as a module of std loaded meanwhile brings: its
/// interfaces and implementations. `false` where a class was made whose methods may be overrides.
fn since(cx: &mut Ctx, g: &mut Groups) -> bool {
    let defs = g.known.defs..cx.info.len();
    g.known.defs = defs.end;
    for i in defs {
        let known = match &cx.info[i] {
            DefInfo::Adt(a) => a.vtable.is_empty(),
            DefInfo::Iface(f) => {
                let d = DefId(i as u32);
                f.methods.is_empty() || g.slots.contains_key(&(d, 0)) || add_iface(cx, g, d)
            }
            _ => true,
        };
        if !known {
            return false;
        }
    }
    let impls = g.known.impls..cx.impls.len();
    g.known.impls = impls.end;
    impls.into_iter().all(|i| gain(cx, g, i as u32))
}

/// Whether `g` is now what [`super::build`] makes, but for the order of a group's members.
fn gain(cx: &mut Ctx, g: &mut Groups, i: u32) -> bool {
    let imp = &cx.impls[i as usize];
    let (iface, methods) = (imp.iface, imp.methods.clone());
    // As `super::link_interfaces` leaves out what the program doesn't have.
    if !(methods.iter()).any(|&m| crate::body::lazy_std::exists(cx, m)) {
        return methods.is_empty();
    }
    let Some(slots) = cx.iface(iface).map(|i| i.methods.len()) else {
        return false;
    };
    if (0..slots as u32).any(|s| !g.slots.contains_key(&(iface, s))) && !add_iface(cx, g, iface) {
        return false;
    }
    for (slot, m) in methods.into_iter().enumerate() {
        // A generator is in no group, but links those of the slots it fills.
        if cx.try_fn(m).is_none_or(|f| f.is_generator) {
            return false;
        }
        let slot = (iface, slot as u32);
        match (g.slots.get(&slot).copied(), g.group_of(m)) {
            (Some(a), Some(b)) if a == b => {}
            (Some(_), Some(_)) => return false,
            (Some(a), None) => {
                g.list[a].members.push(m);
                g.of.insert(m, a);
            }
            // The getter or setter of a field: a slot with its first implementation.
            (None, Some(b)) => _ = g.slots.insert(slot, b),
            (None, None) => {
                let a = g.list.len();
                g.list.push(Group {
                    members: vec![m],
                    ..Group::default()
                });
                g.slots.insert(slot, a);
                g.of.insert(m, a);
            }
        }
    }
    true
}

/// Adds the groups of the methods of `iface`, an interface made since: `false` where one was there.
fn add_iface(cx: &mut Ctx, g: &mut Groups, iface: DefId) -> bool {
    let Some(i) = cx.iface(iface) else {
        return false;
    };
    let name = i.name.clone();
    let methods: Vec<_> = (i.methods.iter())
        .map(|m| (m.name.clone(), m.ret, m.default, m.throws))
        .collect();
    for (slot, (method, ret, default, throws)) in methods.into_iter().enumerate() {
        let slot = (iface, slot as u32);
        if g.slots.contains_key(&slot) || default.is_some() {
            return false;
        }
        let owner = format!("{name}.{method}");
        let mut group = Group {
            members: vec![],
            bound: None,
            promise: cx.ty.promise_payload(ret).is_some(),
            owner: Some(GroupOwner {
                name: owner.clone(),
                interface: true,
                ret,
            }),
        };
        if let Some(decl) = throws {
            let iface = Some(iface);
            set_bound(cx, &mut group, GroupBound { decl, owner, iface });
        }
        g.slots.insert(slot, g.list.len());
        g.list.push(group);
    }
    true
}
