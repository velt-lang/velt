//! Which `Proxy` method, and which traps, an operation on a record runs on a view of a proxy
//! (#5424).

use velt_common::std_key;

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
