//! The encoding of this module's types in a finished unit (`units::codec`): every field and
//! variant, so a new one fails to build.

use super::site_index::SiteIndex;
use super::*;
use crate::throws::record_views::RecordViews;
use crate::throws::Wraps;

crate::units::codec::structs! {
    FnSites {
        common_param,
        seeds, sites, seen, site_types, generic_sites, resolving, object_places, by_file, index, found, quiet, grew, sites_grew, indirect,
        indirect_sites, fn_methods, takes_errors,
        written, target, push, param_types, value_args, async_ret, promise_var_at, generator_ret,
        rejects, anon_written, alias_written, object_written, object_inside, async_args, closure_return, closure_rejects,
        closure_sites, rest_closures, flows, added, last, use_vars, user_vars, var_of, trap_vars,
        vars, solved_anons, solved, var_sets, stored, thrown, reject_values, sets_empty,
        site_closures, closure_defs, target_defs, shared_closures, structural, var_values, any_calls,
        any_promises, any_loose, any_bound, proxy_fields, view_refusals, record_views, held_params, proxy_refused,
        proxy_refused_unknown, sort_cmps, wraps,
        any_now, tdz_thrown, tdz_reads, tdz_strip, fn_value_seeded, any_patterns,
        value_stores, context_params, cast_sites, let_sets, closure_rets, closure_returns,
        held_promises, rejecting,
    }
    SiteIndex {
        read, by_type, fns, others,
    }
    FnTypeSeeds {
        sites, hints, slots, part_slots, no_vars, proxy_sites, exact, closure_targets, methods,
        any_calls_throw, any_sorts, wrappers, wrappers_off, std_catches, base_reported, any_calls_off, any_calls_off_in,
        any_calls_only, any_calls_from, any_calls_tried, proxy_fields_off,
        proxy_fields_off_in, no_early, early_lasts, any_loose, any_loose_off, tdz_stops, any_generators, any_rejects, held_in, origins,
        program_from,
    }
    Wraps {
        asked, passes, by, widened, refused,
    }
    RecordViews {
        expected, made, generic, held, written,
    }
    AnyNow {
        live, dead, held, tried, flagged, deciding, unclear, unclear_report,
    }
}
crate::units::codec::enums! {
    @fielded Portable {
        0 => Leaf(f0),
        1 => Def(f0, f1, f2),
        2 => Dyn(f0, f1, f2),
        3 => Array(f0, f1),
        4 => Option(f0, f1),
    }
}

/// `Portable` is listed `@fielded`: it ends from zeros, so damaged input ends in it.
#[cfg(test)]
#[test]
fn portable_ends_on_damaged_input() {
    assert!(crate::units::codec::ends_from_zeros::<Portable>());
}
