//! The rows of the hooks defined outside `std/lang/hooks/`, next to what they need: a `Proxy`'s
//! array methods, `this` functions, `Set`'s adapter, the string methods called with a `RegExp`,
//! what `velt test`'s generated `main` calls, the records of generated code, typed arrays' bytes,
//! and the `HostRef`s and promises of host functions. None is exported to programs. They end the
//! table's own rows ([`super`]): [`with_outside_hooks`] gives those to
//! `with_proxy_record_hooks!` with these rows after them, so the table's order is unchanged.

/// `with_proxy_record_hooks!` over the rows given, then the rows of the hooks outside
/// `std/lang/hooks/`.
macro_rules! with_outside_hooks {
    ($($rows:tt)*) => {
        with_proxy_record_hooks! {
            $($rows)*
            // Outside lang/hooks, defined where what they need is (none is exported to programs):
            /// An array method read through a proxy or `Array.prototype` (`velt_vir` `any_proxy.rs`).
            array_method => lang_proxy_array, "ArrayMethod", class, lowered;
            /// `Array.prototype[key]` read through `any` (`velt_vir` `any_get_body`).
            array_prototype_member => lang_proxy_array_apply, "arrayPrototypeMember", sig((move string) -> any), lowered;
            /// A method of a `Map`, or with `true` of a `Set`, read as a value through `any` (`velt_vir` `any_collection_methods.rs`).
            collection_method => lang_proxy_collection, "collectionMethod", sig((bool, move string) -> any), lowered;

            // lang/this_fn: a function whose `this` is bound at the call (a global loaded on demand).
            /// `o.m(...args)` of a member read other than as a slot (`object_call_on.rs`, `this_fn_call.rs`).
            call_on => lang_this_fn, "callOn", sig((&any, move any, move [any]) -> any);
            /// `o.m?.(...args)` (`velt_sema` `this_fn_call.rs`).
            call_opt_on => lang_this_fn, "callOptOn", sig((&any, move any, &Fn(() -> [any])) -> any);
            /// A function value whose `this` is bound at the call (`this_fn_expr.rs`, `velt_vir` `this_fn.rs`).
            this_fn => lang_this_fn, "ThisFn", class, lowered;
            /// The one `ThisFn` of a declared function with a `this: any` parameter (`this_fn_expr.rs`).
            this_fn_of => lang_this_fn_declared, "thisFnOf", sig((move string, &Fn(() -> ThisFn)) -> ThisFn);
            /// An object literal's method read as a value through `any`: it, its name, its `length`, whether it takes any `this`.
            literal_method => lang_this_fn_literal_method, "literalMethod", sig((move any, move any, move any, bool) -> any), lowered;

            // collections/set.velt: the adapter of `Set<unknown>` (not exported).
            /// The `Set<unknown>` copy of a set an interface adapter passes (`velt_sema` `iface_adapt.rs`).
            unknown_set_in => collections_set, "unknownSetIn", sig((&unknown) -> Set(unknown));
            /// The elements of that copy written back into the set after the call.
            unknown_set_out => collections_set, "unknownSetOut", sig((&unknown, &Set(unknown)) -> void);

            // text/regex/string_methods.velt: the string methods called with a `RegExp` (`velt_sema`
            // `regex_args.rs`), loaded with `RegExp`.
            /// `s.replace(re, replacement)`.
            replace_reg_exp => text_regex_string_methods, "replaceRegExp", sig((&string, &RegExp, &string) -> string);
            /// `s.replace(re, (match, …) => …)`, the function adapted by sema.
            replace_reg_exp_calling => text_regex_string_methods, "replaceRegExpCalling", sig((&mut string, &mut RegExp, &Fn((RegExpMatch, string) -> string throws any)) -> string throws any);
            /// `s.replaceAll(re, replacement)`.
            replace_all_reg_exp => text_regex_string_methods, "replaceAllRegExp", sig((&string, &RegExp, &string) -> string);
            /// `s.replaceAll(re, (match, …) => …)`.
            replace_all_reg_exp_calling => text_regex_string_methods, "replaceAllRegExpCalling", sig((&mut string, &mut RegExp, &Fn((RegExpMatch, string) -> string throws any)) -> string throws any);
            /// `s.match(re)`.
            match_reg_exp => text_regex_string_methods, "matchRegExp", sig((&string, &RegExp) -> or_null([string]));
            /// `s.matchAll(re)`.
            match_all_reg_exp => text_regex_string_methods, "matchAllRegExp", sig((&string, &RegExp) -> [RegExpMatch]);
            /// `s.search(re)`.
            search_reg_exp => text_regex_string_methods, "searchRegExp", sig((&string, &RegExp) -> i64);
            /// `s.search(re)` with a regex whose class may declare its own `[Symbol.search]`.
            search_reg_exp_value => text_regex_string_methods, "searchRegExpValue", sig((&string, &RegExp) -> f64);
            /// `s.split(re, limit)`.
            split_reg_exp => text_regex_string_methods, "splitRegExp", sig((&string, &RegExp, or_undefined(f64)) -> [string]);

            // test/registry.velt, test/run.velt: what `velt test`'s generated `main` calls (veltc
            // `commands/test/harness.rs`; the loader lets only the harness import these files).
            /// Starts the registrations of the next test file.
            register_file => test_registry, "registerFile", sig((i64) -> void);
            /// Registers a test function of the current file.
            register_test => test_registry, "registerTest", sig((move string, move Fn(() -> void throws unknown)) -> void);
            /// Registers an `async` test function of the current file.
            register_async_test => test_registry, "registerAsyncTest", sig(<A>(move string, move Fn(() -> Promise(A, unknown))) -> void);
            /// Runs the registered tests: the entry of a test program.
            run_registered => test_run, "runRegistered", sig(async () -> void throws union(IoError, JsonError));

            // The record a JSON decoder generated by velt/encoding/json makes of a map
            // (std/encoding/json/generated.velt imports it for the code it generates).
            /// A record of a map's entries in its order (code generated by velt/encoding/json).
            record_from_map => lang_hooks_record, "recordFromMap", sig(<A, B>(move Map(A, B)) -> Record(A, B));
            // The map of a record's entries the comparisons velt/lang/equal generates compare
            // (std/lang/equal/generated.velt imports it for the code it generates).
            /// The map of a record's string-keyed entries (code generated by velt/lang/equal).
            record_entries_of => lang_hooks_record, "recordEntriesOf", sig(<A, B>(&Record(A, B)) -> Map(A, B));

            // lang/typed_array/buffer_view.velt: the bytes of a typed array.
            /// The bytes a typed array or `DataView` passed to a C or host function views (`system_views.rs`).
            view_bytes => lang_typed_array_buffer_view, "viewBytes", sig((&BufferView) -> usize), lowered;

            // host/host_ref.velt: a `HostRef` from and to a host function (velt_vir's lower/host.rs).
            /// The `HostRef` of the slot a host function returned.
            host_ref_of => host_host_ref, "hostRefOf", sig((u32) -> HostRef), lowered;
            /// The `HostRef` of a returned slot, or `null` for 0.
            host_ref_or_null => host_host_ref, "hostRefOrNull", sig((u32) -> or_null(HostRef)), lowered;
            /// The slot of a `HostRef` (0 for `null`) passed to a host function.
            host_ref_handle => host_host_ref, "hostRefHandle", sig((&or_null(HostRef)) -> u32), lowered;
            // host/promise.velt: the promise of an async host function's call (velt_vir's lower/host.rs).
            /// How a host promise settled, as the JS glue writes it.
            host_settled => host_promise, "HostSettled", class, lowered;
            /// The value a host promise fulfills with; an `IoError` when it rejects.
            host_await => host_promise, "hostAwait", sig(async <A>(move Promise(HostSettled(A), never)) -> A throws IoError), lowered;
            /// `host_await` for a host function without a result.
            host_await_void => host_promise, "hostAwaitVoid", sig(async (move Promise(HostSettled(bool), never)) -> void throws IoError), lowered;
            /// `host_await` for a `HostRef` result.
            host_await_ref => host_promise, "hostAwaitRef", sig(async (move Promise(HostSettled(u32), never)) -> HostRef throws IoError), lowered;
            /// `host_await` for a `HostRef | null` result.
            host_await_ref_or_null => host_promise, "hostAwaitRefOrNull", sig(async (move Promise(HostSettled(u32), never)) -> or_null(HostRef) throws IoError), lowered;
        }
    };
}
