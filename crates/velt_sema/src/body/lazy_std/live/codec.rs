//! The encoding of this module's types in a finished unit (`units::codec`): every field and
//! variant, so a new one fails to build.

use super::constructs::ErrorPrints;
use super::dynamic::{Followed, Held};
use super::*;

crate::units::codec::structs! {
    Live {
        check, seeded, live, todo, types, without_symbol, told, adts, methods, all_methods, impl_methods,
        impl_methods_of, methods_opened, text_types, texts_generic, impls, kinds, ifaces, gated,
        ref_atomic, opened,
        waiting, texts, dynamic_classes, held, finishing, present, extra_targets, any_written, makes_proxies, assumed, late, demanded, int_text,
        prints_float, prints_containers, error_prints, tasks, jobs, module_state, promises, host_text, std_noted,
        std_guarded, cycles_asked, captured, functions_from_any, sets_held, sets_generic, sets_left,
        units, units_loaded,
    }
}
crate::units::codec::structs! {
    ErrorPrints { types, asked, found, asked_for, cause }
}
crate::units::codec::structs! {
    Held { roots, targs, generic, held, dropped, compared, given, from }
    Followed { types, adts }
    Walk {
        promises, refs, types, texts, conversions, into_any, any_written, formats, prints_float,
        hidden, prints, asserts, thrown, ifaces, kinds, generators, async_host, host_text, constructs,
        tasks, jobs, module_state, stub_calls, program, std_noted, std_guarded, targs, asked_records,
        exports, given, sets_left, set_read, last_type, fn_address,
    }
}
crate::units::codec::enums! {
    @fielded Gate {
        0 => Adt(f0),
        1 => Iface(f0),
        2 => Kind(f0),
        3 => RefAtomic,
        4 => AndDynamic,
    }
}

/// `Gate` is listed `@fielded`: it ends from zeros, so damaged input ends in it.
#[cfg(test)]
#[test]
fn gate_ends_on_damaged_input() {
    assert!(crate::units::codec::ends_from_zeros::<Gate>());
}
