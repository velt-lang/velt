//! Lowering tests on hand-built HIR (builder.rs), shaped the way sema produces it. Programs are
//! lowered, verified, and executed by a VIR interpreter (interp/), which checks outputs against
//! the goldens and fails on leaks, double frees and backend traps. It has no async runtime:
//! async programs are lowered and checked here, and run end to end in the goldens.

mod address_thunk;
mod all_word;
mod array_drop_owner;
mod builder;
mod builder_m2;
mod builder_prelude;
mod c_globals;
mod c_mismatch;
mod c_pointers;
mod c_struct_layouts;
mod c_struct_target;
mod c_thunks;
mod c_wasi;
mod call_copies;
mod can_throw_calm;
mod can_throw_missed;
mod catch_unwind_at;
mod clear_keeps_buffer;
mod closure_group_code;
mod const_arrays;
mod control;
mod counted_borrowed;
mod counted_kinds;
mod counted_needed;
mod counted_seed;
mod counted_start;
mod counted_start_reads;
mod cpu_checks;
mod ctor_name_const;
mod drop_chain;
mod drop_glue_size;
mod drop_struct_fields;
mod drops;
mod edited_values;
mod error_exits;
mod fingerprint;
mod for_of_consume;
mod frame_envs;
mod frozen_uncaught;
mod fut_header;
mod goldens;
mod hook_demand;
mod impl_of_twin;
mod impls_looked_at;
mod inline_hint;
mod interp;
mod is_unique;
mod js_writer;
mod keeps_walk;
mod kept_identity;
mod kept_tables;
mod keys;
mod lent_texts;
mod live_superset;
mod m2_arrays;
mod m2_classes;
mod m2_closures;
mod m2_edges;
mod m2_enums;
mod m2_errors;
mod m2_generics;
mod m2_values;
mod m3_async;
mod m3_state;
mod m3_tasks;
mod made_once;
mod match_shares;
mod member_slots;
mod module_append;
mod mutex_held;
mod new_may_collect;
mod numeric;
mod param_attrs;
mod pattern_parts;
mod private_not_any;
mod proxy_field_routes;
mod rc_inline;
mod read_own_called;
mod reads_built;
mod reflect_answers;
mod rest_pads;
mod shape_dicts;
mod shape_guard;
mod sparse_literals;
mod spread_order;
mod spread_update;
mod srclocs;
mod start_up_allocs;
mod static_address;
mod statics_table;
mod std_defs;
pub(crate) mod std_src;
mod store_hold;
mod table_marks;
mod throw_sites;
mod throws_by_array;
mod throws_by_closure;
mod throws_by_generator;
mod throws_by_tested;
mod throws_by_text;
mod throws_edited;
mod throws_past_finally;
mod transfer_passes;
mod transfer_sites;
mod trimmed_lists;
mod unbox_glues;
mod unknown_call_shares;
mod unmade_classes;
mod unreduced_types;
mod verifier;
mod view_reads;
mod vir_ext;
mod vtable_word;
mod walk_answers;
mod walks_lent;
mod wasm_promises;
mod with_pads;
mod wrong_form;
mod yield_cancel;

use velt_sema::hir;

use crate::vir;

/// Lower and verify; panics with the verifier errors and the VIR dump on failure.
fn lower_ok(p: &hir::Program) -> vir::Program {
    let v = crate::lower(p);
    if let Err(errs) = crate::verify(&v) {
        panic!("verify failed:\n{}\n\n{v}", errs.join("\n"));
    }
    v
}

/// Lower, verify and interpret. Asserts no leaks on normal exit.
fn run(p: &hir::Program) -> interp::Outcome {
    let v = lower_ok(p);
    let out = interp::run(&v);
    assert_eq!(out.live_allocs, 0, "leaked heap allocations\n{v}");
    out
}

/// `src` (Velt, loaded with the real std: std_src.rs) lowered and verified.
fn lower_src(src: &str) -> vir::Program {
    lower_ok(&std_src::check_src(src))
}

/// The function of `v` that the root module's top-level function `name` lowered to (its symbol
/// is `_V<len><name>`).
fn user_fn<'a>(v: &'a vir::Program, name: &str) -> &'a vir::Function {
    let sym = format!("_V{}{name}", name.len());
    v.funcs
        .iter()
        .find(|f| f.symbol == sym)
        .unwrap_or_else(|| panic!("no function `{sym}` in:\n{v}"))
}

/// `src` (Velt, loaded with the real std: std_src.rs) lowered, verified and interpreted. Asserts
/// no leaks on normal exit.
fn run_src(src: &str) -> interp::Outcome {
    let v = lower_src(src);
    let out = interp::run(&v);
    assert_eq!(out.live_allocs, 0, "leaked heap allocations\n{v}");
    out
}

/// Expected stdout of an M2 golden program.
fn m2_golden(name: &str) -> String {
    golden_out("m2", name)
}

/// The source of golden program `tests/golden/<dir>/<name>.velt`, for [`run_src`].
fn golden_src(dir: &str, name: &str) -> String {
    let path = format!(
        "{}/../../tests/golden/{dir}/{name}.velt",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

fn golden_out(dir: &str, name: &str) -> String {
    let path = format!(
        "{}/../../tests/golden/{dir}/{name}.out",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("{path}: {e}"))
        .replace("\r\n", "\n")
}
