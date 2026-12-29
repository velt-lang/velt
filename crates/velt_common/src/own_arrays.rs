//! The parts of the standard library whose arrays are all its own.

use crate::std_modules::names_one_of;

/// The standard library modules that index, grow and cut only arrays std made: the tables of a map or
/// a record, lists of names, and the mirror a view keeps. None of these is a view itself, though an
/// array of its type may be one: lowering leaves the test out there, and no error of a view comes from
/// there (velt_vir `FnLower::own_arrays`). A function that is given an array by the program, or takes
/// one out of an object of it, is in no such module. A compiler with its checks on tests each of these
/// arrays.
pub const OWN_ARRAY_MODULES: [&str; 15] = [
    "std/lang/hooks/array_view",
    "std/lang/hooks/extra_keys",
    "std/lang/hooks/extra_names",
    "std/lang/hooks/record_shaped",
    "std/lang/map/live",
    "std/lang/map/order",
    "std/lang/map/place",
    "std/lang/map/slots",
    "std/lang/map/spread",
    "std/lang/map/table",
    "std/lang/map/visit",
    "std/lang/map/walk",
    "std/prelude/record",
    "std/prelude/record_order",
    "std/prelude/record_walk",
];

/// The classes whose methods have such arrays alone, but for the constructor, which is given the
/// program's: what their methods' names begin with.
pub const OWN_ARRAY_CLASSES: [&str; 1] = ["std/prelude/map::Map."];

/// Is the function `name` one of [`OWN_ARRAY_MODULES`] or [`OWN_ARRAY_CLASSES`]?
pub fn has_own_arrays(name: &str) -> bool {
    let method =
        |class: &&str| (name.strip_prefix(*class)).is_some_and(|m| !m.starts_with("constructor"));
    names_one_of(&OWN_ARRAY_MODULES, name) || OWN_ARRAY_CLASSES.iter().any(method)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    /// A module moved or renamed would silently have its tests for views back.
    #[test]
    fn the_modules_with_arrays_of_their_own_are_there() {
        let std = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../std");
        let text = |m: &str| {
            let rel = m.strip_prefix("std/").unwrap();
            std::fs::read_to_string(std.join(rel).with_extension("velt")).expect(m)
        };
        OWN_ARRAY_MODULES.iter().for_each(|m| _ = text(m));
        for class in OWN_ARRAY_CLASSES {
            let (module, name) = class.split_once("::").unwrap();
            let name = name.trim_end_matches('.');
            assert!(text(module).contains(&format!("class {name}<")), "{class}");
        }
        assert!(has_own_arrays("std/prelude/map::Map.get"));
        assert!(!has_own_arrays("std/prelude/map::Map.constructor"));
        assert!(!has_own_arrays(
            "std/lang/hooks/array_view_original::writeBack"
        ));
        assert!(!has_own_arrays("main::Map.get"));
    }
}
