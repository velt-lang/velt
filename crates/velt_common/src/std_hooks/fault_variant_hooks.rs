//! The runtime faults' variants' rows of the hook table (`fault_variants.rs`, #3917): each is
//! called in place of the function it names (a hook, or one of `Reflect`'s methods) where a
//! `catch` of the calling function takes what it throws (`velt_vir` `fault_variants.rs`), and
//! throws Node's `TypeError` (`range_faults.rs`: `RangeError`) where that function stops the program. Kept apart from the rest of
//! the table ([`super`]), which [`with_fault_variant_hooks`] gives to `with_ffi_hooks!` with these
//! rows after it.

/// `with_ffi_hooks!` over the rows given, then the variants'.
macro_rules! with_fault_variant_hooks {
    ($($rows:tt)*) => {
        with_ffi_hooks! {
            $($rows)*
            // The `RangeError`s of std's methods (`range_faults.rs`, #4186).
            /// `s.repeat(n)`'s.
            repeat_or_throw => lang_hooks_range_text, "repeatOrThrow", sig((&string, i64) -> string throws RangeError), lowered, constructs(RangeFault);
            /// `String.fromCodePoint(…)`'s.
            from_code_point_or_throw => lang_hooks_range_text, "fromCodePointOrThrow", sig((&[f64]) -> string throws RangeError), lowered, constructs(RangeFault);
            /// `x.toExponential(digits)`'s.
            to_exponential_or_throw => lang_hooks_range_number, "toExponentialOrThrow", sig((f64, or_undefined(f64)) -> string throws RangeError), lowered, constructs(RangeFault);
            /// `x.toPrecision(precision)`'s.
            to_precision_or_throw => lang_hooks_range_number, "toPrecisionOrThrow", sig((f64, or_undefined(f64)) -> string throws RangeError), lowered, constructs(RangeFault);
            /// `f64_to_string`'s.
            f64_to_string_or_throw => lang_hooks_range_number, "f64ToStringOrThrow", sig((f64, f64) -> string throws RangeError), lowered, constructs(RangeFault);
            /// `i64_to_string`'s.
            i64_to_string_or_throw => lang_hooks_range_number, "i64ToStringOrThrow", sig((i64, f64) -> string throws RangeError), lowered, constructs(RangeFault);
            /// `u64_to_string`'s.
            u64_to_string_or_throw => lang_hooks_range_number, "u64ToStringOrThrow", sig((u64, f64) -> string throws RangeError), lowered, constructs(RangeFault);
            /// `x.toFixed(digits)`'s.
            to_fixed_or_throw => lang_hooks_range_fixed, "toFixedOrThrow", sig((f64, i64) -> string throws RangeError), lowered, constructs(RangeFault);
            /// `d.toISOString()`'s.
            to_iso_string_or_throw => lang_hooks_range_date, "toIsoStringOrThrow", sig((&Date) -> string throws RangeError), lowered, constructs(RangeFault);
            /// `xs.with(i, v)`'s.
            array_with_or_throw => lang_hooks_range_array, "arrayWithOrThrow", sig(<A>(&[A], i64, move A) -> [A] throws RangeError), lowered, constructs(RangeFault);
            /// `array_filled`'s.
            array_filled_or_throw => lang_hooks_range_array, "arrayFilledOrThrow", sig(<A>(f64, &A) -> [A] throws RangeError), lowered, constructs(RangeFault);
            /// `iter_take`'s.
            iter_take_or_throw => lang_hooks_range_iter, "iterTakeOrThrow", sig(<A>(move IteratorHelper(A, never), f64) -> IteratorHelper(A, never) throws RangeError), lowered, constructs(RangeFault);
            /// `iter_drop`'s.
            iter_drop_or_throw => lang_hooks_range_iter, "iterDropOrThrow", sig(<A>(move IteratorHelper(A, never), f64) -> IteratorHelper(A, never) throws RangeError), lowered, constructs(RangeFault);
            /// `iter_take_e`'s.
            iter_take_e_or_throw => lang_hooks_range_iter, "iterTakeEOrThrow", sig(<A, B>(move IteratorHelper(A, B), f64) -> IteratorHelper(A, B) throws RangeError), lowered, constructs(RangeFault);
            /// `iter_drop_e`'s.
            iter_drop_e_or_throw => lang_hooks_range_iter, "iterDropEOrThrow", sig(<A, B>(move IteratorHelper(A, B), f64) -> IteratorHelper(A, B) throws RangeError), lowered, constructs(RangeFault);
            /// `any_delete_proxy`'s.
            any_delete_proxy_or_throw => lang_hooks_proxy_delete, "anyDeleteProxyOrThrow", sig((&any, &any) -> bool throws TypeError), lowered;
            /// `any_delete_sym`'s.
            any_delete_sym_or_throw => lang_hooks_proxy, "anyDeleteSymOrThrow", sig((&any, move string, symbol) -> bool throws TypeError), lowered;
            /// `any_set_key`, throwing the `TypeError` of a refused write.
            any_set_key_or_throw => lang_hooks_proxy, "anySetKeyOrThrow", sig((move any, &any, move any) -> void throws TypeError), lowered;
            /// `any_set_sym`'s.
            any_set_sym_or_throw => lang_hooks_proxy, "anySetSymOrThrow", sig((move any, &string, symbol, move any) -> void throws TypeError), lowered;
            /// `proxy_new_any`'s.
            proxy_new_any_or_throw => lang_hooks_proxy, "proxyNewAnyOrThrow", sig((move any, move any) -> any throws TypeError), lowered;
            /// `Reflect.ownKeys`'s.
            reflect_own_keys_or_throw => lang_proxy_reflect, "reflectOwnKeysOrThrow", sig((&any) -> [union(string, symbol)] throws TypeError), lowered;
            /// `Reflect.deleteProperty`'s.
            reflect_delete_property_or_throw => lang_proxy_reflect, "reflectDeletePropertyOrThrow", sig((&any, &any) -> bool throws TypeError), lowered;
            /// `Reflect.getOwnPropertyDescriptor`'s.
            reflect_get_own_property_descriptor_or_throw => lang_proxy_reflect, "reflectGetOwnPropertyDescriptorOrThrow", sig((move any, &any) -> or_undefined(object("{ value?: any, writable?: boolean, get?: any, set?: any, enumerable?: boolean, configurable?: boolean }")) throws TypeError), lowered;
            /// `Reflect.defineProperty`'s.
            reflect_define_property_or_throw => lang_proxy_reflect, "reflectDefinePropertyOrThrow", sig((move any, &any, move object("{ value?: any, writable?: boolean, get?: any, set?: any, enumerable?: boolean, configurable?: boolean }")) -> bool throws TypeError), lowered;
        }
    };
}
