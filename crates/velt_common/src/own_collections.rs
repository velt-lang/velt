//! Which `Map`s and `Set`s std makes itself (#7501). An override of a method of `Map` or `Set` that
//! throws, in a subclass of the program, gives the method its errors, so each call of the method
//! counts as throwing them. On a collection std made itself no override runs, so std's calls there
//! are left out (velt_sema `throw_src`, velt_vir `route_error`).

/// The files that implement `Record`, whose `Map`s are all of std's own making: a record's entries,
/// symbol keys and accessors, and the values of an `any` read as one.
const RECORD_FILES: [&str; 4] = [
    "std/prelude/record",
    "std/lang/record/",
    "std/lang/hooks/record",
    "std/lang/hooks/any_record",
];

/// The std files a program gives a `Map` or `Set` of types they name themselves: `spawn`'s `env`,
/// `ParsedArgs`' values, a generator's `Session`. A file with such a parameter or public field
/// belongs here (velt_syntax tests/std_collections.rs checks it): without that, what an override
/// throws there passes over the program's `catch`.
const TAKES_COLLECTIONS: [&str; 3] = ["std/process/child/", "std/cli/parsed_args", "std/generate/"];

/// May the std module `at` hold a program's `Map` or `Set` in a type that names what is in it?
pub fn takes_collections(at: &str) -> bool {
    TAKES_COLLECTIONS.iter().any(|f| at.starts_with(f))
}

/// Is `name`, a function's qualified name, a method of `Map` or `Set`?
pub fn is_collection_method(name: &str) -> bool {
    ["std/prelude/map::Map.", "std/collections/set::Set."]
        .iter()
        .any(|c| name.starts_with(c))
}

/// Does the std module `at` call `callee` on a collection std made itself, never on one of a
/// subclass of the program? `concrete`: the collection's types are named there, not type parameters.
/// A program's collection comes to std as a `Map<K, V>` of any types, but in
/// [`TAKES_COLLECTIONS`]; a record's entries are std's own whatever their types.
pub fn calls_own_collection(at: &str, callee: &str, concrete: bool) -> bool {
    is_collection_method(callee)
        && (RECORD_FILES.iter().any(|f| at.starts_with(f)) || (concrete && !takes_collections(at)))
}
