//! A program whose types from some number on are numbered as in another table: a reload of `velt dev`
//! numbers the types its edit makes after the kept check's, where the table of the kept lowering
//! has lowering's own (velt_vir `lower/kept.rs`).

use std::hash::Hash;

use super::{Def, DefId, FnWrapped, FreshClosure, HashMap, Program, TyId, TyKind, TyTable};
use crate::visit;

impl TyKind {
    /// Applies `m` to each type this one is made of.
    fn map_parts(&mut self, m: &mut dyn FnMut(TyId) -> TyId) {
        match self {
            TyKind::Adt(_, ts) | TyKind::Dyn(_, ts) | TyKind::Tuple(ts) | TyKind::Op(_, ts) => {
                ts.iter_mut().for_each(|t| *t = m(*t))
            }
            TyKind::Array(t) | TyKind::Option(t, _) | TyKind::Shared(t) | TyKind::Ptr(t) => {
                *t = m(*t)
            }
            TyKind::Map(a, b) | TyKind::Result(a, b) | TyKind::Promise(a, b) => {
                (*a, *b) = (m(*a), m(*b))
            }
            TyKind::FnPtr {
                params,
                ret,
                throws,
                rest: _,
            } => {
                params.iter_mut().for_each(|t| *t = m(*t));
                (*ret, *throws) = (m(*ret), m(*throws));
            }
            TyKind::Int(_)
            | TyKind::Float(_)
            | TyKind::Bool
            | TyKind::Str
            | TyKind::Unit
            | TyKind::Never
            | TyKind::Error
            | TyKind::Closure(_)
            | TyKind::Param(_)
            | TyKind::Literal(_)
            | TyKind::Symbol
            | TyKind::Simd(_) => {}
        }
    }
}

impl Def {
    /// Applies `m` to every type of the definition and of its code.
    fn map_types(&mut self, m: &mut dyn FnMut(TyId) -> TyId) {
        match self {
            Def::Fn(f) => {
                f.params.iter_mut().for_each(|p| p.ty = m(p.ty));
                f.ret = m(f.ret);
                f.self_ty = f.self_ty.map(&mut *m);
                f.throws = f.throws.map(&mut *m);
                f.body.locals.iter_mut().for_each(|l| l.ty = m(l.ty));
                visit::map_block_types(&mut f.body.block, m);
            }
            Def::ExternFn(f) => {
                f.params.iter_mut().for_each(|p| *p = m(*p));
                f.ret = m(f.ret);
            }
            Def::Adt(a) => {
                a.fields.iter_mut().for_each(|f| f.ty = m(f.ty));
                a.inits_mut().for_each(|e| visit::map_expr_types(e, m));
                a.base = a.base.map(&mut *m);
            }
            Def::Enum(e) => {
                let payloads = e.variants.iter_mut().flat_map(|v| &mut v.payload);
                payloads.for_each(|p| *p = m(*p));
            }
            Def::Global(g) => {
                g.ty = m(g.ty);
                visit::map_expr_types(&mut g.init, m);
            }
            Def::Interface(i) => {
                i.fields.iter_mut().for_each(|f| f.ty = m(f.ty));
                (i.methods.iter_mut()).for_each(|f| f.throws = f.throws.map(&mut *m));
            }
            Def::Absent => {}
        }
    }
}

impl Program {
    /// Numbers the types from `from` on as `into` does, a table with the same types before `from`,
    /// which gets those it lacks. `edited`: the definitions that may name one of them (`None`: any
    /// may), ascending. Refused, and the program left as it was, where a type is made of one after it.
    pub fn move_types(
        &mut self,
        from: usize,
        into: &mut TyTable,
        edited: Option<&[DefId]>,
    ) -> Result<(), String> {
        let mut moved: Vec<TyId> = Vec::with_capacity(self.types.len().saturating_sub(from));
        for i in from..self.types.len() {
            let mut kind = self.types.kind(TyId(i as u32)).clone();
            let mut unknown = false;
            kind.map_parts(&mut |t| match (t.0 as usize).checked_sub(from) {
                None => t,
                Some(at) => moved.get(at).copied().unwrap_or_else(|| {
                    unknown = true;
                    t
                }),
            });
            if unknown {
                return Err("a type is made of one numbered after it".into());
            }
            moved.push(into.intern(kind));
        }
        let mut m = |t: TyId| match (t.0 as usize).checked_sub(from) {
            None => t,
            Some(at) => moved[at],
        };
        match edited {
            Some(edited) => {
                #[cfg(debug_assertions)]
                self.assert_named_in(from, edited);
                for d in edited {
                    self.defs[d.0 as usize].map_types(&mut m);
                }
            }
            None => self.defs.iter_mut().for_each(|d| d.map_types(&mut m)),
        }
        self.map_tables(&mut m);
        self.types.one_error = self.types.one_error.map(m);
        self.types.go_on_as(from, into);
        Ok(())
    }

    /// No definition but `edited` names a type from `from` on.
    #[cfg(debug_assertions)]
    fn assert_named_in(&self, from: usize, edited: &[DefId]) {
        for (i, d) in self.defs.iter().enumerate() {
            if edited.binary_search(&DefId(i as u32)).is_err() {
                d.clone().map_types(&mut |t| {
                    assert!(
                        (t.0 as usize) < from,
                        "ICE: definition {i}, which no edit touched, names a new type"
                    );
                    t
                });
            }
        }
    }

    /// Applies `m` to the types in the program's tables. (Each field is named here, so that a new one
    /// is looked at.)
    fn map_tables(&mut self, m: &mut dyn FnMut(TyId) -> TyId) {
        let Program {
            types: _,
            defs: _,
            impls,
            anon_shapes,
            union_shapes,
            counted_objects,
            module_state,
            type_ops,
            dyn_members,
            type_names,
            fresh_closures,
            fn_wrappers,
            extra_sources,
            any_rejecting,
            extension_impls,
            dyn_bounds,
            object_views,
            generated,
            entry: _,
            assigned_objects: _,
            unset_fields: _,
            kept_closures: _,
            freezable: _,
            disposed_explicitly: _,
            changes_held: _,
            closure_changes: _,
            own_object_changes: _,
            runs_code: _,
            code_written: _,
            code_writes_values: _,
            weak_crossed: _,
            glue_bodies: _,
            null_proto_records: _,
            void_members_kept: _,
            record_fills: _,
            fn_shapes: _,
            any_impl: _,
            unknown: _,
            object: _,
            function: _,
            super_calls: _,
            array_methods_open: _,
            any_call_names: _,
            generator_throw: _,
            nothing_slots: _,
            any_calls_throw: _,
            throwing_ops: _,
            refusals_caught: _,
            proxy_field_errors: _,
            any_generators: _,
            any_generator_casts: _,
            closes_delegates: _,
            gives_cause: _,
            upcasts: _,
            upcast_impls: _,
            cpu_targets: _,
            generic_dyn_methods: _,
            arg_free_generic_fns: _,
            added_keys: _,
            extra_keys: _,
            source_members: _,
            symbol_members: _,
            lock_free_callbacks: _,
            gpu_code: _,
            unchecked: _,
            entries: _,
            entry_facts: _,
            hooks_demanded: _,
            live: _,
            any_fn_views: _,
            decorators: _,
            c_exports: _,
            c_callbacks: _,
            key_orders: _,
            literal_orders: _,
            arrow_defaults: _,
        } = self;
        for i in impls {
            i.ty = m(i.ty);
            i.iface_args.iter_mut().for_each(|t| *t = m(*t));
        }
        map_keys(anon_shapes, |shape| {
            shape.iter_mut().for_each(|(_, t, _, _)| *t = m(*t))
        });
        map_keys(union_shapes, |members| {
            members.iter_mut().for_each(|t| *t = m(*t))
        });
        for list in [counted_objects, extra_sources, any_rejecting] {
            list.iter_mut().for_each(|t| *t = m(*t));
        }
        if let Some(s) = module_state {
            s.ty = m(s.ty);
        }
        map_keys(type_ops, |t| *t = m(*t));
        type_ops.values_mut().for_each(|t| *t = m(*t));
        let members = dyn_members
            .iter_mut()
            .flat_map(|d| d.values_mut())
            .flatten();
        members.for_each(|d| d.owner = m(d.owner));
        map_keys(type_names, |t| *t = m(*t));
        for c in fresh_closures.values_mut() {
            match c {
                FreshClosure::New(t) | FreshClosure::Several(t) => *t = m(*t),
                FreshClosure::Converts { from, to } => (*from, *to) = (m(*from), m(*to)),
            }
        }
        for w in fn_wrappers.values_mut() {
            match w {
                FnWrapped::Fn(_, ts) | FnWrapped::HiddenFn(_, ts, _) => {
                    ts.iter_mut().for_each(|t| *t = m(*t))
                }
                FnWrapped::Local(_)
                | FnWrapped::Rest(_)
                | FnWrapped::Hidden(_)
                | FnWrapped::Entry(_)
                | FnWrapped::HiddenLocal(..) => {}
            }
        }
        for b in extension_impls.values_mut().flatten() {
            b.args.iter_mut().for_each(|t| *t = m(*t));
        }
        for (_, ts) in dyn_bounds.values_mut().flatten() {
            ts.iter_mut().for_each(|t| *t = m(*t));
        }
        let views = object_views;
        for (a, b) in &mut views.pairs {
            (*a, *b) = (m(*a), m(*b));
        }
        for (a, b, _) in &mut views.tested {
            (*a, *b) = (m(*a), m(*b));
        }
        views.uncopied.iter_mut().for_each(|t| *t = m(*t));
        map_keys(generated, |(_, ts)| ts.iter_mut().for_each(|t| *t = m(*t)));
    }
}

/// Applies `m` to the keys of `table`.
fn map_keys<K: Eq + Hash, V>(table: &mut HashMap<K, V>, mut m: impl FnMut(&mut K)) {
    let old = std::mem::take(table);
    table.extend(old.into_iter().map(|(mut k, v)| {
        m(&mut k);
        (k, v)
    }));
}

impl TyTable {
    /// Makes the types from number `from` on those of `other`, which has the same ones before it.
    fn go_on_as(&mut self, from: usize, other: &TyTable) {
        for i in from..self.kinds.len() {
            let id = TyId(i as u32);
            if self.map.get(&self.kinds[i]) == Some(&id) {
                self.map.remove(&self.kinds[i]);
            }
        }
        self.kinds.truncate(from);
        self.mentions.truncate(from);
        for i in from..other.kinds.len() {
            let (id, kind) = (TyId(i as u32), &other.kinds[i]);
            self.kinds.push(kind.clone());
            self.mentions.push(other.mentions[i]);
            if other.map.get(kind) == Some(&id) {
                self.map.insert(kind.clone(), id);
            }
        }
    }

    /// The first number from which on the two tables have other types, or `len` when their first
    /// `len` are the same.
    pub fn same_until(&self, other: &TyTable, len: usize) -> usize {
        let len = len.min(self.len()).min(other.len());
        let same = self.kinds[..len].iter().zip(&other.kinds[..len]);
        same.take_while(|(a, b)| a == b).count()
    }
}
