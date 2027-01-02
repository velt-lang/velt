//! The facts lowering records while it builds functions (`Cx::note_*`), which
//! [`Cx::close_boxing`](super) turns into the next [`super::Boxing`].

use velt_sema::hir::{self, DefId, TyId, TyKind};

use crate::lower::ask::{Known, Set, Sorted};
use crate::lower::kept::About;
use crate::lower::late_answers::No;
use crate::lower::{any_member, any_reflect};
use crate::lower::{record, Cx};

/// What says whether a value converted to a dynamic type keeps its identity
/// (`Cx::note_dyn_identity`): `identity_dyns`, `any_identity` and `any_write_keys` of a [`Boxing`].
///
/// [`Boxing`]: super::Boxing
type IdentityAnswers = (Set<TyId>, Known<bool>, Sorted<String>);

impl Cx<'_> {
    /// Record that the program makes or calls a function in `shared(...)`.
    pub(in crate::lower) fn note_shared_fn(&mut self) {
        self.facts.shared_fns.set();
        if !self.boxing.shared_fns.peek() {
            self.note_new();
        }
    }

    /// Something was noted that the next pass has and this one doesn't: a pass that started from what
    /// other programs count, and may have been the only one, isn't the last then. What it builds from
    /// here on is thrown away ([`Cx::sketches`]). A build from nothing meets a type to count sooner.
    ///
    /// Only for time: not all that can be new says so here. The rest is found when the pass closes,
    /// which compares everything.
    fn note_new(&mut self) {
        if self.borrowed_start {
            self.facts.unmet.set();
        }
    }

    /// Record that a value whose type can hold a cycle and reach a function is walked
    /// (`Boxing::cycle_walks`).
    pub(in crate::lower) fn note_cycle_walk(&mut self) {
        self.facts.cycle_walks.set();
    }

    /// Record that a value of type `t` is shared.
    pub(in crate::lower) fn note_share(&mut self, t: TyId) {
        self.facts.shares.insert(t);
        // A shared body's are replayed with the site of the code its dictionary is for (shape/).
        if !self.mentions_ph(t) {
            self.note_share_site(t);
        }
    }

    /// The user code sharing `t` now, if it is the first (`counted_atomic_diagnostics`).
    pub(in crate::lower) fn note_share_site(&mut self, t: TyId) {
        if self.user_site != velt_common::Span::DUMMY {
            self.share_sites.entry(t).or_insert(self.user_site);
        }
    }

    /// Record that values of the object type `t` are compared by identity.
    pub(in crate::lower) fn note_identity(&mut self, t: TyId) {
        // Also for the casts built by copy, which an identity comparison would tell apart
        // (any_cast_lacks.rs).
        self.inst.compared.insert(t);
        // A C struct and a `struct` value (#641) have no identity (same.rs compares their
        // content); a C struct keeps C's layout.
        if self.c_struct(t) || self.value_struct(t) {
            return;
        }
        if self.is_dynamic(t) {
            self.facts.any_write_keys.insert_name("");
        }
        self.facts.identity.insert(t);
    }

    /// Record that member `key` (`None`: one known only at run time, or an element) is written
    /// through `any`: the write must reach the object itself, so an object type converted to
    /// `any` is then one counted object, never a copy (`note_dyn_identity`).
    pub(in crate::lower) fn note_any_write(&mut self, key: Option<&str>) {
        self.note_list_any_write(key);
        let any = self.any_ty();
        self.facts.any_set.set();
        match key {
            Some(key) => {
                self.inst.compared.insert(any);
                self.facts.identity.insert(any);
                self.facts.any_write_keys.insert_name(key);
            }
            None => self.note_identity(any),
        }
    }

    /// Record that a value of type `t` (one of `in_place_parts`) may be changed in place by a
    /// callee while it is borrowed out of an array other references reach.
    pub(in crate::lower) fn note_identity_borrow(&mut self, t: TyId) {
        if self.c_struct(t) || self.value_struct(t) {
            return;
        }
        self.facts.identity_borrows.insert(t);
    }

    /// Record an interface upcast of a `from` value to `to` (upcast.rs).
    pub(in crate::lower) fn note_upcast(&mut self, from: TyId, to: TyId) {
        self.facts.upcasts.insert((from, to));
    }

    /// Is a `from` value converted to `to` anywhere ([`Self::note_upcast`])?
    pub(in crate::lower) fn converts_iface(&self, from: TyId, to: TyId) -> bool {
        self.facts.upcasts.iter().any(|&p| p == (from, to))
    }

    /// Record that values of the interface `iface` are converted to `any` / `unknown`.
    pub(in crate::lower) fn note_dyn_to_any(&mut self, iface: DefId) {
        self.facts.dyn_to_any.insert(iface);
    }

    /// Record that `any` values are compared by identity (see [`Boxing::any_identity`]).
    pub(in crate::lower) fn note_any_identity(&mut self) {
        self.facts.any_identity.set();
    }

    /// Record that function values are compared by identity.
    pub(in crate::lower) fn note_fn_identity(&mut self) {
        self.facts.fn_compared.set();
    }

    /// Record that a function wrapper is made (`Boxing::fn_wrappers`).
    pub(in crate::lower) fn note_fn_wrapper(&mut self) {
        self.facts.fn_wrapper.set();
    }

    /// Record that a rest wrapper is made (`Boxing::rest_wrappers`).
    pub(in crate::lower) fn note_rest_wrapper(&mut self) {
        self.facts.rest_wrapper.set();
    }

    /// Record that a function value is tested for a rest wrapper (`Boxing::rest_wrappers`).
    pub(in crate::lower) fn note_rest_unwrap(&mut self) {
        self.facts.rest_unwrap.set();
    }

    /// A member slot is called (`Boxing::any_members`).
    pub(in crate::lower) fn note_any_member_call(&mut self) {
        self.facts.any_member_call.set();
    }

    /// Record that a record view's source is written through its try-write slot.
    pub(in crate::lower) fn note_any_try_set(&mut self) {
        self.facts.any_try_set.set();
    }

    /// Record that `key in x` is tested on an `any`.
    pub(in crate::lower) fn note_any_has(&mut self) {
        self.facts.any_has.set();
    }

    /// Record that an array whose buffer has an owner is made (`addressArrayOwned`).
    pub(in crate::lower) fn note_array_owner(&mut self) {
        self.facts.array_owners.set();
    }

    /// Record that a property of an `any` is deleted.
    pub(in crate::lower) fn note_any_delete(&mut self) {
        self.facts.any_delete.set();
    }

    /// Record that `Object.keys` of an `any` is listed.
    pub(in crate::lower) fn note_any_keys(&mut self) {
        self.facts.any_keys.set();
    }

    /// A record is read by a key through `any` (`Boxing::any_named_reads`).
    pub(in crate::lower) fn note_any_named_read(&mut self) {
        self.facts.any_named_reads.set();
    }

    /// Record that an `any` is asked `op` (velt/reflect, any_reflect.rs).
    pub(in crate::lower) fn note_any_reflect(&mut self, op: i128) {
        self.facts.any_reflect.set();
        match op {
            any_reflect::OP_INFO => {}
            any_reflect::OP_VALUE => self.facts.reflect_values.set(),
            any_reflect::OP_HOOK => self.facts.reflect_hooks.set(),
            _ => self.facts.reflect_names.set(),
        }
    }

    /// Record that a method named `name` (`""`: any name) is called through `any`.
    pub(in crate::lower) fn note_any_call_key(&mut self, name: &str) {
        self.facts.any_call_keys.insert_name(name);
        if !self.boxing.any_call_keys.peek(name) {
            self.note_new();
        }
    }

    /// Record that the program enters an async context, whose frame words have type `frame`
    /// (`Frame | null`).
    pub(in crate::lower) fn note_contexts(&mut self, frame: TyId) {
        _ = self.facts.contexts.insert(frame);
    }

    /// The type of a frame word when the program enters an async context (see
    /// [`Boxing::contexts`]).
    pub(in crate::lower) fn context_frame_ty(&self) -> Option<TyId> {
        self.boxing.contexts.get()
    }

    /// Record that an `any` is converted to a number.
    pub(in crate::lower) fn note_any_number(&mut self) {
        self.facts.any_number.set();
    }

    /// Record that code calls the member slot `slot` of an `any`.
    pub(in crate::lower) fn note_any_slot(&mut self, slot: i128) {
        match slot {
            any_member::SLOT_APPLY => self.facts.any_applies.set(),
            any_member::SLOT_CALL => self.facts.any_calls.set(),
            any_member::SLOT_INDEX => self.facts.any_indexes.set(),
            _ => {}
        }
    }

    /// Record that code looks for the instantiations of generic class `d` by their tables
    /// (any_subclass.rs).
    pub(in crate::lower) fn note_instances_asked(&mut self, d: DefId) {
        self.facts.instances_asked.insert(d);
    }

    /// Fill `Boxing::class_instances` from the tables this pass built: of a generator class, the
    /// `any` tables only (any_generator.rs `held_generators`), as one made as an interface value
    /// is held by no `any`.
    pub(super) fn close_class_instances(&mut self, next: &mut super::Boxing) {
        if self.facts.instances_asked.is_empty() {
            return;
        }
        let asked = &self.facts.instances_asked;
        let built = (self.facts.vtable_types.iter().copied()).filter(|t| match self.raw_kind(*t) {
            TyKind::Adt(d, _) if asked.contains(d) => {
                !self.is_generator(*d) || self.facts.dyn_types.contains(t)
            }
            _ => false,
        });
        next.class_instances.extend(built);
    }

    /// Record that function type `t` is looked for in values held as `any` (any_same_fn.rs).
    pub(in crate::lower) fn note_fn_asked(&mut self, t: TyId) {
        self.facts.fns_asked.insert(t);
    }

    /// Fill `Boxing::direct_fns` from the tables this pass built.
    pub(super) fn close_direct_fns(&self, next: &mut super::Boxing) {
        let held = &self.facts.dyn_types;
        let asked = self.facts.fns_asked.iter().copied();
        next.direct_fns.extend(asked.filter(|t| held.contains(t)));
    }

    /// Record that the function of overload set type `t` is held as `any`.
    pub(in crate::lower) fn note_set_fn(&mut self, t: TyId) {
        self.facts.set_fns.insert(t);
    }

    /// Do this pass's facts have wrappers, and functions with properties (callable objects, velt_sema
    /// `callables.rs`) and function values held as `any` (`Boxing::callable_anys`)? A function made
    /// from an `any` that holds one with properties is that one, held as `any` again: `"k" in f`
    /// asks it so (velt_sema `expr/fn_keys.rs`).
    pub(super) fn holds_callables(&self) -> bool {
        let callable = |t: &TyId| match self.kind(*t) {
            TyKind::Adt(d, _) => {
                let fields = &self.adt_def(d).fields;
                fields.first().is_some_and(|f| f.name == "#call")
            }
            _ => false,
        };
        let function = |t: &TyId| matches!(self.kind(*t), TyKind::FnPtr { .. });
        let held = &self.facts.dyn_types;
        self.facts.fn_wrapper.get() && held.iter().any(callable) && held.iter().any(function)
    }

    /// Do closures need an identity of their own (see [`Boxing::fn_identity`])?
    pub(in crate::lower) fn fn_identity(&self) -> bool {
        self.boxing.fn_identity.get()
    }

    /// The interface value type `dyn_ty` is compared by identity, and its implementor `t` is an
    /// object type that a conversion would copy: record that `t` must be counted.
    pub(in crate::lower) fn note_dyn_identity(&mut self, dyn_ty: TyId, t: TyId) {
        // A C struct and a `struct` value (#641) have no identity: an `object`, `any` or
        // interface value holds a copy.
        if self.c_struct(t) || self.value_struct(t) {
            return;
        }
        // Once values convert to `object` / `Function` (issue #926), which key collections by
        // identity, every dynamic type holds objects by identity: a value may reach `object`
        // through `any` or `unknown` (`u as object`). So may a write through `any`, for a type
        // that has the key (`const u: unknown = o; (u as any).a = 1`, #6136).
        let identity = self.boxing.identity_dyns.contains(&dyn_ty)
            || (self.is_dynamic(dyn_ty)
                && (self.boxing.any_identity.get()
                    || self.narrow_identity()
                    || record::answer("written_as_any", t, |_| self.written_as_any(t))));
        if !self.copied_object(t) {
            return;
        }
        match identity {
            true => {
                self.facts.identity.insert(t);
                self.facts.shares.insert(t);
            }
            false => self.late.note_identity(dyn_ty, t),
        }
    }

    /// Notes the conversions again that found no identity ([`Self::note_dyn_identity`]) and find
    /// one by `next`, what the pass closed with (late_answers.rs). Were there any?
    pub(in crate::lower) fn late_identities(
        &mut self,
        asked: &std::collections::BTreeSet<(TyId, TyId)>,
        next: &super::Boxing,
    ) -> bool {
        // The answers it asks for, of this question alone: how values are held stays.
        let mut then = (
            next.identity_dyns.clone(),
            next.any_identity,
            next.any_write_keys.clone(),
        );
        self.swap_identity_answers(&mut then);
        let mut turned = false;
        for &(dyn_ty, t) in asked {
            if !self.facts.identity.contains(&t) {
                self.note_dyn_identity(dyn_ty, t);
                turned |= self.facts.identity.contains(&t);
            }
        }
        self.swap_identity_answers(&mut then);
        turned
    }

    fn swap_identity_answers(&mut self, then: &mut IdentityAnswers) {
        std::mem::swap(&mut self.boxing.identity_dyns, &mut then.0);
        std::mem::swap(&mut self.boxing.any_identity, &mut then.1);
        std::mem::swap(&mut self.boxing.any_write_keys, &mut then.2);
    }

    /// May a write through `any` (`Boxing::any_write_keys`) change a value of the object type `t`
    /// itself? (An object in it is written through an `any` made of that one, which is counted.)
    pub(in crate::lower) fn written_as_any(&mut self, t: TyId) -> bool {
        if self.boxing.any_write_keys.is_empty() {
            return false;
        }
        // An object that keeps the keys its type lacks takes any (extra_keys.rs).
        let extras = self.extras_part(t).is_some();
        let keys = &self.boxing.any_write_keys;
        // A placeholder stands for types with other fields.
        if extras || keys.contains("") || self.mentions_ph(t) {
            return true;
        }
        match self.kind(t) {
            TyKind::Array(_) => keys.contains("length"),
            TyKind::Adt(d, _) => {
                let field = match self.hir.def(d) {
                    hir::Def::Adt(a) => a.fields.iter().any(|f| keys.contains(&f.name)),
                    _ => false,
                };
                let members = (self.hir.dyn_members().as_ref()).and_then(|m| m.get(&d));
                field || members.is_some_and(|ms| ms.iter().any(|m| keys.contains(&m.name)))
            }
            _ => false,
        }
    }

    /// Do values convert to `object` or `Function`?
    pub(in crate::lower) fn narrow_identity(&self) -> bool {
        record::answer("narrow_identity", (), |o| {
            (self.boxing.identity_dyns.all(o)).any(|d| self.is_narrow_dynamic(*d))
        })
    }

    /// Is what is being built thrown away? The pass met a shared type that isn't counted yet, so
    /// another pass follows, and the functions built from here on only tell their facts: a body is
    /// its calls alone, which `close_boxing` follows (tuples.rs), and a poll function's state holds
    /// its inputs alone (async_fn/spill).
    pub(in crate::lower) fn sketches(&self) -> bool {
        self.may_sketch && self.facts.unmet.peek()
    }

    /// Record a borrow of a `value`-typed place reached through a `container`-typed value.
    pub(in crate::lower) fn note_projection(&mut self, container: TyId, value: TyId) {
        self.facts.projections.insert((container, value));
        self.note_share_site(value);
    }

    /// Record that a part of type `value` is moved out of a value of type `container`.
    pub(in crate::lower) fn note_part_out(&mut self, container: TyId, value: TyId) {
        self.facts.parts_out.insert((container, value));
    }

    /// Does a value of `t` carry a reference count?
    pub(in crate::lower) fn counted(&self, t: TyId) -> bool {
        self.counted_in(&self.boxing, t)
    }

    /// Are references to values of `t` provably unique while a call borrows them (no other
    /// owner can reach the value: it is neither counted nor borrowed inside a counted object)?
    /// Only then may a param of type `t` be `noalias` (vir.rs invariant 9). Never in code that
    /// types of one shape share (shape/): which of them are borrowed so may change until a pass is
    /// complete, and would choose the body.
    pub(in crate::lower) fn unique_refs(&mut self, t: TyId) -> bool {
        if self.mentions_ph(t) {
            return false;
        }
        let unique = !self.counted(t) && !self.boxing.interior.contains(&t);
        if unique {
            self.late.note(|| No::Interior(t));
            self.note_reader(About::Unique(t));
        }
        unique
    }

    /// Errors for the `Atomic<T>` types something shares: generic code instantiated with one
    /// (`xs.slice()` of an `Atomic<u64>[]`, a `Map` of them), which sema's check of shares
    /// (`atomic_copies`) cannot see. A counted `Atomic` would be a box, not the word in place
    /// every program's atomics rely on (docs/internals/design/atomics.md). Each is reported at
    /// the user code that first shared it, or the value holding it (`note_share_site`): the
    /// call of the generic code, never the standard library's code itself.
    pub(in crate::lower) fn counted_atomic_diagnostics(&self) -> Vec<velt_common::Diagnostic> {
        let mut found: Vec<(velt_common::Span, String)> = (self.boxing.boxes.all(record::between()))
            .filter(|&&t| matches!(self.kind(t), TyKind::Adt(d, _) if crate::lower::atomic::is_atomic(self, d)))
            .map(|&t| {
                let from = self.share_from.get(&t).copied().unwrap_or(t);
                let site = (self.share_sites.get(&from))
                    .or_else(|| self.share_sites.get(&t))
                    .copied()
                    .unwrap_or_default();
                (site, self.atomic_name(t))
            })
            .collect();
        found.sort_by(|a, b| (a.0.file, a.0.lo, &a.1).cmp(&(b.0.file, b.0.lo, &b.1)));
        found.into_iter().map(|(site, n)| {
            velt_common::Diagnostic::error(
                format!("an `{n}` cannot be copied or shared, but the generic code called here shares one"),
                site,
            )
            .with_note("a generic function or method that shares its values (`slice`, `filter`, `concat`, a `Map` of them) was called with `Atomic`s; keep them in place and read them with `.load()`")
        }).collect()
    }

    /// A `Mutex` or an `RwLock` the program shares by value (`const q = m`, a copy for a generic
    /// function), which would make it a second lock. Each is reported at the user code that first
    /// shared it, or the value holding it.
    pub(in crate::lower) fn counted_lock_diagnostics(&self) -> Vec<velt_common::Diagnostic> {
        let mut found: Vec<(velt_common::Span, String)> = (self.shared_locks.iter())
            .map(|&t| {
                let from = self.share_from.get(&t).copied().unwrap_or(t);
                let site = (self.share_sites.get(&from))
                    .or_else(|| self.share_sites.get(&t))
                    .copied()
                    .unwrap_or_default();
                (site, self.type_name(t))
            })
            .collect();
        found.sort_by(|a, b| (a.0.file, a.0.lo, &a.1).cmp(&(b.0.file, b.0.lo, &b.1)));
        found.dedup();
        found
            .into_iter()
            .map(|(site, n)| {
                velt_common::Diagnostic::error(
                    format!("this shares a `{n}` held by value, which would make it a second lock"),
                    site,
                )
                .with_note(format!(
                    "use the variable holding it in place, or share the lock itself: `shared(new {n}(…))`"
                ))
            })
            .collect()
    }

    /// `Atomic<u64>` for the type `t` of an `Atomic`.
    fn atomic_name(&self, t: TyId) -> String {
        let arg = match self.kind(t) {
            TyKind::Adt(_, args) => args.first().map(|&a| match self.kind(a) {
                TyKind::Int(i) => format!("{i:?}").to_lowercase(),
                TyKind::Bool => "bool".to_string(),
                _ => self.type_name(a),
            }),
            _ => None,
        };
        match arg {
            Some(a) => format!("Atomic<{a}>"),
            None => self.type_name(t),
        }
    }

    /// Display names of the counted types (`VELT_DEBUG_COUNTED=1`, bench/rc_stats.ps1).
    pub(in crate::lower) fn counted_names(&self) -> Vec<String> {
        let mut out: Vec<String> = (self.names_of(&self.boxing).into_iter())
            .flat_map(|(kind, names)| {
                names.into_iter().filter_map(move |n| match kind {
                    "classes" => Some(format!("class {n}")),
                    "types" => Some(n),
                    "recursive" => Some(format!("{n} (recursive)")),
                    "inside" | "moved" => Some(format!("{kind} {n}")),
                    _ => None,
                })
            })
            .collect();
        out.sort();
        out
    }

    /// What `next` has that `before` lacks, by kind: how many, and the first [`SHOWN`] by name
    /// (`VELT_LOWER_PROFILE`).
    pub(in crate::lower) fn found_names(
        &self,
        before: &super::Boxing,
        next: &super::Boxing,
    ) -> Vec<String> {
        const SHOWN: usize = 20;
        let before = self.names_of(before);
        let mut out = vec![];
        for ((kind, names), (_, had)) in self.names_of(next).into_iter().zip(before) {
            let mut found: Vec<_> = names.into_iter().filter(|n| !had.contains(n)).collect();
            if found.is_empty() {
                continue;
            }
            found.sort();
            let n = found.len();
            found.truncate(SHOWN);
            let more = if n > SHOWN { ", ..." } else { "" };
            out.push(format!("{n} {kind}: {}{more}", found.join(", ")));
        }
        out
    }

    /// The closures of `Boxing::env_traced`, each at the function type it is made at.
    fn env_names(&self, envs: &super::EnvTraced) -> Vec<String> {
        let of = |(key, made): (&super::CycleKey, &Vec<(DefId, Vec<TyId>)>)| {
            let at: Vec<String> = key.tys().iter().map(|&t| self.type_name(t)).collect();
            let name = |(d, targs): &(DefId, Vec<TyId>)| {
                let name = crate::lower::closure::closure_name(self.hir, *d);
                format!(
                    "{} at ({})",
                    self.instance_symbol(&name, targs),
                    at.join(", ")
                )
            };
            made.iter().map(name).collect::<Vec<_>>()
        };
        envs.iter().flat_map(of).collect()
    }

    /// The counted types of `boxing`, those borrowed inside one, those a transfer copies, the
    /// members' names called and written through `any` and the closures traced, by name.
    fn names_of(&self, boxing: &super::Boxing) -> [(&'static str, Vec<String>); 9] {
        let o = record::between();
        let class = |d: &DefId| match self.hir.def(*d) {
            velt_sema::hir::Def::Adt(a) => a.name.to_string(),
            _ => "?".into(),
        };
        // With U+0001 in front: used in std (`Cx::std_used`).
        let name = |n: &String| n.replace('\u{1}', "std ");
        [
            ("classes", boxing.roots.all(o).map(class).collect()),
            (
                "types",
                (boxing.boxes.all(o)).map(|&t| self.type_name(t)).collect(),
            ),
            ("recursive", boxing.recursive.all(o).map(class).collect()),
            (
                "inside",
                (boxing.interior.all(o))
                    .map(|&t| self.type_name(t))
                    .collect(),
            ),
            (
                "moved",
                (boxing.transferred.all(o))
                    .map(|&t| self.type_name(t))
                    .collect(),
            ),
            (
                "compared",
                (boxing.identity_dyns.all(o))
                    .map(|&t| self.type_key(t))
                    .collect(),
            ),
            ("called", boxing.any_call_keys.all(o).map(name).collect()),
            ("written", boxing.any_write_keys.all(o).map(name).collect()),
            ("closures", self.env_names(boxing.env_traced.whole(o))),
        ]
    }
}
