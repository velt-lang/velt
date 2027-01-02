//! The rows of the hook table for `Object.*` and the other object operations of std code in
//! Velt: those of an `any` (std/lang/hooks/any_object.velt), the spread of a typed proxy
//! (std/lang/hooks/proxy_spread.velt) and the errors of a write to a frozen object
//! (std/lang/hooks/frozen.velt, #2623; `velt_sema` `freezable.rs`: a field write of a freezable
//! type tests the object's frozen mark and calls one, an ordinary throw). Kept apart from the
//! rest of the table ([`super`]), which [`with_object_hooks`] gives on, with these rows after
//! it, to `with_tls_hooks!`.

/// `with_tls_hooks!` over the rows given, then these.
macro_rules! with_object_hooks {
    ($($rows:tt)*) => {
        with_tls_hooks! {
            $($rows)*
            // any_object.velt: `Object.*`, spreads, prototypes and `delete` of an `any`.
            /// The object an object converted from an `any` was converted from (`body/expr/names.rs`).
            any_original => lang_hooks_any_object, "anyOriginal", sig((move any) -> any);
            /// `{ ...o }` of an `any` in an object literal (`velt_sema` `record_literal.rs`).
            spread_any => lang_hooks_any_object, "spreadAny", sig((&mut Record(string, any), &any) -> void);
            /// `{ ...r }` of a `Record<string, V>` of the literal's own type, its only property (`velt_sema` `record_literal.rs`): `r` itself where nothing else reaches it.
            record_from_spread => lang_record_spread, "recordFromSpread", sig(<A>(move Record(string, A)) -> Record(string, A));
            /// The same in a program that loads the properties `Object.defineProperty` defines on records (std/lang/record/symbols.velt): a record with one is copied.
            record_from_spread_defined => lang_record_spread_defined, "recordFromSpreadDefined", sig(<A>(move Record(string, A)) -> Record(string, A));
            /// `const { a, ...rest } = o` of an `any` (`velt_sema` `literal_patterns.rs`).
            rest_any => lang_hooks_any_object, "restAny", sig((&any, &any) -> any throws TypeError);
            /// `Object.hasOwn(o, k)` of an `any` (`velt_sema` `object_own.rs`).
            any_has_own => lang_hooks_any_object, "anyHasOwn", sig((&any, &union(string, symbol)) -> bool);
            /// `o.hasOwnProperty(k)`, `o.propertyIsEnumerable(k)`, and `o.toString()` of an object with
            /// a `[Symbol.toStringTag]`, called through `any` with these arguments (`velt_vir`
            /// `any_object_proto.rs`).
            any_own_has => lang_hooks_any_own, "anyOwnHas", sig((&any, &[any]) -> any), lowered;
            /// `any_own_has` where the program's calls name the key as text alone (`o.hasOwnProperty("k")`).
            any_own_has_named => lang_hooks_any_own, "anyOwnHasNamed", sig((&any, &[any]) -> any), lowered;
            any_own_listed => lang_hooks_any_own, "anyOwnListed", sig((&any, &[any]) -> any), lowered;
            any_own_has_proxy => lang_hooks_any_own_proxy, "anyOwnHasProxy", sig((&any, &[any]) -> any), lowered;
            any_own_listed_proxy => lang_hooks_any_own_proxy, "anyOwnListedProxy", sig((&any, &[any]) -> any), lowered;
            /// `(proxy, name)`: has the proxy's target its own member of that name?
            any_own_shadowed => lang_hooks_any_own_proxy, "anyOwnShadowed", sig((&any, &string) -> bool), lowered;
            any_tag_text => lang_hooks_any_own, "anyTagText", sig((&any, &[any]) -> any), lowered;
            /// `o[i]` of a string an `any` holds (`velt_vir` `any_index_body`).
            any_string_index => lang_hooks_any_methods, "anyCharIndex", sig((&string, f64) -> any), lowered;
            /// Member `k` (one of `Object.keys(o)`) of an `any`: std's `spreadAny` & co. call it, not the compiler.
            any_member => lang_hooks_any_object, "anyMember", sig((&any, &string) -> any);
            /// `Object.values(o)` of an `any` (`velt_sema` `object_keys.rs`).
            any_values => lang_hooks_any_object, "anyValues", sig((&any) -> [any]);
            /// `Object.entries(o)` of an `any` (`velt_sema` `object_keys.rs`).
            any_entries => lang_hooks_any_object, "anyEntries", sig((&any) -> [tuple(string, any)]);
            /// `(names, values, plan, given)`: the attributes of a host element with a spread that may
            /// give names no type has (`velt_sema` `jsx/open_spread.rs`).
            attrs_spread => lang_hooks_attrs_spread, "attrsSpread", sig(<A>(&mut [string], &mut [A], &[string], &[[tuple(string, any)]], bool) -> void throws TypeError);
            /// `Object.getPrototypeOf(v)` of an `any`: sema writes the class dispatch (`object_prototypes.rs`).
            any_prototype_of => lang_hooks_class_object, "anyPrototypeOf", sig((&any) -> or_null(ObjectPrototype) throws TypeError);
            /// `Object.getPrototypeOf(v)` of an `any` holding no class instance (`object_prototypes.rs`).
            any_prototype => lang_hooks_any_object, "anyPrototype", sig((&any) -> or_null(ObjectPrototype) throws TypeError);
            /// `Object.getPrototypeOf(r)` of an `any` holding a record.
            any_record_prototype => lang_hooks_any_object, "anyRecordPrototype", sig((&any) -> or_null(ObjectPrototype));
            /// `Object.prototype.toString.call(v)` of an `any`: the text in its class's table, else by class.
            any_instance_tag => lang_hooks_class_object, "anyInstanceTag", sig((&any) -> string throws TypeError);
            /// The same: sema writes the class dispatch (`object_own.rs`).
            any_instance_tag_by_class => lang_hooks_class_object, "anyInstanceTagByClass", sig((&any) -> string throws TypeError);
            /// The same in a program with `Proxy`, of a value whose traps gave no tag.
            any_target_tag => lang_hooks_class_object, "anyTargetTag", sig((&any) -> string throws TypeError);
            /// The same: sema writes the class dispatch.
            any_target_tag_by_class => lang_hooks_class_object, "anyTargetTagByClass", sig((&any) -> string throws TypeError);
            /// `Object.prototype.toString.call(v)` of an `any` holding no class instance (`object_own.rs`).
            any_object_tag => lang_hooks_any_object, "anyObjectTag", sig((&any) -> string);
            /// `Object.prototype.toString.call(v)` of an instance whose tag Velt doesn't know: an error.
            any_tag_unsupported => lang_hooks_any_object, "anyTagUnsupported", sig((&string) -> string throws TypeError);
            /// `v.constructor.name` of an `any`: the name in its class's table, else by class.
            any_constructor_name => lang_hooks_class_object, "anyConstructorName", sig((&any) -> string throws TypeError);
            /// The same: sema writes the class dispatch (`velt_sema` `ctor_name.rs`).
            any_constructor_name_by_class => lang_hooks_class_object, "anyConstructorNameByClass", sig((&any) -> string throws TypeError);
            /// `v.constructor.name` of an `any` holding no class instance (`velt_sema` `ctor_name.rs`).
            any_ctor_name => lang_hooks_any_object, "anyCtorName", sig((&any) -> string throws TypeError);
            /// `v.constructor.name` of an instance whose constructor Velt doesn't name: an error.
            any_ctor_name_unsupported => lang_hooks_any_object, "anyCtorNameUnsupported", sig((&string) -> string);
            /// `delete o.k` / `delete o[k]` of an `any` that is no proxy (`velt_sema` `proxy.rs`).
            any_delete_member => lang_hooks_any_object, "anyDeleteMember", sig((&any, &any) -> bool throws TypeError);
            /// `delete o.k` / `delete o[k]` of an `any` that is no proxy, strict code: `""`, or the
            /// message of Node's `TypeError` the site throws (`velt_sema` `proxy.rs`).
            any_delete_checked => lang_hooks_any_object, "anyDeleteChecked", sig((&any, &any) -> string throws TypeError);
            /// `delete o.k` / `delete o[k]` of an `any` that is no proxy, strict code, in a program that
            /// defines no properties: Node's `TypeError` as a runtime fault (`text_faults.rs`).
            any_delete_fault => lang_hooks_any_object, "anyDeleteFault", sig((&any, &any) -> bool throws TypeError);
            /// `Object.prototype.hasOwnProperty` as a value (`object_prototypes.rs`, `velt_vir` `any_proxy.rs`).
            has_own_property => lang_hooks_any_object, "HasOwnProperty", class, lowered;

            // proxy_spread.velt: the spread of a typed proxy.
            /// `{ ...x }` of a typed proxy into an object of a fixed shape: its entries, read once
            /// but for the keys given (`velt_sema` `spread_proxy.rs`).
            proxy_spread => lang_hooks_proxy_spread, "proxySpread", sig((move any, &string) -> [any] throws TypeError);
            /// The same where a trap's error has nowhere to go: it ends the process as uncaught.
            proxy_spread_uncaught => lang_hooks_proxy_spread, "proxySpreadUncaught", sig((move any, &string) -> [any]);
            /// Is a key one of those entries?
            proxy_spread_has => lang_hooks_proxy_spread, "proxySpreadHas", sig((&[any], &string) -> bool);
            /// The value of a key in those entries.
            proxy_spread_get => lang_hooks_proxy_spread, "proxySpreadGet", sig((&[any], &string) -> any);
            /// Those entries by the names given (then the keys left out): each one's place among
            /// them and its value, for an object lowering makes of them (`velt_vir`
            /// `spread_source.rs`).
            proxy_spread_fields => lang_hooks_proxy_spread, "proxySpreadFields", sig((move any, &string, &string) -> [any] throws TypeError);
            /// The same where a trap's error has nowhere to go.
            proxy_spread_fields_uncaught => lang_hooks_proxy_spread, "proxySpreadFieldsUncaught", sig((move any, &string, &string) -> [any]);
            /// The order of those entries, as a key order word of the names given.
            proxy_spread_order => lang_hooks_proxy_spread, "proxySpreadOrder", sig((&[any], &[string]) -> u64);

            // proxy_literal.velt: a literal with an accessor whose key is known at run time, on demand.
            /// The object of the literal, from three elements for each property (`velt_sema`
            /// `run_time_accessors.rs`).
            literal_object => lang_hooks_proxy_literal, "literalObject", sig((&[any]) -> any throws TypeError);

            // timer_callback.velt: a timer's callback held as `any`, on demand.
            /// The callback itself, or Node's `TypeError` where it is no function (`velt_sema`
            /// `timer_task.rs`).
            timer_callback => lang_hooks_timer_callback, "timerCallback", sig((move any) -> any throws TypeError);

            // frozen.velt: a write to a field of a frozen object (`Object.freeze`), on demand.
            /// A write to a field of a frozen object: Node's `TypeError` of a strict-mode write.
            frozen_write_error => lang_hooks_frozen, "frozenWriteError", sig((&string) -> void throws TypeError);
            /// `Object.defineProperty` of a frozen object's field: Node's `TypeError`.
            frozen_define_error => lang_hooks_frozen, "frozenDefineError", sig((&string) -> void throws TypeError);
            /// A write adding an absent optional field to a frozen object: Node's `TypeError`.
            frozen_add_error => lang_hooks_frozen, "frozenAddError", sig((&string) -> void throws TypeError);
            /// `Object.defineProperty` of an absent optional field on a frozen object.
            frozen_define_add_error => lang_hooks_frozen, "frozenDefineAddError", sig((&string) -> void throws TypeError);
            /// `delete` of an optional field a frozen object has: Node's `TypeError`.
            frozen_delete_error => lang_hooks_frozen, "frozenDeleteError", sig((&string) -> void throws TypeError);
            /// A write of a frozen array (#3513): Node's `TypeError`, or nothing where Node's
            /// algorithm writes nothing (`velt_sema` `frozen_array.rs`).
            frozen_array_write => lang_hooks_frozen, "frozenArrayWrite", sig((&string, f64, f64, f64, f64, f64) -> void throws TypeError);
            /// A write of a frozen array that always fails: Node's `TypeError`.
            frozen_array_fail => lang_hooks_frozen, "frozenArrayFail", sig((&string, f64, f64, f64, f64, f64) -> never throws TypeError);
            /// The message of that `TypeError`, for a write through `any` (`velt_vir`
            /// `any_frozen_array.rs`).
            frozen_array_refusal => lang_hooks_frozen, "frozenArrayRefusal", sig((&string, f64, f64, f64, f64, f64) -> string), lowered, constructs(Refusals);
        }
    };
}
