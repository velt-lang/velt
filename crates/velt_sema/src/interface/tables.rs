//! The program-wide facts of a summary: every field of `hir::Program`, destructured without `..`
//! so that a new field fails to build here until it is hashed or skipped with a reason.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use super::hashing::{finish, unordered, Hashing};
use super::types::Named;
use crate::hir::{self, DecoratorTarget};

/// Each kind of fact and its hash, in a fixed order.
pub(super) fn facts(h: &mut Hashing) -> Vec<(&'static str, u64)> {
    let hir::Program {
        types: _,               // Hashed where a type is used, by structure.
        defs,                   // Functions per function; the rest as declarations.
        entry,                  // "entry"
        impls,                  // "implementations"
        anon_shapes,            // "type tables"
        union_shapes,           // "type tables"
        union_templates,        // "type tables"
        counted_objects,        // "counted types"
        assigned_objects,       // "declarations" (a flag sema infers from every body)
        unset_fields,           // "declarations" (with `assigned_objects`)
        kept_closures: _,       // Per function.
        freezable,              // "declarations" (with `assigned_objects`)
        disposed_explicitly,    // "declarations" (with `assigned_objects`)
        changes_held: _,        // Per function (`Hashing::function`).
        closure_changes: _,     // Per function (`Hashing::function`).
        runs_code: _,           // Per function (`Hashing::function`).
        code_writes_values,     // "declarations" (with `code_written`)
        code_written,           // "declarations" (a flag sema infers from the hooks' bodies)
        weak_crossed: _,        // The lint's, read by no lowering.
        glue_bodies: _,         // Bodies, which summaries leave to the per-function hashes.
        null_proto_records,     // "flags"
        void_members_kept,      // "flags"
        own_object_changes,     // "flags"
        record_fills,           // "flags"
        fn_shapes: _,           // Per function, through its span (`Hashing::function`).
        module_state,           // "module state"
        type_ops,               // "type tables"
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
        object_views, // "dynamic members"
        generated,    // "generated instances"
        decorators,   // "decorators"
        c_exports,    // "decorators"
        c_callbacks,  // "flags"
        key_orders,   // "type tables"
        literal_orders: _, // Per function.
        arrow_defaults: _, // Per function (`Hashing::function`).
        fn_wrappers: _, // Per function.
        added_keys,   // "dynamic members"
        extra_keys,   // "type tables"
        whole_copies, // "type tables"
        extra_sources, // "type tables"
        any_rejecting, // "type tables"
        // Read by what can throw alone, whose answers a kept lowering compares (velt_vir `can_throw`).
        any_held: _,
        source_members, // "type tables"
        symbol_members, // "type tables"
    } = h.p;
    let declarations = (defs.iter()).filter_map(|d| h.declaration(d)).collect();
    // Which object types have a field assigned: a flag of each declaration until it became a table
    // of the program (#2943), and a change of it still changes the declarations.
    let assigned = h.sorted_names(assigned_objects.iter().copied());
    let freezable = h.sorted_names(freezable.iter().copied());
    let disposed = h.sorted_names(disposed_explicitly.iter().copied());
    let code_written = h.sorted_names(code_written.iter().copied());
    // The fields whose reads test their slot, by class name and field index.
    let mut unset: Vec<(String, u32)> = (unset_fields.iter())
        .map(|&(c, f)| (h.name(c).to_string(), f))
        .collect();
    unset.sort_unstable();
    let declarations = finish((
        unordered(declarations),
        assigned,
        freezable,
        disposed,
        (code_written, code_writes_values),
        unset,
    ));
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
    let mut all: Vec<u64> = (0..impls.len() as u32).map(|i| imp(h, i)).collect();
    all.sort_unstable();
    let mut ups: Vec<_> = (upcasts.iter())
        .map(|(i, ts)| (h.name(*i), h.names(ts.iter().copied())))
        .collect();
    ups.sort_unstable();
    let mut up_impls: Vec<_> = (upcast_impls.iter())
        .map(|(i, js)| {
            (
                imp(h, *i),
                js.iter().map(|j| imp(h, *j)).collect::<Vec<_>>(),
            )
        })
        .collect();
    up_impls.sort_unstable();
    let mut ext: Vec<_> = (extension_impls.iter())
        .map(|(i, bounds)| {
            let bounds: Vec<_> = (bounds.iter())
                .map(|hir::ImplBound { param, iface, args }| (param, h.name(*iface), h.tys(args)))
                .collect();
            (imp(h, *i), finish(bounds))
        })
        .collect();
    ext.sort_unstable();
    let mut bounds: Vec<_> = (dyn_bounds.iter())
        .map(|(i, bs)| {
            let bs: Vec<_> = bs
                .iter()
                .map(|(b, args)| (h.name(*b), h.tys(args)))
                .collect();
            (h.name(*i).to_string(), finish(bs))
        })
        .collect();
    bounds.sort_unstable();
    let any = (
        any_impl.map(|i| imp(h, i)),
        [unknown, object, function].map(|d| h.opt_name(*d)),
    );
    let implementations = finish((all, ups, up_impls, ext, bounds, any));

    let anon = (anon_shapes.iter())
        .map(|(fields, d)| {
            let fields: Vec<_> = (fields.iter())
                .map(|(name, t, optional, presence)| (name, h.ty(*t), optional, presence))
                .collect();
            (h.name(*d).to_string(), finish(fields))
        })
        .collect();
    let unions = (union_shapes.iter())
        .map(|(ts, d)| (h.name(*d).to_string(), finish(h.tys(ts))))
        .collect();
    let mut ops: Vec<_> = type_ops.iter().map(|(a, b)| (h.ty(*a), h.ty(*b))).collect();
    ops.sort_unstable();
    // The orders keys are listed in, by type name: those the literals write them in say no more.
    let agreed = crate::key_order::of_program(h.p, key_orders);
    let mut keys: Vec<_> = (agreed.orders())
        .map(|(d, order)| (h.name(d).to_string(), order))
        .collect();
    keys.sort_unstable();
    let own_order = h.sorted_names(agreed.each_its_own());
    // The object types whose objects keep the keys their type lacks: one more field each.
    let extra = h.sorted_names(extra_keys.iter().copied());
    let whole = h.sorted_names(whole_copies.keys().copied());
    let mut sources = h.tys(extra_sources);
    sources.sort_unstable();
    // Whose promises have the layout of one that rejects.
    let mut rejecting = h.tys(any_rejecting);
    rejecting.sort_unstable();
    let mut members: Vec<(&str, hir::ThisUse)> = (source_members.iter())
        .map(|&(d, this)| (h.name(d), this))
        .collect();
    members.sort_unstable();
    let symbols: Vec<(&str, &str)> = (symbol_members.iter())
        .map(|(n, d)| (n.as_str(), h.name(*d)))
        .collect();
    let extra = ((extra, whole), sources, members, rejecting, symbols);
    let templates = h.sorted_names(union_templates.values().copied());
    let type_tables = finish((
        unordered(anon),
        unordered(unions),
        templates,
        ops,
        (keys, own_order),
        extra,
    ));

    let mut counted = h.tys(counted_objects);
    counted.sort_unstable();
    let state = module_state.as_ref().map(|m| {
        let hir::ModuleState {
            ty,
            slots,
            deferred,
            process,
            fns,
        } = m;
        // Without the closures: each is compared as a function, and one more or fewer in an edited
        // body is that body's.
        let mut declared = h.names(fns.iter().copied());
        declared.retain(|name| super::outer(name) == *name);
        (
            h.ty(*ty),
            h.names(slots.iter().copied()),
            deferred,
            (process, declared),
        )
    });
    // As a set: two stubs may share a name.
    let mut reached = h.sorted_names(unchecked.iter().copied());
    reached.dedup();
    let generated = (generated.iter())
        .map(|((f, args), g)| (h.name(*g).to_string(), finish((h.name(*f), h.tys(args)))))
        .collect();

    let members = dyn_members.as_ref().map(|m| {
        let items = (m.iter())
            .map(|(d, members)| {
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
                (h.name(*d).to_string(), finish(members))
            })
            .collect();
        unordered(items)
    });
    let mut calls = any_call_names.clone();
    calls.sort_unstable();
    let mut methods: Vec<_> = generic_dyn_methods.iter().collect();
    methods.sort_unstable();
    let arg_free = h.sorted_names(arg_free_generic_fns.iter().copied());
    let views = h.sorted_names(any_fn_views.iter().copied());
    let objects: Vec<(u64, u64)> = (object_views.pairs.iter())
        .map(|&(s, t)| (h.ty(s), h.ty(t)))
        .collect();
    let uncopied: Vec<u64> = object_views.uncopied.iter().map(|&t| h.ty(t)).collect();
    let unkept: Vec<(u64, u64)> = (object_views.unkept.iter())
        .map(|&(s, t)| (h.ty(s), h.ty(t)))
        .collect();
    let extended = h.sorted_names(object_views.extended.iter().copied());
    let tested: Vec<(u64, u64, &String)> = (object_views.tested.iter())
        .map(|(s, t, f)| (h.ty(*s), h.ty(*t), f))
        .collect();
    let walked: Vec<(u64, u64, &(String, u32))> = (object_views.walked.iter())
        .map(|(s, t, f)| (h.ty(*s), h.ty(*t), f))
        .collect();
    let views = (
        views,
        objects,
        (tested, walked),
        (uncopied, unkept),
        extended,
    );
    let dynamic = finish((
        members,
        array_methods_open,
        (calls, read_first),
        methods,
        arg_free,
        views,
        added_keys,
    ));

    let uses = (decorators.iter())
        .map(|(target, uses)| {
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
            (format!("{tag}:{}:{i}", h.name(d)), s.finish())
        })
        .collect();
    let exports: Vec<_> = (c_exports.iter())
        // `CTy` holds no ids.
        .map(
            |hir::CExport {
                 def,
                 name,
                 params,
                 ret,
                 span: _,
             }| { (h.name(*def), name, format!("{params:?} {ret:?}")) },
        )
        .collect();
    let decorators = finish((unordered(uses), exports));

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
    let flags = finish((bits, format!("{hooks_demanded:?} {c_callbacks}")));
    vec![
        ("declarations", declarations),
        ("implementations", implementations),
        ("type tables", type_tables),
        ("counted types", finish(counted)),
        ("module state", finish(state)),
        ("entry", finish(h.opt_name(*entry))),
        ("reached std", finish(reached)),
        ("generated instances", unordered(generated)),
        ("dynamic members", dynamic),
        ("decorators", decorators),
        ("flags", flags),
    ]
}
