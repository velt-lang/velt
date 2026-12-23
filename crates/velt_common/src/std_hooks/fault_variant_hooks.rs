//! The runtime faults' variants' rows of the hook table (`fault_variants.rs`, #3917): each is
//! called in place of the function it names (a hook, or one of `Reflect`'s methods) where a
//! `catch` of the calling function takes what it throws (`velt_vir` `fault_variants.rs`), and
//! throws Node's `TypeError` where that function stops the program. Kept apart from the rest of
//! the table ([`super`]), which [`with_fault_variant_hooks`] gives to `with_ffi_hooks!` with these
//! rows after it.

/// `with_ffi_hooks!` over the rows given, then the variants'.
macro_rules! with_fault_variant_hooks {
    ($($rows:tt)*) => {
        with_ffi_hooks! {
            $($rows)*
            /// `any_delete_proxy`'s.
            any_delete_proxy_or_throw => lang_hooks_proxy_delete, "anyDeleteProxyOrThrow", sig((&any, move any) -> bool throws TypeError), lowered;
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
            reflect_delete_property_or_throw => lang_proxy_reflect, "reflectDeletePropertyOrThrow", sig((&any, move any) -> bool throws TypeError), lowered;
            /// `Reflect.getOwnPropertyDescriptor`'s.
            reflect_get_own_property_descriptor_or_throw => lang_proxy_reflect, "reflectGetOwnPropertyDescriptorOrThrow", sig((move any, &any) -> or_undefined(object("{ value?: any, writable?: boolean, get?: any, set?: any, enumerable?: boolean, configurable?: boolean }")) throws TypeError), lowered;
            /// `Reflect.defineProperty`'s.
            reflect_define_property_or_throw => lang_proxy_reflect, "reflectDefinePropertyOrThrow", sig((move any, move any, move object("{ value?: any, writable?: boolean, get?: any, set?: any, enumerable?: boolean, configurable?: boolean }")) -> bool throws TypeError), lowered;
        }
    };
}
