//! The standard library modules the compiler knows by name, in one table
//! (docs/internals/design/std-layout.md §5), the prelude's load order (§4) and which std files
//! user code may import (§2).
//! CONTRACT FILE — changes need maintainer review (docs/internals/contracts/README.md).
//!
//! Each entry names a module by its path below the std root (`prelude/map` for
//! `std/prelude/map.velt`, `lang/proxy` for `std/lang/proxy/index.velt`). The compiler spells a
//! module's canonical path (`"std/lang/proxy"`), a definition's qualified name
//! (`"std/lang/proxy::Proxy"`) or a module's import specifier (`"velt/jsx"`) only through the
//! macros below, never as a string literal of its own, so moving a std file changes this table
//! and nothing else. A test checks that every entry names a file of `std/`.
//!
//! ```
//! use velt_common::{std_dir, std_item, std_module, std_rel, std_specifier};
//! assert_eq!(std_rel!(lang_proxy), "lang/proxy");
//! assert_eq!(std_module!(lang_proxy), "std/lang/proxy");
//! assert_eq!(std_item!(lang_proxy, "Proxy"), "std/lang/proxy::Proxy");
//! assert_eq!(std_dir!(prelude), "std/prelude/");
//! assert_eq!(std_specifier!(jsx), "velt/jsx");
//! ```

/// The prefix of every std module's canonical path: `std/fs` is the module `velt/fs`.
pub const CANONICAL_PREFIX: &str = "std/";

/// The prefix of every std import specifier (`velt/fs`).
pub const SPECIFIER_PREFIX: &str = "velt/";

/// Whether canonical module path or qualified name `name` belongs to the standard library.
pub fn is_std(name: &str) -> bool {
    name.starts_with(CANONICAL_PREFIX)
}

/// The import specifier of the std module with canonical path `canonical` (`std/fs` →
/// `velt/fs`, `std/fs/index` → `velt/fs`); `None` outside std.
pub fn specifier(canonical: &str) -> Option<String> {
    let rel = canonical.strip_prefix(CANONICAL_PREFIX)?;
    let rel = rel.strip_suffix("/index").unwrap_or(rel);
    Some(format!("{SPECIFIER_PREFIX}{rel}"))
}

macro_rules! table {
    ($($(#[doc = $doc:literal])* $name:ident => $rel:literal,)*) => {
        /// The table: `std_rel!(name)` is entry `name`'s path below the std root
        /// (`std_rel!(lang_proxy)` is `"lang/proxy"`). The other forms: [`std_module!`],
        /// [`std_item!`], [`std_dir!`], [`std_specifier!`].
        #[macro_export]
        macro_rules! std_rel {
            $( ($name) => { $rel }; )*
        }

        /// Every entry, `(name, path below the std root)`, in table order: for tools and tests
        /// that read the macros' uses in source text ([`rel`]).
        pub const ENTRIES: &[(&str, &str)] = &[$((stringify!($name), $rel)),*];
    };
}

table! {
    // The prelude (loaded into every program, never imported).
    /// The prelude's folder.
    prelude => "prelude",
    prelude_array => "prelude/array",
    prelude_array_nested => "prelude/array_nested",
    prelude_bigint_convert => "prelude/bigint/convert",
    prelude_bits => "prelude/bits",
    prelude_compare => "prelude/compare",
    prelude_console_format => "prelude/console_format",
    prelude_error => "prelude/errors",
    prelude_int_arith => "prelude/int_arith",
    prelude_int_arith_wide => "prelude/int_arith_wide",
    /// The globals loaded on demand (`prelude/global/*.velt`).
    prelude_global => "prelude/global",
    prelude_iter => "prelude/iter",
    prelude_json => "prelude/json/json",
    prelude_json_any => "prelude/json/json_any",
    prelude_json_error => "prelude/json/json_error",
    prelude_json_layout => "prelude/json/layout",
    prelude_json_this_walk => "prelude/json/this_walk",
    prelude_json_value => "prelude/json/json_value",
    prelude_map => "prelude/map",
    prelude_map_utf8 => "prelude/map_utf8",
    prelude_math => "prelude/math",
    prelude_process => "prelude/process",
    prelude_promise => "prelude/promise",
    prelude_record => "prelude/record",
    prelude_record_walk => "prelude/record_walk",
    prelude_async_generator => "prelude/async_generator",
    prelude_atomic => "prelude/atomic",
    prelude_sync => "prelude/sync",
    prelude_weak => "prelude/weak",
    prelude_weak_ref => "prelude/weak_ref",
    prelude_weak_set => "prelude/weak_set",

    // What implements the language and its globals (never imported by user code).
    lang => "lang",
    /// The compiler's hooks: std functions lowering calls (`std_hooks.rs`; std-layout.md §10b).
    lang_hooks => "lang/hooks",
    lang_hooks_adapt => "lang/hooks/adapt",
    lang_hooks_any_array_methods => "lang/hooks/any_array_methods",
    lang_hooks_any_elements => "lang/hooks/any_elements",
    lang_hooks_any_generator_view => "lang/hooks/any_generator_view",
    lang_hooks_any_generators => "lang/hooks/any_generators",
    lang_hooks_any_memo => "lang/hooks/any_memo",
    lang_hooks_any_methods => "lang/hooks/any_methods",
    lang_hooks_any_object => "lang/hooks/any_object",
    lang_hooks_any_sym => "lang/hooks/any_sym",
    lang_hooks_any_ops => "lang/hooks/any_ops",
    lang_hooks_any_own => "lang/hooks/any_own",
    lang_hooks_any_own_proxy => "lang/hooks/any_own_proxy",
    lang_hooks_any_promise => "lang/hooks/any_promise",
    lang_hooks_any_record => "lang/hooks/any_record",
    lang_hooks_any_string_patterns => "lang/hooks/any_string_patterns",
    lang_hooks_any_text => "lang/hooks/any_text",
    lang_hooks_any_values => "lang/hooks/any_values",
    lang_hooks_any_walk => "lang/hooks/any_walk",
    lang_hooks_any_walker => "lang/hooks/any_walker",
    lang_hooks_array => "lang/hooks/array",
    lang_hooks_array_view => "lang/hooks/array_view",
    lang_hooks_array_view_bytes => "lang/hooks/array_view_bytes",
    lang_hooks_array_view_original => "lang/hooks/array_view_original",
    lang_hooks_array_view_sort => "lang/hooks/array_view_sort",
    lang_hooks_assertion => "lang/hooks/assertion",
    lang_hooks_async_iter => "lang/hooks/async_iter",
    lang_hooks_attrs_spread => "lang/hooks/attrs_spread",
    lang_hooks_class_object => "lang/hooks/class_object",
    lang_hooks_class_statics => "lang/hooks/class_statics",
    lang_hooks_cycles => "lang/hooks/cycles",
    lang_hooks_cycles_due => "lang/hooks/cycles_due",
    lang_hooks_deep_eq => "lang/hooks/deep_eq",
    lang_hooks_drop_queue => "lang/hooks/drop_queue",
    lang_hooks_stack => "lang/hooks/stack",
    lang_hooks_many_walk => "lang/hooks/many_walk",
    lang_hooks_error => "lang/hooks/error",
    lang_hooks_thrown => "lang/hooks/thrown",
    lang_hooks_fn_props => "lang/hooks/fn_props",
    lang_hooks_added_props => "lang/hooks/added_props",
    lang_hooks_extra_keys => "lang/hooks/extra_keys",
    lang_hooks_extra_source => "lang/hooks/extra_source",
    lang_hooks_extra_inspect => "lang/hooks/extra_inspect",
    lang_hooks_extra_into => "lang/hooks/extra_into",
    lang_hooks_extra_names => "lang/hooks/extra_names",
    lang_hooks_timer_callback => "lang/hooks/timer_callback",
    lang_hooks_clock => "lang/hooks/clock",
    lang_hooks_date_zone_name => "lang/hooks/date_zone_name",
    lang_hooks_mutex => "lang/hooks/mutex",
    lang_hooks_mutex_slow => "lang/hooks/mutex_slow",
    lang_hooks_mutex_held => "lang/hooks/mutex_held",
    lang_hooks_heap => "lang/hooks/heap",
    lang_hooks_exit => "lang/hooks/exit",
    lang_hooks_iter => "lang/hooks/iter",
    lang_hooks_json => "lang/hooks/json",
    lang_hooks_json_fault => "lang/hooks/json_fault",
    lang_hooks_json_replace => "lang/hooks/json_replace",
    lang_hooks_json_revive => "lang/hooks/json_revive",
    lang_hooks_locale_case => "lang/hooks/locale_case",
    lang_hooks_locale_compare => "lang/hooks/locale_compare",
    lang_hooks_console_format_plan => "lang/hooks/console_format_plan",
    lang_hooks_console_format_scalars => "lang/hooks/console_format_scalars",
    lang_hooks_console_format_typed => "lang/hooks/console_format_typed",
    lang_hooks_console_format_value => "lang/hooks/console_format_value",
    lang_hooks_inspect => "lang/hooks/inspect",
    lang_hooks_inspect_cycles => "lang/hooks/inspect_cycles",
    lang_hooks_inspect_error => "lang/hooks/inspect_error",
    lang_hooks_inspect_layout => "lang/hooks/inspect_layout",
    lang_hooks_inspect_layout_text => "lang/hooks/inspect_layout_text",
    lang_hooks_inspect_quote => "lang/hooks/inspect_quote",
    lang_hooks_math_f32 => "lang/hooks/math_f32",
    lang_hooks_math_f32_exp => "lang/hooks/math_f32_exp",
    lang_hooks_math_f32_log => "lang/hooks/math_f32_log",
    lang_hooks_math_f32_trig => "lang/hooks/math_f32_trig",
    lang_hooks_module_blocks => "lang/hooks/module_blocks",
    lang_hooks_never_args => "lang/hooks/never_args",
    lang_hooks_number => "lang/hooks/number",
    lang_hooks_int_store => "lang/hooks/int_store",
    lang_hooks_number_digits => "lang/hooks/number_digits",
    lang_hooks_number_parse => "lang/hooks/number_parse",
    lang_hooks_number_shortest => "lang/hooks/number_shortest",
    lang_hooks_number_float => "lang/hooks/number_float",
    lang_hooks_number_text => "lang/hooks/number_text",
    lang_hooks_number_write => "lang/hooks/number_write",
    lang_hooks_out_native => "lang/hooks/out_native",
    lang_hooks_pow => "lang/hooks/pow",
    lang_hooks_pow_int => "lang/hooks/pow_int",
    lang_hooks_prebuilt_probe => "lang/hooks/prebuilt_probe",
    lang_hooks_process => "lang/hooks/process",
    lang_hooks_process_argv => "lang/hooks/process_argv",
    lang_hooks_process_env => "lang/hooks/process_env",
    lang_hooks_process_statics => "lang/hooks/process_statics",
    lang_hooks_program_thread => "lang/hooks/program_thread",
    lang_hooks_stdout => "lang/hooks/stdout",
    lang_hooks_cpu => "lang/hooks/cpu",
    lang_hooks_cpu_found => "lang/hooks/cpu_found",
    lang_hooks_frozen => "lang/hooks/frozen",
    lang_hooks_any_args => "lang/hooks/any_args",
    lang_hooks_any_range => "lang/hooks/any_range",
    lang_hooks_range_array => "lang/hooks/range_array",
    lang_hooks_range_date => "lang/hooks/range_date",
    lang_hooks_range_fixed => "lang/hooks/range_fixed",
    lang_hooks_range_iter => "lang/hooks/range_iter",
    lang_hooks_range_number => "lang/hooks/range_number",
    lang_hooks_range_text => "lang/hooks/range_text",
    lang_hooks_proxy => "lang/hooks/proxy",
    lang_hooks_proxy_delete => "lang/hooks/proxy_delete",
    lang_hooks_proxy_walk => "lang/hooks/proxy_walk",
    lang_hooks_proxy_literal => "lang/hooks/proxy_literal",
    lang_hooks_proxy_spread => "lang/hooks/proxy_spread",
    lang_hooks_proxy_equal => "lang/hooks/proxy_equal",
    lang_hooks_proxy_json => "lang/hooks/proxy_json",
    lang_hooks_proxy_record => "lang/hooks/proxy_record",
    lang_hooks_record => "lang/hooks/record",
    lang_hooks_record_shaped => "lang/hooks/record_shaped",
    lang_hooks_sched => "lang/hooks/sched",
    lang_hooks_sched_all => "lang/hooks/sched_all",
    lang_hooks_sched_blocking => "lang/hooks/sched_blocking",
    lang_hooks_sched_cells => "lang/hooks/sched_cells",
    lang_hooks_sched_foreign_loop => "lang/hooks/sched_foreign_loop",
    lang_hooks_sched_foreign_loop_turn => "lang/hooks/sched_foreign_loop_turn",
    lang_hooks_sched_library => "lang/hooks/sched_library",
    lang_hooks_sched_host => "lang/hooks/sched_host",
    lang_hooks_sched_io => "lang/hooks/sched_io",
    lang_hooks_sched_node_report => "lang/hooks/sched_node_report",
    lang_hooks_sched_node_handed => "lang/hooks/sched_node_handed",
    lang_hooks_sched_node_transfer => "lang/hooks/sched_node_transfer",
    lang_hooks_sched_race => "lang/hooks/sched_race",
    lang_hooks_sched_share => "lang/hooks/sched_share",
    lang_hooks_share_off => "lang/hooks/share_off",
    lang_hooks_sched_share_alias => "lang/hooks/sched_share_alias",
    lang_hooks_sched_spawn => "lang/hooks/sched_spawn",
    lang_hooks_sched_yield => "lang/hooks/sched_yield",
    lang_hooks_str_core => "lang/hooks/str_core",
    lang_hooks_str_key => "lang/hooks/str_key",
    lang_hooks_str_order => "lang/hooks/str_order",
    lang_hooks_panic => "lang/hooks/panic",
    lang_hooks_panic_parts => "lang/hooks/panic_parts",
    lang_hooks_string => "lang/hooks/string",
    lang_hooks_string_number => "lang/hooks/string_number",
    lang_hooks_syntax => "lang/hooks/syntax",
    lang_hooks_transfer => "lang/hooks/transfer",
    lang_hooks_transfer_watch => "lang/hooks/transfer_watch",
    lang_hooks_tuple_elements => "lang/hooks/tuple_elements",
    lang_hooks_tuple_view => "lang/hooks/tuple_view",
    lang_hooks_uncaught => "lang/hooks/uncaught",
    lang_hooks_unwind => "lang/hooks/unwind",
    lang_hooks_views => "lang/hooks/views",
    lang_hooks_weak => "lang/hooks/weak",
    lang_import_meta => "lang/import_meta",
    /// The compiler's intrinsics, declared (`@intrinsic declare function`; std-layout.md §10).
    lang_intrinsics => "lang/intrinsics",
    /// The compile-time decorators the compiler acts on (`@inline`, `@intrinsic`; #2203).
    lang_intrinsics_decorators => "lang/intrinsics/decorators",
    lang_promise_aggregate_error => "lang/promise/aggregate_error",
    lang_promise_settle => "lang/promise/settle",
    lang_proxy => "lang/proxy",
    lang_proxy_array => "lang/proxy/array",
    lang_proxy_array_apply => "lang/proxy/array_apply",
    lang_proxy_collection => "lang/proxy/collection",
    lang_proxy_descriptor => "lang/proxy/descriptor",
    lang_proxy_keys => "lang/proxy/keys",
    lang_proxy_reflect => "lang/proxy/reflect",
    lang_proxy_traps => "lang/proxy/traps",
    lang_suppressed_error => "lang/suppressed_error",
    /// The prelude `Map`'s internals (std/lang/map/*.velt).
    lang_map => "lang/map",
    lang_map_gone => "lang/map/gone",
    lang_map_iterator_helper => "lang/map/iterator_helper",
    lang_map_iterator_helpers => "lang/map/iterator_helpers",
    lang_map_iterator_slices => "lang/map/iterator_slices",
    lang_map_live => "lang/map/live",
    lang_map_order => "lang/map/order",
    lang_map_spread => "lang/map/spread",
    lang_map_table => "lang/map/table",
    lang_map_visit => "lang/map/visit",
    lang_math_fma_check => "lang/math/fma_check",
    lang_record => "lang/record",
    lang_record_any_syms => "lang/record/any_syms",
    lang_record_defined_any => "lang/record/defined_any",
    lang_record_frozen => "lang/record/frozen",
    lang_record_reflect => "lang/record/reflect",
    lang_record_symbol_in => "lang/record/symbol_in",
    lang_record_spread => "lang/record/spread",
    lang_record_spread_defined => "lang/record/spread_defined",
    lang_sort => "lang/sort",
    lang_sort_stable => "lang/sort/stable",
    lang_string_case => "lang/string/case",
    lang_string_collate => "lang/string/collate",
    lang_string_fill => "lang/string/fill",
    lang_string_join => "lang/string/join",
    lang_string_positions => "lang/string/positions",
    lang_string_replace => "lang/string/replace",
    lang_string_search => "lang/string/search",
    lang_string_split => "lang/string/split",
    lang_string_trim => "lang/string/trim",
    lang_symbol => "lang/symbol",
    lang_symbol_registry => "lang/symbol/registry",
    lang_this_fn => "lang/this_fn",
    lang_this_fn_declared => "lang/this_fn/declared",
    lang_this_fn_literal_method => "lang/this_fn/literal_method",
    lang_typed_array => "lang/typed_array",
    lang_typed_array_apply_list => "lang/typed_array/apply_list",
    lang_typed_array_base => "lang/typed_array/base",
    lang_typed_array_buffer_view => "lang/typed_array/buffer_view",
    lang_bytes_view_bytes => "lang/bytes/view_bytes",
    lang_bytes_range_text => "lang/bytes/range_text",
    lang_bytes_encoded_text => "lang/bytes/encoded_text",
    lang_typed_array_core => "lang/typed_array/core",
    lang_typed_array_native_inspect => "lang/typed_array/native_inspect",
    lang_typed_array_named_inspect => "lang/typed_array/named_inspect",
    lang_typed_array_typed_inspect => "lang/typed_array/typed_inspect",

    // Modules and their files that lowering and the checks know.
    collections => "collections",
    collections_set => "collections/set",
    encoding_json_reader => "encoding/json/reader",
    encoding_json_writer => "encoding/json/writer",
    encoding_json_generated => "encoding/json/generated",
    encoding_text => "encoding/text",
    /// `velt/arch/x86`, `velt/arch/arm`: a class per CPU feature with its `isSupported()` check
    /// (docs/internals/design/package-machine-code.md §2), which sema knows by these folders.
    arch_x86 => "arch/x86",
    arch_arm => "arch/arm",
    /// `velt/ffi`: what crosses to C functions (`declare c`, docs/internals/design/c-ffi.md).
    ffi => "ffi",
    ffi_ptr => "ffi/ptr",
    ffi_c_function => "ffi/c_function",
    ffi_native_callback => "ffi/native_callback",
    /// `NativeHandle<T>` and `HandleClosed` (#2187 step 6).
    ffi_native_handle => "ffi/native_handle",
    ffi_handle_closed => "ffi/handle_closed",
    /// `declare c async`: a C call on its library's pool (#2187 step 6).
    ffi_native_call => "ffi/native_call",
    /// `declare c async` with a `Completion<R>`: native code completes the call (#2187 step 6).
    ffi_native_complete => "ffi/native_complete",
    ffi_completion => "ffi/completion",
    ffi_callback_context => "ffi/callback_context",
    ffi_c_str => "ffi/c_str",
    ffi_callback_slots => "ffi/callback_slots",
    ffi_str_bytes => "ffi/str_bytes",
    ffi_c_string => "ffi/c_string",
    ffi_out => "ffi/out",
    ffi_ref => "ffi/ref",
    ffi_export => "ffi/export",
    ffi_c_var_args => "ffi/c_var_args",
    ffi_pinned_buffer => "ffi/pinned_buffer",
    ffi_lease => "ffi/lease",
    ffi_readonly_lease => "ffi/readonly_lease",
    ffi_owned_lease => "ffi/owned_lease",
    ffi_held_lease => "ffi/held_lease",
    ffi_held_ptr => "ffi/held_ptr",
    /// `velt/gpu`: `@gpu`, `gpuCode` and what a call of it compiles to (docs/internals/design/gpu.md).
    gpu => "gpu",
    gpu_gpu => "gpu/gpu",
    gpu_code => "gpu/code",
    gpu_vec2f => "gpu/vec2f",
    gpu_vec3f => "gpu/vec3f",
    gpu_vec4f => "gpu/vec4f",
    gpu_mat3f => "gpu/mat3f",
    gpu_mat4f => "gpu/mat4f",
    gpu_vec2i => "gpu/vec2i",
    gpu_vec3i => "gpu/vec3i",
    gpu_vec4i => "gpu/vec4i",
    gpu_vec2b => "gpu/vec2b",
    gpu_vec3b => "gpu/vec3b",
    gpu_vec4b => "gpu/vec4b",
    gpu_fract => "gpu/fract",
    gpu_atomic_add => "gpu/atomic_add",
    gpu_blend => "gpu/blend",
    gpu_pow => "gpu/pow",
    gpu_numbers => "gpu/numbers",
    gpu_pack => "gpu/pack",
    gpu_texture_2d => "gpu/texture_2d",
    gpu_writable_texture_2d => "gpu/writable_texture_2d",
    gpu_sampler => "gpu/sampler",
    gpu_depth_texture_2d_array => "gpu/depth_texture_2d_array",
    gpu_depth_texture_2d => "gpu/depth_texture_2d",
    gpu_depth_texture_multisampled_2d => "gpu/depth_texture_multisampled_2d",
    gpu_texture_2d_array => "gpu/texture_2d_array",
    gpu_writable_texture_2d_array => "gpu/writable_texture_2d_array",
    gpu_texture_cube => "gpu/texture_cube",
    gpu_compare_sampler => "gpu/compare_sampler",
    /// `velt/host`: `HostRef`, the handle to a JS value host functions pass (https://veltlang.com/docs/reference/host-functions/).
    host => "host",
    host_host_ref => "host/host_ref",
    host_promise => "host/promise",
    /// `IoError`, what an async host function's promise rejects with.
    io_error => "io/error",
    io_streams => "io/streams",
    /// The default JSX provider (`jsxImportSource`).
    jsx => "jsx",
    /// `velt/math`'s `BigInt`, whose operators take BigInt operands only (sema
    /// `body/expr/operator_bigint.rs` names the fix for a mixed one).
    math_bigint => "math/bigint",
    net_dns_lookup_sched => "net/dns/lookup_sched",
    /// The TLS engine behind a handle, whose hooks one prebuilt object serves (`std_hooks/prebuilt.rs`).
    net_tls_engine_client => "net/tls/engine_client",
    net_tls_engine_handle => "net/tls/engine_handle",
    net_tls_engine_server => "net/tls/engine_server",
    net_tls_fd_client => "net/tls/fd_client",
    net_tls_fd_server => "net/tls/fd_server",
    /// `ClientGoneError` and `BodyTooLarge`, which end only the task they are uncaught in.
    net_http_client_gone => "net/http/client_gone",
    net_http_body_too_large => "net/http/body_too_large",
    /// The folder of the `fetch` classes (`Headers`, `Request`, `Response`, `Blob`).
    net_http_fetch => "net/http/fetch",
    net_http_fetch_response => "net/http/fetch/response",
    net_url => "net/url",
    /// The interfaces of the operator methods `velt/ops` exports (sema `collect/operators.rs`).
    ops_operators => "ops/operators",
    process_child_reactor => "process/child/child_reactor",
    process_stdout => "process/stdout",
    simd => "simd",
    simd_aes => "simd/aes",
    simd_bf16x8 => "simd/bf16x8",
    simd_clmul => "simd/clmul",
    simd_sha => "simd/sha",
    sync_channel => "sync/channel",
    sync_epoch => "sync/epoch",
    sync_epoch_reclaim => "sync/epoch/reclaim",
    /// The test runner's module, also `vitest`.
    test => "test",
    test_registry => "test/registry",
    test_run => "test/run",
    task_install => "task/install",
    task_signal => "task/signal",
    text_regex_engine => "text/regex/engine",
    text_regex_regexp => "text/regex/regexp",
    text_regex_regexp_inspect => "text/regex/regexp_inspect",
    text_regex_regexp_match => "text/regex/regexp_match",
    text_regex_string_methods => "text/regex/string_methods",
    text_string_builder => "text/string_builder",
}

/// The path below the std root of the table entry named `name` (`"lang_proxy"` →
/// `"lang/proxy"`), for code that reads the macros' uses as text.
pub fn rel(name: &str) -> Option<&'static str> {
    let (_, rel) = ENTRIES.iter().find(|(n, _)| *n == name)?;
    Some(rel)
}

/// The canonical module path of table entry `name`: `std_module!(lang_proxy)` is
/// `"std/lang/proxy"`. A literal, usable in `const`s, `concat!` and patterns.
#[macro_export]
macro_rules! std_module {
    ($name:ident) => {
        concat!("std/", $crate::std_rel!($name))
    };
}

/// The qualified name of definition `item` of table entry `name`: `std_item!(lang_proxy,
/// "Proxy")` is `"std/lang/proxy::Proxy"` (a method: `"Proxy.from"`).
#[macro_export]
macro_rules! std_item {
    ($name:ident, $item:literal) => {
        concat!("std/", $crate::std_rel!($name), "::", $item)
    };
}

/// The prefix of the modules in table entry `name`'s folder: `std_dir!(prelude)` is
/// `"std/prelude/"`.
#[macro_export]
macro_rules! std_dir {
    ($name:ident) => {
        concat!("std/", $crate::std_rel!($name), "/")
    };
}

/// The modules that implement `Proxy` and `Reflect` (std/lang/proxy, apart from the array
/// methods of array.velt): their operations on `any` throw what a proxy's traps throw, as a user module's
/// do (sema `proxy.rs`, lowering's `proxy_routes`), and their function types are trap sites (`ProxyHandler`).
pub const PROXY_MODULES: [&str; 6] = [
    "std/lang/proxy",
    "std/lang/proxy/descriptor",
    "std/lang/proxy/keys",
    "std/lang/proxy/reflect",
    "std/lang/proxy/traps",
    "std/lang/hooks/any_walker",
];

/// The array methods a proxy of an array runs generically (std/lang/proxy/array_names.velt's
/// `arrayMethodName`): a call `o.m(args)` through `any` with one of these names throws what
/// `[PROXY_GET]` and `[PROXY_ARRAY_CALL]` throw (sema `proxy.rs`, lowering's
/// `proxy_member_call.rs`).
pub const PROXY_ARRAY_METHODS: [&str; 18] = [
    "push",
    "pop",
    "shift",
    "unshift",
    "splice",
    "map",
    "filter",
    "forEach",
    "some",
    "every",
    "find",
    "includes",
    "indexOf",
    "lastIndexOf",
    "join",
    "slice",
    "reverse",
    "sort",
];

/// The member names a call `o.m(args)` on a proxy of a function reads itself (`call`, `apply`
/// and `bind`, velt_vir `proxy_apply.rs` `proxy_fn_keys`): such a call is left to the proxy's
/// call slot.
pub const PROXY_FN_KEYS: [&str; 3] = ["call", "apply", "bind"];

/// The standard library modules (and a function of one) that call functions through `any` on their
/// caller's behalf (`callOn` for `o[k](...)`, a `ThisFn`'s `apply`, an object literal's method read
/// as a value (`literalMethod`), `Reflect.set`'s write, which runs a setter, a callback of `then`,
/// `catch` and `finally` on a promise held as `any`, a helper's `toArray()` for a spread of an
/// `any`, a generator's `next()` and `return()` for a spread or an array pattern of one (or of
/// another iterator), or for one a typed function returns, the callback or comparator of an array
/// method run on a proxy, those of the built-in methods of a value held as `any` (an array's, a
/// `Map`'s and a `Set`'s, a string's `replace`), the accessors of an object literal whose keys are
/// known at run time, the function `toJSON` an object of the program has as a member, the
/// `[Symbol.iterator]()` of a class that extends `Set` for a loop over one held as `any`, the
/// iterator method a proxy's trap gives, the method of a `Map` or a `Set` a trap reads to bind it):
/// their calls through `any` throw as a user module's do (sema `throws/any_calls.rs`, lowering's
/// `any_threw.rs`), so the function's error reaches the caller.
pub const ANY_CALL_MODULES: &[&str] = &[
    "std/lang/this_fn",
    "std/lang/this_fn/literal_method",
    "std/lang/proxy/reflect",
    "std/lang/hooks/any_values",
    "std/lang/hooks/any_walk",
    "std/lang/hooks/any_walker",
    "std/lang/hooks/any_elements",
    "std/lang/hooks/any_promise",
    "std/lang/hooks/any_generators",
    "std/lang/hooks/any_generator_view",
    "std/lang/hooks/any_array_methods",
    "std/lang/hooks/any_array_sort",
    "std/lang/hooks/any_methods",
    "std/lang/hooks/any_string_patterns",
    "std/collections/set::anySet_forEach",
    "std/lang/proxy/array_visit",
    "std/lang/proxy/array_order",
    "std/encoding/json/own_hook",
    "std/lang/hooks/proxy_literal",
    "std/lang/hooks/proxy_walk",
    "std/lang/proxy/collection",
];

/// Does the module, or the function, `name` call through `any` on its caller's behalf
/// ([`ANY_CALL_MODULES`])?
pub fn calls_any_for_caller(name: &str) -> bool {
    names_one_of(ANY_CALL_MODULES, name)
}

/// Those of [`ANY_CALL_MODULES`] that are the built-in methods of a value held as `any`. The tables
/// of an `any` name them, so a program that only holds such a value has them, and nothing but a
/// call through `any` runs them: the call of the program is the one that counts.
const ANY_BUILTIN_MODULES: &[&str] = &[
    "std/lang/hooks/any_array_methods",
    "std/lang/hooks/any_array_sort",
    "std/lang/hooks/any_methods",
    "std/lang/hooks/any_string_patterns",
    "std/collections/set::anySet_forEach",
];

/// Is the module, or the function, `name` a built-in method of a value held as `any`
/// ([`ANY_BUILTIN_MODULES`])?
pub fn is_any_builtin(name: &str) -> bool {
    names_one_of(ANY_BUILTIN_MODULES, name)
}

/// Is `name` one of `modules`, or an item of one?
fn names_one_of(modules: &[&str], name: &str) -> bool {
    let within = |rest: &str| rest.is_empty() || rest.starts_with("::");
    (modules.iter()).any(|m| name.strip_prefix(m).is_some_and(within))
}

/// The standard library modules whose own `catch` takes a conversion's `TypeError`, as a user
/// module's does (#4712; sema `note_cast_fault`, lowering's `type_error_routed`): the array
/// view's and the typed record view's checks at a caught conversion convert their elements in a `try` (#5294).
pub const CAST_CATCH_MODULES: [&str; 3] = [
    "std/lang/hooks/array_view",
    "std/lang/hooks/any_record",
    "std/lang/hooks/thrown",
];

/// The import specifier of table entry `name`: `std_specifier!(jsx)` is `"velt/jsx"`.
#[macro_export]
macro_rules! std_specifier {
    ($name:ident) => {
        concat!("velt/", $crate::std_rel!($name))
    };
}

/// The file listing the prelude's modules in load order, below the std root.
pub const PRELUDE_INDEX: &str = "prelude/index.velt";

/// The file listing the prelude's modules loaded on use (#2248), below the std root, in the same
/// form as [`PRELUDE_INDEX`] ([`prelude_order`] reads it). Optional: a std without it has none.
pub const PRELUDE_ON_USE: &str = "prelude/on_use.velt";

/// The prelude's modules in load order, as `prelude/index.velt` (`index_src`) lists them: one
/// side-effect import per module (`import "./array";`), comments and blank lines between. Each
/// is a file name below `prelude/` without its extension (`array`). A line that is not such an
/// import is an error naming it (1-based line number).
pub fn prelude_order(index_src: &str) -> Result<Vec<String>, String> {
    let mut out = vec![];
    for (n, raw) in index_src.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with("//") {
            continue;
        }
        let name = line
            .strip_prefix("import \"./")
            .and_then(|rest| rest.strip_suffix("\";"))
            .filter(|name| {
                !name.is_empty()
                    && name
                        .bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
            });
        match name {
            Some(name) if out.iter().any(|m| m == name) => {
                return Err(format!("line {}: `{name}` is listed twice", n + 1));
            }
            Some(name) => out.push(name.to_string()),
            None => {
                return Err(format!(
                    "line {}: expected `import \"./<module>\";`, found `{line}`",
                    n + 1
                ))
            }
        }
    }
    Ok(out)
}

/// The std folders user code never imports: the prelude (implicit) and `lang/` (what the language is made of).
const NOT_IMPORTABLE: [&str; 2] = ["prelude", "lang"];

/// Whether user code (any module not loaded from std) may import the std file at `rel_file`
/// (its path below the std root, `/`-separated: `net/http/index.velt`): a module's `index.velt`
/// outside `prelude/` and `lang/` (std-layout.md §2).
pub fn importable(rel_file: &str) -> bool {
    let first = rel_file.split('/').next().unwrap_or("");
    rel_file.ends_with("/index.velt") && !NOT_IMPORTABLE.contains(&first)
}

/// The module that owns the std file at `rel_file` (as for [`importable`]): the nearest folder
/// above it with an `index.velt` (`has_index("encoding/json")`), as its module path
/// (`encoding/json`). `None` for a file in no module, and in `prelude/` and `lang/`, which are
/// not modules.
pub fn owner(rel_file: &str, has_index: &dyn Fn(&str) -> bool) -> Option<String> {
    let mut dir = rel_file.rsplit_once('/').map(|(d, _)| d)?;
    if NOT_IMPORTABLE.contains(&dir.split('/').next().unwrap_or("")) {
        return None;
    }
    loop {
        if has_index(dir) {
            return Some(dir.to_string());
        }
        dir = dir.rsplit_once('/').map(|(d, _)| d)?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn every_entry_names_a_std_file() {
        let std = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../std");
        let missing: Vec<&str> = ENTRIES
            .iter()
            .map(|(_, rel)| *rel)
            .filter(|rel| {
                let dir = std.join(rel);
                !dir.with_extension("velt").is_file()
                    && !dir.join("index.velt").is_file()
                    && !dir.is_dir()
            })
            .collect();
        assert!(missing.is_empty(), "not in std/: {missing:?}");
        let mut sorted: Vec<&str> = ENTRIES.iter().map(|(_, rel)| *rel).collect();
        sorted.sort();
        sorted.dedup();
        assert_eq!(sorted.len(), ENTRIES.len(), "an entry is listed twice");
        assert_eq!(rel("lang_proxy"), Some("lang/proxy"));
        assert_eq!(rel("nothing"), None);
    }

    #[test]
    fn the_proxy_modules_are_table_entries() {
        let names = [
            "lang_proxy",
            "lang_proxy_descriptor",
            "lang_proxy_keys",
            "lang_proxy_reflect",
            "lang_proxy_traps",
            "lang_hooks_any_walker",
        ];
        let paths: Vec<String> = names
            .iter()
            .map(|n| format!("{CANONICAL_PREFIX}{}", rel(n).unwrap()))
            .collect();
        assert_eq!(paths, PROXY_MODULES);
    }

    #[test]
    fn the_proxy_array_methods_are_std_s() {
        let file =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../std/lang/proxy/array_names.velt");
        let text = std::fs::read_to_string(file).expect("array_names.velt");
        let named: Vec<&str> = text
            .split("key === \"")
            .skip(1)
            .filter_map(|s| s.split('"').next())
            .collect();
        assert_eq!(named, PROXY_ARRAY_METHODS);
    }

    #[test]
    fn specifiers() {
        assert_eq!(specifier("std/fs").as_deref(), Some("velt/fs"));
        assert_eq!(specifier("std/fs/index").as_deref(), Some("velt/fs"));
        assert_eq!(specifier("main"), None);
        assert!(is_std("std/fs::readFile") && !is_std("stdlib"));
    }

    #[test]
    fn prelude_order_reads_the_imports_in_order() {
        let src = "// Prelude: the order.\n\nimport \"./array\";\n// note\nimport \"./any_ops\";\n";
        assert_eq!(prelude_order(src).unwrap(), ["array", "any_ops"]);
        let err = prelude_order("import \"./a\";\nexport { x } from \"./b\";\n").unwrap_err();
        assert!(err.starts_with("line 2: expected"), "{err}");
        let err = prelude_order("import \"./a\";\nimport \"./a\";\n").unwrap_err();
        assert!(err.contains("twice"), "{err}");
        assert!(prelude_order("import \"../x\";").is_err());
        assert!(prelude_order("import \"./global/x\";").is_err());
    }

    #[test]
    fn std_prelude_index_lists_every_prelude_file() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../std/prelude");
        let src = std::fs::read_to_string(dir.join("index.velt")).expect("std/prelude/index.velt");
        let mut listed = prelude_order(&src).expect("std/prelude/index.velt");
        // The modules loaded on use (#2248) are listed there instead, not in both.
        let on_use = std::fs::read_to_string(dir.join("on_use.velt"));
        let on_use = prelude_order(&on_use.expect("std/prelude/on_use.velt"))
            .expect("std/prelude/on_use.velt");
        listed.extend(on_use);
        let mut files: Vec<String> = std::fs::read_dir(&dir)
            .expect("std/prelude")
            .flatten()
            .filter_map(|e| {
                e.file_name()
                    .to_str()?
                    .strip_suffix(".velt")
                    .map(str::to_string)
            })
            .filter(|f| f != "index" && f != "on_use")
            .collect();
        listed.sort();
        files.sort();
        assert_eq!(
            listed, files,
            "std/prelude/index.velt or on_use.velt must list every prelude file once"
        );
    }

    #[test]
    fn user_code_imports_module_indexes_outside_prelude_and_lang() {
        assert!(importable("fs/index.velt"));
        assert!(importable("net/http/index.velt"));
        assert!(!importable("encoding/json/scan.velt"));
        assert!(!importable("lang/proxy/index.velt"));
        assert!(!importable("prelude/array.velt"));
        assert!(!importable("prelude/index.velt"));
        // A file directly in std is in no module (what was `sqlite.velt` left for packages/).
        assert!(!importable("sqlite.velt") && !importable("fs.velt"));
    }

    #[test]
    fn a_file_belongs_to_the_nearest_module_above_it() {
        let indexes = ["encoding", "encoding/json", "net/http"];
        let has = |d: &str| indexes.contains(&d);
        assert_eq!(
            owner("encoding/json/scan.velt", &has).as_deref(),
            Some("encoding/json")
        );
        assert_eq!(
            owner("encoding/utf8.velt", &has).as_deref(),
            Some("encoding")
        );
        assert_eq!(
            owner("net/http/fetch/client/wire.velt", &has).as_deref(),
            Some("net/http")
        );
        assert_eq!(owner("lang/proxy/ops.velt", &|_| true), None);
        assert_eq!(owner("stray.velt", &has), None);
        assert_eq!(owner("x/y.velt", &has), None);
    }
}
