//! The program-wide facts of a summary: every field of `hir::Program`, destructured without `..`
//! so that a new field fails to build here until it is hashed or skipped with a reason.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use super::fact::{Fact, Parts};
use super::hashing::{finish, unordered, Hashing};
use super::types::Named;
use crate::hir::{self, DecoratorTarget};

/// Each kind of fact, in a fixed order.
pub(super) fn facts(h: &mut Hashing) -> Vec<Fact> {
    let hir::Program {
        types: _,               // Hashed where a type is used, by structure.
        defs,                   // Functions per function; the rest as declarations.
        entry,                  // "entry"
        impls,                  // "implementations"
        anon_shapes,            // "shapes"
        union_shapes,           // "shapes"
        union_templates,        // "shapes"
        counted_objects,        // "counted types"
        assigned_objects,       // "types' marks"
        unset_fields,           // "types' marks"
        kept_closures: _,       // Per function.
        freezable,              // "types' marks"
        disposed_explicitly,    // "types' marks"
        changes_held: _,        // Per function (`Hashing::function`).
        closure_changes: _,     // Per function (`Hashing::function`).
        runs_code: _,           // Per function (`Hashing::function`).
        code_writes_values,     // "types' marks"
        code_written,           // "types' marks"
        weak_crossed: _,        // The lint's, read by no lowering.
        glue_bodies: _,         // Bodies, which summaries leave to the per-function hashes.
        null_proto_records,     // "flags"
        void_members_kept,      // "flags"
        own_object_changes,     // "flags"
        record_fills,           // "flags"
        fn_shapes: _,           // Per function, through its span (`Hashing::function`).
        module_state,           // "module state"
        type_ops,               // "deferred types"
        any_impl,               // "implementations"
        unknown,                // "implementations"
        object,                 // "implementations"
        function,               // "implementations"
        throwing_ops: _,        // Spans of operations in bodies, as `super_calls`.
        tested_reads: _,        // The same.
        super_calls: _,         // Spans of calls in bodies: read when that body is lowered.
        dyn_members,            // "dynamic members"
        array_methods_open,     // "dynamic members"
        any_call_names,         // "dynamic members"
        read_first,             // "dynamic members"
        std_noted: _,           // What a start is chosen by: no code depends on it.
        generator_throw,        // "flags"
        nothing_slots,          // "flags"
        any_calls_throw,        // "flags"
        refusals_caught,        // "flags"
        proxy_field_errors,     // "flags"
        any_generators,         // "flags"
        any_generator_casts,    // "flags"
        closes_delegates,       // "flags"
        gives_cause,            // "flags"
        upcasts,                // "implementations"
        upcast_impls,           // "implementations"
        cpu_targets: _,         // Per function.
        type_names: _,          // Names for messages only.
        generic_dyn_methods,    // "dynamic members"
        arg_free_generic_fns,   // "dynamic members"
        fresh_closures: _,      // Per function.
        extension_impls,        // "implementations"
        dyn_bounds,             // "implementations"
        lock_free_callbacks: _, // Per function.
        ends_uncaught: _,       // Per function.
        viewless_callbacks: _,  // Per function.
        gpu_code: _, // Text in the functions' bodies: the files it changed are lowered again.
        unchecked,   // "reached std"
        named_errors: _, // Read by a test only.
        hooks_demanded, // "flags"
        entries: _,  // stubs of std's, as `unchecked`
        entry_facts: _,
        live: _,      // Debug compilers only: what lazy std reached, as `unchecked` says.
        any_fn_views, // "dynamic members"
        object_views, // "object views"
        generated,    // "generated instances"
        decorators,   // "decorators"
        c_exports,    // "decorators"
        c_callbacks,  // "flags"
        key_orders,   // "key orders"
        literal_orders: _, // Per function.
        arrow_defaults: _, // Per function (`Hashing::function`).
        fn_wrappers: _, // Per function.
        added_keys,   // "dynamic members"
        extra_keys,   // "extra keys"
        whole_copies, // "extra keys"
        extra_sources, // "extra keys"
        any_rejecting, // "type tables"
        // Read by what can throw alone, whose answers a kept lowering compares (velt_vir `can_throw`).
        any_held: _,
        source_members, // "extra keys"
        symbol_members, // "type tables"
    } = h.p;
    let mut declarations = Parts::new("declarations");
    for (i, d) in defs.iter().enumerate() {
        // (A constant that is left unchecked is a stub: `Summary::of` says no version has it.)
        if unchecked.contains(&hir::DefId(i as u32)) {
            continue;
        }
        if let Some((name, hash)) = h.declaration(d) {
            declarations.add(&[&name], hash);
        }
    }
    // Which object types have a field assigned: a flag of each declaration until it became a table
    // of the program (#2943), and a change of it still changes the declarations.
    let mut marks = Parts::new(super::MARKS);
    marks.all("assigned", h.names(assigned_objects.iter().copied()));
    marks.all("freezable", h.names(freezable.iter().copied()));
    marks.all("disposed", h.names(disposed_explicitly.iter().copied()));
    marks.all("written", h.names(code_written.iter().copied()));
    // The fields whose reads test their slot, by class name and field index.
    for &(c, f) in unset_fields {
        marks.add(&[h.name(c)], ("unset", f));
    }
    marks.whole(code_writes_values);
    // An implementation stands for itself by its content: its index moves.
    let imp = |h: &mut Hashing, i: u32| -> u64 {
        let Some(hir::ImplDef {
            ty,
            generics,
            iface,
            iface_args,
            methods,
        }) = impls.get(i as usize)
        else {
            return 0;
        };
        let head = (h.ty(*ty), generics, h.name(*iface));
        finish((head, h.tys(iface_args), h.names(methods.iter().copied())))
    };
    let mut implementations = Parts::new(super::IMPLEMENTATIONS);
    for i in 0..impls.len() as u32 {
        implementations.add(&h.names_of_impl(i), imp(h, i));
    }
    for (i, ts) in upcasts {
        implementations.add(&[h.name(*i)], ("up", h.names(ts.iter().copied())));
    }
    for (i, js) in upcast_impls {
        let to: Vec<u64> = js.iter().map(|j| imp(h, *j)).collect();
        implementations.add(&h.names_of_impl(*i), (imp(h, *i), to));
    }
    for (i, bounds) in extension_impls {
        let bounds: Vec<_> = (bounds.iter())
            .map(|hir::ImplBound { param, iface, args }| (param, h.name(*iface), h.tys(args)))
            .collect();
        implementations.add(&h.names_of_impl(*i), ("bounds", imp(h, *i), bounds));
    }
    for (i, bs) in dyn_bounds {
        let bs: Vec<_> = (bs.iter())
            .map(|(b, args)| (h.name(*b), h.tys(args)))
            .collect();
        implementations.add(&[h.name(*i)], ("bound", bs));
    }
    let any = (
        any_impl.map(|i| imp(h, i)),
        [unknown, object, function].map(|d| h.opt_name(*d)),
    );
    implementations.whole(any);

    let mut shapes = Parts::new(super::SHAPES);
    for (fields, d) in anon_shapes {
        let fields: Vec<_> = (fields.iter())
            .map(|(name, t, optional, presence)| (name, h.ty(*t), optional, presence))
            .collect();
        shapes.add(&[h.name(*d)], ("shape", fields));
    }
    for (ts, d) in union_shapes {
        shapes.add(&[h.name(*d)], ("union", h.tys(ts)));
    }
    shapes.all("template", h.names(union_templates.values().copied()));
    // (What one reduces to goes by the type alone.)
    let mut ops = Parts::new(super::DEFERRED);
    for (a, b) in type_ops {
        let names = h.names_in(&[*a]);
        ops.add(&names, (h.ty(*a), h.ty(*b)));
    }
    let mut tables = Parts::new("type tables");
    // The orders keys are listed in, by type name: those the literals write them in say no more.
    let agreed = crate::key_order::of_program(h.p, key_orders);
    let mut orders = Parts::new(super::KEY_ORDERS);
    for (d, order) in agreed.orders() {
        orders.add(&[h.name(d)], order);
    }
    orders.all("each its own", h.names(agreed.each_its_own()));
    // The object types whose objects keep the keys their type lacks: one more field each.
    let mut extra = Parts::new(super::EXTRA_KEYS);
    extra.all("extra", h.names(extra_keys.iter().copied()));
    extra.all("whole", h.names(whole_copies.keys().copied()));
    for &t in extra_sources {
        let names = h.names_in(&[t]);
        extra.add(&names, h.ty(t));
    }
    // (Whose promises have the layout of one that rejects.)
    for &t in any_rejecting {
        let names = h.names_in(&[t]);
        tables.add(&names, h.ty(t));
    }
    for &(d, this) in source_members {
        extra.add(&[h.name(d)], ("member", this));
    }
    for (n, d) in symbol_members {
        tables.add(&[h.name(*d)], ("symbol", n));
    }

    let mut counted = h.tys(counted_objects);
    counted.sort_unstable();
    // Each slot by itself: their order is `Summary::slots`.
    let mut state = Parts::new(super::MODULE_STATE);
    if let Some(m) = module_state {
        let hir::ModuleState {
            ty: _, // Of the slots' types.
            slots,
            keys: _, // Their order too.
            gone: _,
            deferred,
            process,
            // `Summary::listed`: one more or fewer is that one's.
            fns: _,
        } = m;
        for (at, i) in (0u32..).zip(m.in_order()) {
            let d = slots[i as usize];
            let ty = match &h.p.defs[d.0 as usize] {
                hir::Def::Global(g) => h.ty(g.ty),
                _ => 0,
            };
            state.add(&[h.name(d)], (ty, at >= *deferred, process.contains(&i)));
        }
    }
    // As a set: two stubs may share a name.
    let mut reached = h.sorted_names(unchecked.iter().copied());
    reached.dedup();
    let generated = (generated.iter())
        .map(|((f, args), g)| (h.name(*g).to_string(), finish((h.name(*f), h.tys(args)))))
        .collect();

    let mut dynamic = Parts::new("dynamic members");
    dynamic.made(dyn_members.is_some());
    for (d, members) in dyn_members.iter().flatten() {
        let members: Vec<_> = (members.iter())
            .map(
                |hir::DynMember {
                     name,
                     kind,
                     def,
                     owner,
                     rest,
                 }| {
                    (name, format!("{kind:?}"), h.name(*def), h.ty(*owner), *rest)
                },
            )
            .collect();
        dynamic.add(&[h.name(*d)], members);
    }
    let mut calls = any_call_names.clone();
    calls.sort_unstable();
    let mut methods: Vec<_> = generic_dyn_methods.iter().collect();
    methods.sort_unstable();
    dynamic.all("free", h.names(arg_free_generic_fns.iter().copied()));
    dynamic.all("view", h.names(any_fn_views.iter().copied()));
    // Each view of an object by the types it is of; of types that name none it is the program's.
    let mut views: Vec<(Vec<hir::TyId>, u64)> = vec![];
    for (which, pairs) in [
        ("pair", &object_views.pairs),
        ("unkept", &object_views.unkept),
    ] {
        for &(s, t) in pairs {
            views.push((vec![s, t], finish((which, h.ty(s), h.ty(t)))));
        }
    }
    for &t in &object_views.uncopied {
        views.push((vec![t], finish(("uncopied", h.ty(t)))));
    }
    for (s, t, field) in &object_views.tested {
        views.push((vec![*s, *t], finish(("tested", h.ty(*s), h.ty(*t), field))));
    }
    for (s, t, field) in &object_views.walked {
        views.push((vec![*s, *t], finish(("walked", h.ty(*s), h.ty(*t), field))));
    }
    for (t, field) in &object_views.proxied_tags {
        views.push((vec![*t], finish(("proxied", h.ty(*t), field))));
    }
    let mut unnamed = vec![];
    let mut viewed = Parts::new(super::VIEWS);
    for (types, says) in views {
        match h.names_in(&types) {
            names if names.is_empty() => unnamed.push(says),
            names => viewed.add(&names, says),
        }
    }
    unnamed.sort_unstable();
    viewed.whole(unnamed);
    viewed.all("extended", h.names(object_views.extended.iter().copied()));
    dynamic.made((calls, read_first, methods));
    dynamic.whole((array_methods_open, added_keys));

    let mut decorated = Parts::new("decorators");
    for (target, uses) in decorators {
        let (tag, d, i) = match *target {
            DecoratorTarget::Def(d) => (0u8, d, 0),
            DecoratorTarget::Field(d, i) => (1, d, i),
            DecoratorTarget::Param(d, i) => (2, d, i),
        };
        let mut s = DefaultHasher::new();
        for hir::Decorator { def, args, span: _ } in uses {
            h.name(*def).hash(&mut s);
            args.len().hash(&mut s);
            args.iter().for_each(|a| h.tree(a, &mut s));
        }
        decorated.add(&[h.name(d)], (tag, i, s.finish()));
    }
    // `CTy` holds no ids.
    for hir::CExport {
        def,
        name,
        params,
        ret,
        first,
        span: _,
    } in c_exports
    {
        decorated.add(
            &[h.name(*def)],
            (name, format!("{params:?} {ret:?} {first}")),
        );
    }

    let bits = (
        (null_proto_records, void_members_kept, own_object_changes),
        record_fills,
        generator_throw,
        nothing_slots,
        (any_calls_throw, refusals_caught),
        proxy_field_errors,
        any_generators,
        any_generator_casts,
        (closes_delegates, gives_cause),
    );
    let mut flags = Parts::new("flags");
    flags.whole((bits, c_callbacks));
    for i in (0..velt_common::std_hooks::HOOKS.len()).filter(|&i| hooks_demanded.contains(i)) {
        flags.reached(i);
    }
    let whole = |what, hash: u64| {
        let mut of = Parts::new(what);
        of.whole(hash);
        of.done()
    };
    vec![
        declarations.done(),
        marks.done(),
        implementations.done(),
        ops.done(),
        tables.done(),
        extra.done(),
        shapes.done(),
        orders.done(),
        whole("counted types", finish(counted)),
        state.done(),
        whole("entry", finish(h.opt_name(*entry))),
        whole(super::REACHED_STD, finish(reached)),
        whole("generated instances", unordered(generated)),
        dynamic.done(),
        viewed.done(),
        decorated.done(),
        flags.done(),
    ]
}
