//! The interfaces whose values reach an `any` through others (`Boxing::dyn_to_any`): a value of
//! interface `I` converted to `any` gives each type implementing `I` an `any` table, whose glue
//! boxes what the type's members give, interface values too (`next(): J`). The tables of a type
//! are only made in the pass after its interface is noted, so a chain of interfaces, each
//! reached through a member of the one before, took one lowering pass of the whole program per
//! link. Here the set is closed over the members the glue reads and calls, once per pass, so the
//! next pass has them all.
//!
//! The closure goes by definition: a type parameter stands for whatever its type arguments are
//! where they are written. It may note an interface no value of which reaches an `any`, which
//! costs its implementations a table entry, and miss one reached through an instance's
//! arguments only, which the next pass notes as before.

use rustc_hash::{FxHashMap, FxHashSet};
use velt_sema::hir::{self, DefId, DynMemberKind, TyId, TyKind};

use super::Boxing;
use crate::lower::Cx;

impl Cx<'_> {
    /// Close `next.dyn_to_any` (module docs).
    pub(super) fn close_dyn_to_any(&mut self, next: &mut Boxing) {
        // Without members by name the glue boxes no member.
        let Some(members) = self.hir.dyn_members() else {
            return;
        };
        if next.dyn_to_any == self.boxing.dyn_to_any
            && next.any_call_keys == self.boxing.any_call_keys
        {
            return;
        }
        let mut impls: FxHashMap<DefId, Vec<TyId>> = FxHashMap::default();
        for i in self.hir.all_impls() {
            impls.entry(i.iface).or_default().push(i.ty);
        }
        // A class's glue hands an object of a subclass to that class's (`any_subclass_dispatch`).
        let mut subclasses: FxHashMap<DefId, Vec<DefId>> = FxHashMap::default();
        for (k, def) in self.hir.all_defs().iter().enumerate() {
            let hir::Def::Adt(a) = def else { continue };
            if let Some(TyKind::Adt(base, _)) = a.base.map(|b| self.raw_kind(b)) {
                subclasses.entry(*base).or_default().push(DefId(k as u32));
            }
        }
        let keys = &next.any_call_keys;
        let called = |name: &str| keys.contains(name) || keys.contains("");
        let mut found: FxHashSet<DefId> = next.dyn_to_any.all().copied().collect();
        let mut ifaces: Vec<DefId> = found.iter().copied().collect();
        let mut defs: FxHashSet<DefId> = FxHashSet::default();
        let mut seen: FxHashSet<TyId> = FxHashSet::default();
        let mut work: Vec<TyId> = vec![];
        loop {
            while let Some(i) = ifaces.pop() {
                work.extend(impls.get(&i).into_iter().flatten());
            }
            let Some(t) = work.pop() else { break };
            if !seen.insert(t) {
                continue;
            }
            match self.raw_kind(t) {
                TyKind::Dyn(i, _) => {
                    let boxes = !self.is_dynamic(t) && !self.is_generic_fn_value(t);
                    if boxes && found.insert(*i) {
                        ifaces.push(*i);
                    }
                }
                TyKind::Array(e) | TyKind::Option(e, _) | TyKind::Shared(e) => work.push(*e),
                TyKind::Tuple(es) => work.extend(es),
                TyKind::Map(k, v) => work.extend([*k, *v]),
                // What an `await` or a call of the value held gives.
                TyKind::Promise(v, _) => work.push(*v),
                TyKind::FnPtr { ret, .. } => work.push(*ret),
                TyKind::Adt(d, args) => {
                    work.extend(args);
                    let mut todo = vec![*d];
                    while let Some(d) = todo.pop() {
                        if !defs.insert(d) {
                            continue;
                        }
                        todo.extend(subclasses.get(&d).into_iter().flatten());
                        match self.hir.def(d) {
                            // The base too: an inherited member's type may stand only in its
                            // arguments (`next(): T` of `class C extends Base<J>`).
                            hir::Def::Adt(a) => {
                                // Not those no key names, which the glue never gives out.
                                let std = velt_common::std_modules::is_std(&a.name);
                                let named = (a.fields.iter())
                                    .filter(|f| !(f.private && (std || is_private_name(&f.name))));
                                work.extend(named.map(|f| f.ty));
                                work.extend(a.base);
                            }
                            hir::Def::Enum(e) => {
                                work.extend(e.variants.iter().flat_map(|v| &v.payload));
                            }
                            _ => {}
                        }
                        for m in members.get(&d).into_iter().flatten() {
                            let read = match m.kind {
                                DynMemberKind::Getter => true,
                                DynMemberKind::Method if self.std_only(m) => keys.contains(&m.name),
                                DynMemberKind::Method => called(&m.name),
                                _ => false,
                            };
                            if let (true, hir::Def::Fn(f)) = (read, self.hir.def(m.def)) {
                                work.push(f.ret);
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        next.dyn_to_any = found.into();
    }
}

/// Is `name` an ES private field's (`#x`)? Not the parts of a function object, which a call
/// reaches (`#call`, `#new`).
fn is_private_name(name: &str) -> bool {
    name.starts_with('#') && !matches!(name, "#call" | "#new")
}
