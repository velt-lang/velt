//! Which `Proxy` method, and which traps, an operation on a record runs on a view of a proxy
//! (#5424).

use velt_common::std_key;

/// The method's name in the qualified name `full` of a method of std's class `class`, declared in the
/// class (`Record.m`, `std/x::Record.m`) or in an `extend` of it, whose name has the type arguments
/// (`Record<K, V>.m`). `None` for any other function.
pub fn std_method<'n>(full: &'n str, class: &str) -> Option<&'n str> {
    let (owner, method) = full.rsplit_once('.')?;
    let owner = owner.split('<').next().unwrap_or(owner);
    let owner = owner.rsplit("::").next().unwrap_or(owner);
    (owner == class).then_some(method)
}

/// [`std_method`] of `Record`. A function of std's that has the name of one of `Record`'s methods for
/// the compiler (`[RECORD_GET]`) under another owner is one that lowering would pass over. (A
/// program's own class may have a method by a symbol of the same description.)
pub fn record_method(full: &str) -> Option<&str> {
    let method = std_method(full, "Record");
    debug_assert!(
        method.is_some() || !full.starts_with("std/") || !named_as_record_method(full),
        "ICE: `{full}` is named as a method of `Record` and is none"
    );
    method
}

fn named_as_record_method(full: &str) -> bool {
    let symbol = full.rsplit_once('.').map_or("", |(_, method)| method);
    let description = (symbol.strip_prefix("\u{FFFF}Symbol(")).and_then(|s| s.strip_suffix(')'));
    (velt_common::std_hooks::KEYS.iter())
        .any(|k| k.name.starts_with("record_") && Some(k.description) == description)
}

/// The `Proxy` method that `Record`'s method `method`, with a string key or none, runs on a view
/// of a proxy: velt_vir calls it at the operation (`lower/record_routed.rs`).
pub fn record_trap_method(method: &str) -> Option<&'static str> {
    Some(match method {
        std_key!(record_get) => std_key!(proxy_get),
        std_key!(record_set) => std_key!(proxy_set),
        std_key!(record_has) => std_key!(proxy_has_own),
        std_key!(record_in_any) => std_key!(proxy_has),
        std_key!(record_key_names) | std_key!(record_loop_keys) => std_key!(proxy_keys),
        _ => return None,
    })
}

/// The traps `Record`'s method `method` runs on a view of a proxy; none for a method that runs
/// none, or whose traps' errors aren't carried.
pub(crate) fn record_traps(method: &str) -> &'static [&'static str] {
    match method {
        std_key!(record_get) | std_key!(record_get_keyed) => &["get"],
        // A write no `set` trap takes defines the property on the proxy.
        std_key!(record_set) | std_key!(record_set_keyed) => {
            &["set", "getOwnPropertyDescriptor", "defineProperty"]
        }
        std_key!(record_has) | std_key!(record_has_keyed) | std_key!(record_descriptor) => {
            &["getOwnPropertyDescriptor"]
        }
        std_key!(record_in_any) | std_key!(record_in_keyed) => &["has"],
        std_key!(record_delete) | std_key!(record_delete_keyed) => &["deleteProperty"],
        std_key!(record_own_keys) | std_key!(record_own_symbols) => &["ownKeys"],
        std_key!(record_key_names) | std_key!(record_loop_keys) => {
            &["ownKeys", "getOwnPropertyDescriptor"]
        }
        std_key!(record_values) | std_key!(record_entries) => {
            &["ownKeys", "getOwnPropertyDescriptor", "get"]
        }
        _ => &[],
    }
}

#[cfg(test)]
mod tests {
    use super::{record_method, std_method};
    use velt_common::std_key;

    /// A method is found where an `extend` block declares it, with whatever type arguments.
    #[test]
    fn methods_of_extend_blocks() {
        const KEYS: &str = std_key!(record_loop_keys);
        let named = |owner: &str| format!("{owner}.{KEYS}");
        for owner in [
            "Record",
            "Record<K, V>",
            "Record<string, V>",
            "std/prelude/record_order::Record<K, V>",
            "Record<string, std/a::B.C>",
        ] {
            assert_eq!(record_method(&named(owner)), Some(KEYS), "{owner}");
        }
        assert_eq!(record_method("Records.get"), None);
        assert_eq!(record_method("get"), None);
        assert_eq!(std_method("WeakMap.get", "Map"), None);
        assert_eq!(
            std_method("std/collections/set::Set<T>.has", "Set"),
            Some("has")
        );
    }

    /// A name of `Record`'s methods on another type is an error of the compiler's own.
    #[test]
    #[cfg(debug_assertions)]
    #[should_panic(expected = "ICE:")]
    fn a_record_method_on_another_type() {
        record_method(concat!("std/a::Other.", std_key!(record_loop_keys)));
    }

    /// A program's own class may name a method by a symbol of any description.
    #[test]
    fn a_symbol_of_the_program() {
        assert_eq!(record_method("Tape.\u{FFFF}Symbol(recorder)"), None);
        assert_eq!(record_method(concat!("Tape.", std_key!(record_set))), None);
        assert_eq!(record_method("std/a::Tape.\u{FFFF}Symbol(recorder)"), None);
    }
}
