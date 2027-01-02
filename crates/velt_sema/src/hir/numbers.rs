//! Other numbers for a finished program's definitions and types: a reload gives its program those
//! of the version before (`crate::kept_numbers`). [`Numbers`] is written for every HIR type by the lists of
//! fields it is saved by (`units/codec/hir.rs`), so a field that holds a number can't be left out.

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::{FileId, Span};

use super::*;

/// The new number of each definition, type and implementation (`Program::impls`), by its number.
#[derive(Clone, Debug, Default)]
pub struct NewNumbers {
    pub defs: Vec<DefId>,
    pub types: Vec<TyId>,
    pub impls: Vec<u32>,
}

impl NewNumbers {
    fn of_impl(&self, i: u32) -> u32 {
        self.impls.get(i as usize).copied().unwrap_or(i)
    }
}

pub(crate) trait Numbers {
    fn number(&mut self, to: &NewNumbers);
}

/// [`Numbers`] beside `Codec`, for the same lists.
macro_rules! numbered_structs {
    ($($ty:ident { $($f:ident),* $(,)? })*) => {$(
        impl $crate::hir::numbers::Numbers for $ty {
            fn number(&mut self, to: &$crate::hir::numbers::NewNumbers) {
                let $ty { $($f),* } = self;
                $($crate::hir::numbers::Numbers::number($f, to);)*
            }
        }
    )*};
}

macro_rules! numbered_enums {
    ($($(@$fielded:ident)? $ty:ident {
        $($tag:literal => $v:ident $(( $($t:ident),* ))? $({ $($f:ident),* })?),* $(,)?
    })*) => {$(
        impl $crate::hir::numbers::Numbers for $ty {
            #[allow(unused_variables)]
            fn number(&mut self, to: &$crate::hir::numbers::NewNumbers) {
                match self {
                    $($ty::$v $(( $($t),* ))? $({ $($f),* })? => {
                        $($($crate::hir::numbers::Numbers::number($t, to);)*)?
                        $($($crate::hir::numbers::Numbers::number($f, to);)*)?
                    })*
                }
            }
        }
    )*};
}
pub(crate) use {numbered_enums, numbered_structs};

impl Numbers for DefId {
    #[inline]
    fn number(&mut self, to: &NewNumbers) {
        *self = to.defs.get(self.0 as usize).copied().unwrap_or(*self);
    }
}

impl Numbers for TyId {
    #[inline]
    fn number(&mut self, to: &NewNumbers) {
        *self = to.types.get(self.0 as usize).copied().unwrap_or(*self);
    }
}

/// What holds no number of a definition or type.
macro_rules! none {
    ($($t:ty),* $(,)?) => {$(
        impl Numbers for $t {
            #[inline]
            fn number(&mut self, _: &NewNumbers) {}
        }
    )*};
}
none!(
    bool,
    u8,
    u16,
    u32,
    u64,
    i64,
    u128,
    i128,
    U128,
    f64,
    usize,
    String,
    std::rc::Rc<str>,
    Box<str>,
    Span,
    FileId,
    LocalId,
    CpuTargets,
    ThisUse,
    Entry,
    [u8; 16],
);

/// Gives the types among the numbers of `order`, which are at `types`, theirs.
fn plan(order: &mut [u32], types: Vec<usize>, to: &NewNumbers) {
    for i in types {
        let mut d = DefId(order[i]);
        d.number(to);
        order[i] = d.0;
    }
}

impl Numbers for spread_lit::Plan {
    fn number(&mut self, to: &NewNumbers) {
        let types = crate::key_order::plan_types(self);
        plan(&mut self.0, types, to);
    }
}

impl Numbers for Expr {
    fn number(&mut self, to: &NewNumbers) {
        let Expr { kind, ty, span: _ } = self;
        // The one place in code that names an implementation by its number.
        if let ExprKind::ToDyn { impl_index, .. } = kind {
            *impl_index = to.of_impl(*impl_index);
        }
        kind.number(to);
        ty.number(to);
    }
}

impl Numbers for ObjectViews {
    fn number(&mut self, to: &NewNumbers) {
        let ObjectViews {
            pairs,
            tested,
            proxied_tags,
            casts: _,
            getters,
            uncopied,
            unkept,
            walked,
            extended,
            anywhere: _,
            strings: _,
        } = self;
        for l in [pairs, unkept] {
            list(l, to);
        }
        for l in [getters, extended] {
            list(l, to);
        }
        list(tested, to);
        list(proxied_tags, to);
        list(uncopied, to);
        list(walked, to);
    }
}

impl<T: Numbers> Numbers for Option<T> {
    fn number(&mut self, to: &NewNumbers) {
        self.iter_mut().for_each(|x| x.number(to));
    }
}

impl<T: Numbers> Numbers for Box<T> {
    fn number(&mut self, to: &NewNumbers) {
        (**self).number(to);
    }
}

impl<T: Numbers> Numbers for Vec<T> {
    fn number(&mut self, to: &NewNumbers) {
        self.iter_mut().for_each(|x| x.number(to));
    }
}

impl<T: Numbers> Numbers for Few<T> {
    fn number(&mut self, to: &NewNumbers) {
        self.iter_mut().for_each(|x| x.number(to));
    }
}

macro_rules! number_tuples {
    ($(($($t:ident),*))*) => {$(
        impl<$($t: Numbers),*> Numbers for ($($t),*) {
            #[allow(non_snake_case)]
            fn number(&mut self, to: &NewNumbers) {
                let ($($t),*) = self;
                $($t.number(to);)*
            }
        }
    )*};
}
number_tuples!((A, B)(A, B, C)(A, B, C, D));

impl<K: Numbers + std::hash::Hash + Eq, V: Numbers> Numbers for FxHashMap<K, V> {
    fn number(&mut self, to: &NewNumbers) {
        let numbered = |(mut k, mut v): (K, V)| {
            k.number(to);
            v.number(to);
            (k, v)
        };
        *self = std::mem::take(self).into_iter().map(numbered).collect();
    }
}

impl<K: Numbers + std::hash::Hash + Eq> Numbers for FxHashSet<K> {
    fn number(&mut self, to: &NewNumbers) {
        let numbered = |mut k: K| {
            k.number(to);
            k
        };
        *self = std::mem::take(self).into_iter().map(numbered).collect();
    }
}

/// `impls` in the places `to` gives them, and `before`'s where nothing gets one.
fn placed_impls(impls: Vec<ImplDef>, to: &NewNumbers, before: &[ImplDef]) -> Vec<ImplDef> {
    if to.impls.is_empty() {
        return impls;
    }
    let len = impls.len().max(before.len());
    let mut out: Vec<Option<ImplDef>> = (0..len).map(|i| before.get(i).cloned()).collect();
    for (i, imp) in impls.into_iter().enumerate() {
        let at = to.of_impl(i as u32) as usize;
        if at >= out.len() {
            out.resize(at + 1, None);
        }
        out[at] = Some(imp);
    }
    out.into_iter().flatten().collect()
}

/// A list of the program that may be one kept in order: it is in order then, too.
fn list<T: Numbers + Ord>(list: &mut Vec<T>, to: &NewNumbers) {
    let sorted = list.is_sorted();
    list.number(to);
    if sorted {
        list.sort_unstable();
    }
}

impl Program {
    /// Gives every definition and type the number `to` says; `len`: how many places there are for each
    /// then. A place that nothing gets is what it is in `before`, which nothing in the program names: a type of
    /// it may still be known to who lowered `before`. A function's is empty ([`Def::Absent`]).
    pub(crate) fn number(
        &mut self,
        to: &NewNumbers,
        len: (usize, usize),
        (before, kept): (&Program, &TyTable),
    ) {
        let Program {
            types,
            defs,
            entry,
            impls,
            anon_shapes,
            union_shapes,
            union_templates,
            counted_objects,
            assigned_objects,
            unset_fields,
            kept_closures,
            freezable,
            disposed_explicitly,
            changes_held,
            closure_changes,
            own_object_changes: _,
            runs_code,
            code_written,
            code_writes_values: _,
            weak_crossed,
            glue_bodies,
            null_proto_records: _,
            void_members_kept: _,
            record_fills: _,
            fn_shapes,
            module_state,
            type_ops,
            any_impl,
            unknown,
            object,
            function,
            throwing_ops: _,
            tested_reads: _,
            super_calls: _,
            dyn_members,
            array_methods_open: _,
            any_call_names: _,
            read_first: _,
            std_noted: _,
            generator_throw: _,
            nothing_slots: _,
            any_calls_throw: _,
            refusals_caught: _,
            proxy_field_errors: _,
            any_generators: _,
            any_generator_casts: _,
            closes_delegates: _,
            gives_cause: _,
            upcasts,
            upcast_impls,
            cpu_targets,
            type_names,
            generic_dyn_methods: _,
            arg_free_generic_fns,
            fresh_closures,
            fn_wrappers,
            added_keys: _,
            extra_keys,
            whole_copies,
            extra_sources,
            any_rejecting,
            any_held,
            source_members,
            symbol_members,
            extension_impls,
            dyn_bounds,
            lock_free_callbacks,
            ends_uncaught,
            viewless_callbacks,
            gpu_code: _,
            unchecked,
            named_errors,
            entries,
            entry_facts: _,
            hooks_demanded: _,
            live,
            any_fn_views,
            object_views,
            generated,
            decorators,
            c_exports,
            c_callbacks: _,
            key_orders,
            literal_orders,
            arrow_defaults,
        } = self;
        types.number(to, len, kept);
        defs.present_mut().for_each(|(_, d)| d.number(to));
        let left = |i: usize| match before.defs.get(i) {
            Some(d) if !matches!(d, Def::Fn(_)) => d.clone(),
            _ => Def::Absent,
        };
        *defs = std::mem::take(defs).placed(&to.defs, len.0, &before.defs, left);
        for d in [entry, unknown, object, function] {
            d.number(to);
        }
        impls.number(to);
        // One that is gone stays in its place (`crate::kept_numbers` asks that all it names does).
        *impls = placed_impls(std::mem::take(impls), to, &before.impls);
        if let Some(i) = any_impl {
            *i = to.of_impl(*i);
        }
        *upcast_impls = (std::mem::take(upcast_impls).into_iter())
            .map(|(i, js)| (to.of_impl(i), js.iter().map(|&j| to.of_impl(j)).collect()))
            .collect();
        anon_shapes.number(to);
        union_shapes.number(to);
        // Looked up by the members in the order of their numbers (`anon::concrete_unions`), which are others now.
        *union_shapes = (std::mem::take(union_shapes).into_iter())
            .map(|(mut members, d)| {
                members.sort_unstable_by_key(|t| t.0);
                (members, d)
            })
            .collect();
        // By a template's own number.
        union_templates.values_mut().for_each(|d| d.number(to));
        for l in [counted_objects, extra_sources, any_rejecting] {
            list(l, to);
        }
        if let Some(l) = any_held {
            list(l, to);
        }
        for l in [extra_keys, any_fn_views] {
            list(l, to);
        }
        for s in [
            assigned_objects,
            kept_closures,
            freezable,
            disposed_explicitly,
            changes_held,
            runs_code,
            code_written,
            weak_crossed,
            glue_bodies,
            arg_free_generic_fns,
            lock_free_callbacks,
            ends_uncaught,
            viewless_callbacks,
            unchecked,
        ] {
            s.number(to);
        }
        live.number(to);
        unset_fields.number(to);
        closure_changes.number(to);
        fn_shapes.values_mut().for_each(|s| s.number(to));
        if let Some(m) = module_state {
            let ModuleState {
                ty,
                slots,
                keys: _,
                gone: _,
                deferred: _,
                process: _,
                fns,
            } = m;
            ty.number(to);
            slots.number(to);
            list(fns, to);
        }
        type_ops.number(to);
        dyn_members.number(to);
        upcasts.number(to);
        cpu_targets.number(to);
        type_names.number(to);
        fresh_closures.number(to);
        fn_wrappers.number(to);
        whole_copies.number(to);
        list(source_members, to);
        symbol_members.number(to);
        *extension_impls = (std::mem::take(extension_impls).into_iter())
            .map(|(i, mut bounds)| {
                bounds.number(to);
                (to.of_impl(i), bounds)
            })
            .collect();
        dyn_bounds.number(to);
        named_errors.number(to);
        entries.number(to);
        object_views.number(to);
        generated.number(to);
        decorators.number(to);
        c_exports.number(to);
        // As `list`, of what it is before the plans in it have their numbers.
        let in_order = key_orders.is_sorted();
        let orders = key_orders.iter_mut().map(|(_, o)| o);
        for o in orders.chain(literal_orders.iter_mut().map(|(_, o)| o)) {
            let types = crate::key_order::order_types(o);
            plan(o, types, to);
        }
        key_orders.number(to);
        if in_order {
            key_orders.sort_unstable();
        }
        arrow_defaults.number(to);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A union is found by its members in the order of their numbers. New numbers put a type of the version
    /// before in front of a new one that had the smaller number, and back.
    #[test]
    fn a_union_is_found_by_its_members_in_order_of_their_new_numbers() {
        let mut p = Program::default();
        p.union_shapes.insert(vec![TyId(1), TyId(2)], DefId(0));
        let give = |p: &mut Program, types: [u32; 5]| {
            let to = NewNumbers {
                defs: vec![],
                types: types.map(TyId).to_vec(),
                impls: vec![],
            };
            p.number(&to, (0, 5), (&Program::default(), &TyTable::default()));
            p.union_shapes.keys().next().cloned().expect("the union")
        };
        assert_eq!(give(&mut p, [0, 4, 2, 3, 1]), [TyId(2), TyId(4)]);
        assert_eq!(give(&mut p, [0, 4, 2, 3, 1]), [TyId(1), TyId(2)]);
        // As they are.
        assert_eq!(give(&mut p, [0, 1, 2, 3, 4]), [TyId(1), TyId(2)]);
    }

    /// The type arguments of a call and of a value of a generic type.
    #[test]
    fn a_short_list_gets_the_new_numbers() {
        let to = NewNumbers {
            defs: vec![],
            types: vec![TyId(0), TyId(4)],
            impls: vec![],
        };
        let mut args = Few::from(vec![TyId(1), TyId(0), TyId(7)]);
        args.number(&to);
        assert_eq!(args[..], [TyId(4), TyId(0), TyId(7)]);
    }

    /// The types in a spread's plan are numbers among others, which stay.
    #[test]
    fn a_plan_has_the_new_numbers_of_its_types() {
        use crate::key_order::{PLAN_SOURCE, SPREAD_PLAN};
        let to = NewNumbers {
            defs: [0, 5, 4].map(DefId).to_vec(),
            types: vec![],
            impls: vec![],
        };
        let (was, now) = (
            vec![1, PLAN_SOURCE, 1, 1, 1, 2, 1, 1, 1, 1],
            vec![1, PLAN_SOURCE, 5, 1, 1, 4, 1, 1, 1, 1],
        );
        let mut plan = spread_lit::Plan(was.clone());
        plan.number(&to);
        assert_eq!(plan.0, now);
        let marked = |p: &[u32]| [&[SPREAD_PLAN], p].concat();
        let of = |n: usize| {
            let mut p = Program::default();
            (0..n).for_each(|_| p.defs.push(Def::Absent));
            p
        };
        let mut p = of(3);
        p.key_orders = vec![(DefId(2), marked(&was)), (DefId(2), was.clone())];
        p.literal_orders = vec![(Span::DUMMY, marked(&was)), (Span::DUMMY, was.clone())];
        p.number(&to, (6, 0), (&of(6), &TyTable::default()));
        assert_eq!(
            p.key_orders,
            [(DefId(4), marked(&now)), (DefId(4), was.clone())]
        );
        assert_eq!(
            p.literal_orders,
            [(Span::DUMMY, marked(&now)), (Span::DUMMY, was)]
        );
    }

    /// Two plans of one type, told apart by a type in them that comes in the other order then.
    #[test]
    fn plans_in_order_are_in_order_by_their_new_numbers() {
        use crate::key_order::{PLAN_SOURCE, SPREAD_PLAN};
        let plan = |of: u32| vec![SPREAD_PLAN, PLAN_SOURCE, of, 0, 0, 0];
        let to = NewNumbers {
            defs: [0, 5, 4].map(DefId).to_vec(),
            types: vec![],
            impls: vec![],
        };
        let mut before = Program::default();
        (0..6).for_each(|_| before.defs.push(Def::Absent));
        let mut p = Program::default();
        (0..3).for_each(|_| p.defs.push(Def::Absent));
        p.key_orders = vec![(DefId(0), plan(1)), (DefId(0), plan(2))];
        p.number(&to, (6, 0), (&before, &TyTable::default()));
        assert_eq!(p.key_orders, [(DefId(0), plan(4)), (DefId(0), plan(5))]);
    }
}
