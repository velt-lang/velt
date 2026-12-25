//! The rows of the hook table for operations on a record that may be a view of a proxy
//! (std/lang/hooks/proxy_record.velt, #5424): `velt_sema` `proxy_record_errors.rs` calls each in
//! place of the `Record` method of the operation, so what a trap throws reaches the program's
//! `catch`. Kept apart from the rest of the table ([`super`]).

/// `with_fault_variant_hooks!` over the rows given, then these.
macro_rules! with_proxy_record_hooks {
    ($($rows:tt)*) => {
        with_fault_variant_hooks! {
            $($rows)*
            /// `Object.values(r)`.
            record_values_proxy => lang_hooks_proxy_record, "recordValuesProxy", sig(<A>(move Record(string, A)) -> [A]);
            /// `Object.entries(r)`.
            record_entries_proxy => lang_hooks_proxy_record, "recordEntriesProxy", sig(<A>(move Record(string, A)) -> [tuple(string, A)]);
            /// `Object.assign(into, from)`.
            record_assign_proxy => lang_hooks_proxy_record, "recordAssignProxy", sig(<A>(move Record(string, A), move Record(string, A)) -> void);
            /// `{ ...r }`.
            record_spread_proxy => lang_hooks_proxy_record, "recordSpreadProxy", sig(<A>(move Record(string, A)) -> Record(string, A));
            /// `for (k in r)`, over a list of the keys.
            record_key_step_proxy => lang_hooks_proxy_record, "recordKeyStepProxy", sig(<A>(move Record(string, A), &or_null([string]), usize) -> usize);
            /// `r[k]`.
            record_get_key_proxy => lang_hooks_proxy_record, "recordGetKeyProxy", sig(<A>(move Record(string, A), move union(string, symbol)) -> or_undefined(A));
            /// `r[k] = v`.
            record_set_key_proxy => lang_hooks_proxy_record, "recordSetKeyProxy", sig(<A>(move Record(string, A), move union(string, symbol), move A) -> void);
            /// `delete r[k]`.
            record_delete_key_proxy => lang_hooks_proxy_record, "recordDeleteKeyProxy", sig(<A>(move Record(string, A), move union(string, symbol)) -> bool);
            /// `Object.hasOwn(r, k)`.
            record_has_key_proxy => lang_hooks_proxy_record, "recordHasKeyProxy", sig(<A>(move Record(string, A), move union(string, symbol)) -> bool);
            /// `k in r`.
            record_in_key_proxy => lang_hooks_proxy_record, "recordInKeyProxy", sig(<A>(move union(string, symbol), move Record(string, A)) -> bool);
            /// `Reflect.ownKeys(r)`.
            record_own_keys_proxy => lang_hooks_proxy_record, "recordOwnKeysProxy", sig(<A>(move Record(string, A)) -> [union(string, symbol)]);
            /// `Object.getOwnPropertySymbols(r)`.
            record_own_symbols_proxy => lang_hooks_proxy_record, "recordOwnSymbolsProxy", sig(<A>(move Record(string, A)) -> [symbol]);
            /// `Object.getOwnPropertyDescriptor(r, k)`.
            record_descriptor_proxy => lang_hooks_proxy_record, "recordDescriptorProxy", sig(<A>(move Record(string, A), move union(string, symbol)) -> or_undefined(object("{ value?: any, writable?: boolean, get?: any, set?: any, enumerable?: boolean, configurable?: boolean }")));
            /// `record_assign_proxy`'s fault variant (`fault_variants.rs`).
            record_assign_proxy_or_throw => lang_hooks_proxy_record, "recordAssignProxyOrThrow", sig(<A>(move Record(string, A), move Record(string, A)) -> void throws TypeError), lowered;
            /// `record_set_key_proxy`'s fault variant (`fault_variants.rs`).
            record_set_key_proxy_or_throw => lang_hooks_proxy_record, "recordSetKeyProxyOrThrow", sig(<A>(move Record(string, A), move union(string, symbol), move A) -> void throws TypeError), lowered;
            /// A write to a record that may be a view of a proxy whose trap refuses it (`velt_vir`
            /// `record_routed.rs`).
            record_set_refusable => lang_hooks_proxy_record, "recordSetRefusable", sig(<A>(&mut Record(string, A), move string, move A) -> void throws TypeError), lowered;
            /// `record_delete_key_proxy`'s fault variant (`fault_variants.rs`).
            record_delete_key_proxy_or_throw => lang_hooks_proxy_record, "recordDeleteKeyProxyOrThrow", sig(<A>(move Record(string, A), move union(string, symbol)) -> bool throws TypeError), lowered;
        }
    };
}
