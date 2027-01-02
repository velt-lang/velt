//! The rows of the hooks of values that may be a `Proxy`: walked, spread, asked for their keys and tags.
//! They end the rows of `std/lang/hooks/` ([`super`]): [`with_proxied_hooks`] gives those to
//! `with_outside_hooks!` with these after them, so the table's order is unchanged.

/// `with_outside_hooks!` over the rows given, then these.
macro_rules! with_proxied_hooks {
    ($($rows:tt)*) => {
        with_outside_hooks! {
            $($rows)*
            /// What a `for...of` over an `any`, or a spread of one, walks in place of a proxy
            /// (`velt_sema` `for_any.rs`).
            proxy_iterable => lang_hooks_proxy_walk, "proxyIterable", sig((move any) -> any throws TypeError);
            /// The same where an error has nowhere to go: it ends the process as uncaught.
            proxy_iterable_uncaught => lang_hooks_proxy_walk, "proxyIterableUncaught", sig((move any) -> any);
            /// The target of a proxy, or the value itself (`Object.getPrototypeOf`, `object_prototypes.rs`):
            /// also in a program that makes no proxy, whose casts make views.
            proxy_target_of => lang_hooks_proxy_walk, "proxyTargetOf", sig((move any) -> any);
            /// `Object.prototype.toString.call(v)` of an `any` where proxies exist: the tag a proxy's own
            /// `[Symbol.toStringTag]` gives, `""` for none (`velt_sema` `object_own.rs`).
            proxy_tag => lang_hooks_proxy_walk, "proxyTag", sig((move any) -> string);
            /// The same where an error has nowhere to go: it ends the process as uncaught.
            proxy_tag_uncaught => lang_hooks_proxy_walk, "proxyTagUncaught", sig((move any) -> string);
            /// `tag`, a class's own, but for a proxy whose `get` trap gave none.
            proxy_own_tag => lang_hooks_proxy_walk, "proxyOwnTag", sig((move any, move string) -> string);
            /// `tag`, a `Date`'s, an `Error`'s or a `RegExp`'s, but for a proxy.
            proxy_kind_tag => lang_hooks_proxy_walk, "proxyKindTag", sig((&any, move string) -> string);
            /// `Array.isArray(o)` of an `any` where proxies exist (`object_builtins.rs`, `dynamic*.rs`).
            any_is_array_proxy => lang_hooks_proxy, "anyIsArrayProxy", sig((&any) -> bool);
            /// `o[k] = v` of an `any` with a key that may be a symbol (`velt_sema` `dynamic_write.rs`).
            any_set_key => lang_hooks_proxy, "anySetKey", sig((move any, &any, move any) -> void);
            /// `o[KEY] = v` of an `any` with a symbol constant `KEY` (`velt_sema` `dynamic_write.rs`).
            any_set_sym => lang_hooks_proxy, "anySetSym", sig((move any, &string, symbol, move any) -> void);
            /// `Object.values(o)` of an `any` that may be a proxy.
            any_values_proxy => lang_hooks_proxy, "anyValuesProxy", sig((move any) -> [any] throws TypeError);
            /// `o.key` of a class getter on an instance brand holding a typed proxy (`proxy_getters.rs`).
            brand_getter_read => lang_hooks_proxy, "brandGetterRead", sig((move any, move string) -> any);
            /// `has_own_property` where proxies exist (`velt_sema` `proxy.rs`, `velt_vir` `any_proxy.rs`).
            has_own_property_proxy => lang_hooks_proxy, "HasOwnPropertyProxy", class, lowered;
            /// A typed proxy as the `any` it is (`velt_sema` `for_in_proxy.rs`).
            proxy_any => lang_hooks_proxy, "proxyAny", sig((move any) -> any);
            /// `"k" in x` of a typed proxy: its `has` trap (`velt_sema` `proxy.rs`).
            proxy_has => lang_hooks_proxy, "proxyHas", sig((&any, move string) -> bool);
            /// `Object.hasOwn(x, k)` of a typed proxy: its `getOwnPropertyDescriptor` trap.
            proxy_has_own_of => lang_hooks_proxy, "proxyHasOwnOf", sig((move any, move string) -> bool);
            /// `Object.keys(x)` of a typed proxy: the keys its traps list (`velt_sema` `proxy.rs`).
            proxy_keys_of => lang_hooks_proxy, "proxyKeysOf", sig((&any) -> [string] throws TypeError);
            /// `new Proxy(target, handler)` with a handler typed `any` (`velt_sema` `proxy.rs`).
            proxy_new_any => lang_hooks_proxy, "proxyNewAny", sig((move any, move any) -> any);
            /// `f.call(o)` of a class's method read through `any`: a proxy `o`'s `get` would run twice.
            proxy_call_check => lang_hooks_proxy, "proxyCallCheck", sig((&any) -> void);
            /// `{ ...o }` of an `any` that may be a proxy: its enumerable own entries, a record's with its symbol keys.
            spread_any_proxy => lang_hooks_proxy, "spreadAnyProxy", sig((&mut Record(string, any), &any) -> void throws TypeError);
            /// The member a symbol constant names, of `{ ...o }` (`record_literal.rs`).
            spread_any_sym => lang_hooks_proxy, "spreadAnySym", sig((&mut Record(string, any), &any, &string, symbol) -> void);
            /// The symbol keys the source of `o` has, of `{ ...o }` of an object converted from it.
            spread_any_source => lang_hooks_proxy, "spreadAnySource", sig((&mut Record(string, any), &any) -> void);
            /// The object whose type names the symbols a proxy lists as its target's, `undefined` for none.
            proxy_symbol_holder => lang_proxy_traps, "proxySymbolHolder", sig((&any) -> any);
            /// `spread_any_sym` of `{ a, ...rest }`: into the rest's object.
            rest_any_sym => lang_hooks_proxy, "restAnySym", sig((&any, &any, &string, symbol) -> void);
            /// `rest_any` in a program that loads `Proxy`.
            rest_any_proxy => lang_hooks_proxy, "restAnyProxy", sig((move any, &any) -> any throws TypeError);
        }
    };
}
