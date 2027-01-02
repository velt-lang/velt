//! Do two versions of a program plainly have the same summary? Most saves change nothing another function sees,
//! and to hash every function and table again to find that out costs a large program more than to lower the
//! functions that changed. Here the versions' types and definitions have the same numbers, so what
//! `hashing.rs` hashes by name and structure is compared as it is, in the same order and as completely: the
//! structs are destructured without `..`. "No" says nothing (another order of a list is "no"): the summaries are
//! made and compared then.

use super::hashing::{defaults_of, Defaults};
use crate::hir::{self, Def, DefId};

/// Is `Summary::of(new)` that of `old`?
pub fn plainly(old: &hir::Program, new: &hir::Program) -> bool {
    let (defs, was) = (&new.defs, &old.defs);
    let defaults = (defaults_of(old), defaults_of(new));
    new.types.same(&old.types)
        && tables(old, new)
        && defs.len() == was.len()
        && (0..)
            .map(DefId)
            .zip(was.iter().zip(defs.iter()))
            .all(|(d, (was, is))| {
                definition(was, is)
                    // (What unchecked functions are nobody asks.)
                    && (new.unchecked.contains(&d) || shapes((was, is), (old, new), &defaults))
            })
}

/// The tables of the program, those of [`super::tables::facts`] and those a function's hash reads
/// ([`super::hashing::Hashing::function`]).
fn tables(old: &hir::Program, new: &hir::Program) -> bool {
    macro_rules! same {
        ($($field:ident)*; $($other:ident)*) => {{
            let hir::Program { $($field,)* $($other: _),* } = new;
            $(*$field == old.$field)&&*
        }};
    }
    same!(
        entry anon_shapes union_shapes union_templates counted_objects assigned_objects unset_fields
        kept_closures freezable disposed_explicitly changes_held runs_code
        code_writes_values code_written null_proto_records void_members_kept own_object_changes
        record_fills type_ops any_impl unknown object function dyn_members array_methods_open
        any_call_names read_first generator_throw nothing_slots any_calls_throw refusals_caught
        proxy_field_errors any_generators any_generator_casts closes_delegates gives_cause upcasts
        upcast_impls cpu_targets generic_dyn_methods arg_free_generic_fns fresh_closures
        extension_impls dyn_bounds lock_free_callbacks ends_uncaught viewless_callbacks unchecked
        hooks_demanded any_fn_views generated decorators c_exports c_callbacks key_orders
        fn_wrappers added_keys extra_keys whole_copies extra_sources any_rejecting source_members
        symbol_members module_state impls;
        // Compared per definition.
        types defs fn_shapes arrow_defaults
        // Left out of the summary (`tables.rs`). `literal_orders` is a function's own affair: the key orders, which
        // are in it, are made of `key_orders`, the types and the definitions (`key_order::of_program`).
        weak_crossed glue_bodies throwing_ops tested_reads super_calls std_noted type_names gpu_code
        named_errors entries entry_facts live literal_orders any_held
        // Below.
        object_views closure_changes
    ) && closure_changes(old, new)
        && object_views(&old.object_views, &new.object_views)
}

/// (With the places of the changes, which move.)
fn closure_changes(old: &hir::Program, new: &hir::Program) -> bool {
    let (was, is) = (&old.closure_changes, &new.closure_changes);
    was.len() == is.len()
        && is.iter().all(|(d, (alone, names))| {
            let of = was.get(d);
            of.is_some_and(|(was, had)| {
                was == alone && had.iter().map(|(n, _)| n).eq(names.iter().map(|(n, _)| n))
            })
        })
}

fn object_views(old: &hir::ObjectViews, new: &hir::ObjectViews) -> bool {
    let hir::ObjectViews {
        pairs,
        tested,
        proxied_tags,
        walked,
        casts: _,
        getters: _,
        uncopied,
        unkept,
        extended,
        anywhere: _,
        strings: _,
    } = new;
    *pairs == old.pairs
        && *tested == old.tested
        && *proxied_tags == old.proxied_tags
        && *walked == old.walked
        && *uncopied == old.uncopied
        && *unkept == old.unkept
        && *extended == old.extended
}

fn definition(was: &Def, is: &Def) -> bool {
    match (was, is) {
        (Def::Fn(was), Def::Fn(is)) => function(was, is),
        (Def::ExternFn(was), Def::ExternFn(is)) => {
            let hir::ExternFnDef {
                name,
                symbol,
                params,
                ret,
                is_async,
                host,
                c,
                is_decorator,
                span: _,
            } = is;
            *name == was.name
                && *symbol == was.symbol
                && *params == was.params
                && *ret == was.ret
                && *is_async == was.is_async
                && *host == was.host
                && *c == was.c
                && *is_decorator == was.is_decorator
        }
        (Def::Adt(was), Def::Adt(is)) => adt(was, is),
        (Def::Enum(was), Def::Enum(is)) => {
            let hir::EnumDef {
                name,
                generics,
                variants,
                is_copy,
                is_union,
                span: _,
            } = is;
            *name == was.name
                && *generics == was.generics
                && *variants == was.variants
                && *is_copy == was.is_copy
                && *is_union == was.is_union
        }
        (Def::Interface(was), Def::Interface(is)) => {
            let hir::InterfaceDef {
                name,
                generics,
                fields: of,
                methods,
                span: _,
            } = is;
            *name == was.name
                && *generics == was.generics
                && fields(&was.fields, of)
                && *methods == was.methods
        }
        (Def::Global(was), Def::Global(is)) => {
            let hir::GlobalDef {
                name,
                ty,
                init: _,
                span: _,
                is_slot,
                c_const,
                c_global,
                weak,
            } = is;
            *name == was.name
                && *ty == was.ty
                && *is_slot == was.is_slot
                && *c_const == was.c_const
                && *c_global == was.c_global
                && *weak == was.weak
        }
        (Def::Absent, Def::Absent) => true,
        _ => false,
    }
}

fn function(was: &hir::FnDef, is: &hir::FnDef) -> bool {
    let hir::FnDef {
        name,
        generics,
        params,
        ret,
        is_async,
        is_generator,
        self_ty,
        captures,
        shares_captures,
        let_go,
        body: _, // But for the parameters' locals.
        throws,
        span: _,
    } = is;
    let effects = |f: &hir::FnDef, p: &hir::Param| {
        let local = f.body.locals.get(p.local.0 as usize);
        local.map(|l| (l.mutable, l.boxed, l.weak))
    };
    let param = |(a, b): (&hir::Param, &hir::Param)| {
        a.ty == b.ty && a.mode == b.mode && effects(was, a) == effects(is, b)
    };
    let capture = |(a, b): (&hir::Capture, &hir::Capture)| {
        (a.mode, a.share, a.counted) == (b.mode, b.share, b.counted)
    };
    *name == was.name
        && *generics == was.generics
        && params.len() == was.params.len()
        && was.params.iter().zip(params).all(param)
        && *ret == was.ret
        && *is_async == was.is_async
        && *is_generator == was.is_generator
        && *self_ty == was.self_ty
        && captures.len() == was.captures.len()
        && was.captures.iter().zip(captures).all(capture)
        && *shares_captures == was.shares_captures
        && let_go.len() == was.let_go.len()
        && *throws == was.throws
}

/// What the program's tables say of a function by its place.
fn shapes(
    defs: (&Def, &Def),
    (old, new): (&hir::Program, &hir::Program),
    defaults: &(Defaults, Defaults),
) -> bool {
    let (Def::Fn(was), Def::Fn(is)) = defs else {
        return true;
    };
    old.fn_shapes.get(&was.span) == new.fn_shapes.get(&is.span)
        && defaults.0.get(&was.span) == defaults.1.get(&is.span)
}

fn fields(was: &[hir::FieldDef], is: &[hir::FieldDef]) -> bool {
    let same = |(was, is): (&hir::FieldDef, &hir::FieldDef)| {
        let hir::FieldDef {
            name,
            ty,
            default,
            optional,
            private,
            presence,
            hidden,
            cell,
            weak,
            declared_only,
        } = is;
        *name == was.name
            && *ty == was.ty
            && default.is_some() == was.default.is_some()
            && *optional == was.optional
            && *private == was.private
            && *presence == was.presence
            && *hidden == was.hidden
            && *cell == was.cell
            && *weak == was.weak
            && *declared_only == was.declared_only
    };
    was.len() == is.len() && was.iter().zip(is).all(same)
}

fn adt(was: &hir::AdtDef, is: &hir::AdtDef) -> bool {
    let hir::AdtDef {
        name,
        kind,
        generics,
        fields: of,
        is_copy,
        declared_struct,
        c_struct,
        c_type,
        absent: _,
        private_fields,
        opaque,
        base,
        inherited_inits,
        ctor,
        dispose,
        to_string,
        to_json,
        inspect,
        accessors,
        vtable,
        span: _,
    } = is;
    let init = |i: &hir::FieldInit| (i.field, i.depth, i.at);
    let accessor = |a: &hir::AccessorDef| (a.get, a.set);
    *name == was.name
        && *kind == was.kind
        && *generics == was.generics
        && fields(&was.fields, of)
        && *is_copy == was.is_copy
        && *declared_struct == was.declared_struct
        && *c_struct == was.c_struct
        && *c_type == was.c_type
        && *private_fields == was.private_fields
        && *opaque == was.opaque
        && *base == was.base
        && (inherited_inits.iter().map(init)).eq(was.inherited_inits.iter().map(init))
        && *ctor == was.ctor
        && *dispose == was.dispose
        && *to_string == was.to_string
        && *to_json == was.to_json
        && *inspect == was.inspect
        && accessors.len() == was.accessors.len()
        && (accessors.iter().zip(&was.accessors))
            .all(|(a, b)| a.name == b.name && accessor(a) == accessor(b))
        && *vtable == was.vtable
}
