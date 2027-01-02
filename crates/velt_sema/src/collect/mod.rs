//! Pass 1: definitions and signatures for every module-level item.
//!
//! Phases (each over all modules, so declaration order never matters):
//! 1. [`declare`]: a `DefId` per item, module scopes, imports ([`imports`], what modules export:
//!    [`exports`]), prelude exports.
//! 2. [`shapes`]: generic params + bounds, struct/class fields (base fields first), enum
//!    variants, interface members, `implements` lists.
//! 3. [`sigs`]: function / method / constructor / `extend` / interface-default signatures;
//!    [`iface_extends`] flattens interface inheritance.
//! 4. [`classes`]: `override` rules, vtable slots, inherited constructors, field-init rules;
//!    [`static_this`]: copies of the static methods using `this` per subclass.
//! 5. [`impls`]: `implements` checking and `Program::impls`; [`ext_impls`]: those of `extend …
//!    implements` blocks; [`comparable`]: `extend` blocks
//!    defining `compareTo` implement the builtin `Comparable<T>`; [`iterable`]: those defining
//!    `[Symbol.iterator](): Iterator<T, E>` implement `Iterable<T, E>`.
//!
//! [`field_only`]: field-only interfaces are object types (declared after phase 1, filled after
//! phase 3). Type-parameter defaults are resolved and checked after phase 1
//! (`crate::type_defaults`).
//!
//! [`lookup`] finds a class's methods (own, inherited, interface defaults) for all of the above.

mod abstract_fields;
mod abstracts;
mod async_ret;
pub(crate) mod c_async;
mod c_ref;
pub(crate) mod c_sig;
mod c_struct;
mod classes;
mod comparable;
mod constants;
pub(crate) use constants::stored_from_start;
pub(crate) mod covariant;
mod ctor_defaults;
mod declare;
mod default_forwarders;
mod default_snapshots;
pub(crate) mod enum_values;
mod export_walk;
pub(crate) mod exports;
pub(crate) mod ext_fn_errors;
pub(crate) mod ext_impls;
mod extend_shadow;
pub(crate) mod extended_layouts;
mod extensions;
mod field_inits;
mod field_only;
pub(crate) mod fill_defaults;
pub(crate) mod forwarders;
mod generator_sig;
pub(crate) mod getters;
mod hidden_accessors;
pub(crate) mod host_sig;
pub(crate) mod iface_extends;
mod impl_sigs;
pub(crate) mod impls;
pub(crate) mod imports;
mod iterable;
pub(crate) mod jsx_written;
mod lookup;
mod member_halves;
mod method_fields;
mod more;
pub(crate) use more::{collect_more, declare_more, Declared};
mod narrow_overrides;
mod nested;
mod operators;
pub(crate) mod optional_members;
mod program_slots;
mod protected;
mod readonly_props;
mod readonly_sigs;
pub(crate) mod ret_infer;
pub(crate) mod same_shape;
mod script_imports;
pub(crate) mod set_flags;
pub(crate) mod shapes;
mod short_overrides;
pub(crate) mod sigs;
pub(crate) mod static_this;
mod std_slots;
pub use std_slots::OVERRIDDEN_ACROSS_STD;
mod unsafe_methods;
mod vector_extends;

use crate::ctx::Ctx;
use crate::hir::DefId;

pub(crate) use declare::{fn_placeholder, item_key};
pub(crate) use declare::{ASYNC_DISPOSE, DISPOSE};
pub(crate) use exports::export_of;
pub(crate) use generator_sig::expr_result_args;
pub(crate) use lookup::{lookup_method, Found};
pub(crate) use nested::NestedItem;
pub(crate) use shapes::{is_string_enum, self_type};

/// The def allocated for each module-level and nested item.
pub(crate) type ItemDefs = Vec<DefId>;

/// The class class `d` extends.
pub(crate) fn base_class(cx: &Ctx, d: DefId) -> Option<DefId> {
    classes::base_of_def(cx, d)
}

/// Collect generated modules `ms` once the program's bodies are checked
/// (docs/internals/design/source-generators.md "Compilation"): their items declared in their own
/// scope (with their declaring module's names inherited) and their signatures resolved. Returns
/// the definitions made.
pub(crate) fn collect_generated(cx: &mut Ctx, ms: &[usize]) -> ItemDefs {
    let mut items = ItemDefs::new();
    let from = cx.info.len() as u32;
    declare::declare_generated(cx, ms, &mut items);
    sigs::resolve_def_sigs(cx, &items);
    sigs::fill_deferred(cx, from);
    items
}

pub(crate) fn collect(cx: &mut Ctx) -> ItemDefs {
    let mut items = ItemDefs::new();
    declare::declare_all(cx, &mut items);
    // Before any type is resolved: `any | null` is `any` (crate::unions).
    crate::any::add_impl(cx);
    collect_items(cx, &items, Added::default());
    cx.bodies_ok = true;
    sigs::fill_deferred(cx, 0);
    items
}

/// [`collect`] for std's modules alone, the first unit of a check by units (`crate::units`): the
/// app's are collected after std is frozen, as added modules ([`collect_added`]).
pub(crate) fn collect_std(cx: &mut Ctx) {
    let mut items = ItemDefs::new();
    declare::declare_std(cx, &mut items);
    crate::any::add_impl(cx);
    let from = Added {
        unit: Some(true),
        ..Added::default()
    };
    collect_items(cx, &items, from);
    cx.bodies_ok = true;
    sigs::fill_deferred(cx, 0);
}

/// Where what a collection adds starts: a whole program's starts at 0, that of std modules added
/// during the check (`crate::std_load`) after what is there, and the passes look only from here.
#[derive(Clone, Copy, Default)]
pub(crate) struct Added {
    pub defs: u32,
    pub extensions: usize,
    pub aliases: usize,
    pub overrides: usize,
    pub modules: usize,
    /// In a check by units (`crate::units`): only std's modules (`Some(true)`) or only the
    /// app's (`Some(false)`) from `modules` on, as the two are interleaved in module order.
    pub unit: Option<bool>,
}

/// Phases 2 to 5 of the module docs, for what starts at `from`.
fn collect_items(cx: &mut Ctx, items: &ItemDefs, from: Added) {
    crate::gpu::find_types(cx);
    cx.find_error_params(from);
    // Before signatures: an intrinsic's parameters take their modes from its declaration.
    crate::decorators::intrinsics(cx, from.defs);
    cx.name_symbol_keys();
    field_only::declare(cx, from.defs);
    crate::type_defaults::check_from(cx, from);
    shapes::resolve_shapes(cx, items);
    c_struct::check_all(cx, items);
    cx.shapes_done = true;
    cx.check_deferred_ts_returns();
    cx.check_deferred_error_arguments();
    // Before any method key is computed: `get message()` of a class extending `Error`.
    crate::error_message::mark_getters(cx, from.defs);
    sigs::resolve_sigs(cx, items, from);
    // After signatures: std's generated functions take their final modes from `@modifies`.
    crate::decorators::apply_modifies(cx, from.defs);
    crate::decorators::apply_lent(cx, from.defs);
    iface_extends::flatten_from(cx, from.defs);
    cx.fill_synth_ifaces();
    field_only::fill(cx, from.defs);
    cx.settle_shared_shapes();
    iface_extends::check_narrowed(cx);
    let narrowed = classes::check_classes(cx, from.defs);
    extend_shadow::check(cx, from);
    static_this::copy_statics(cx, from.defs);
    let pending = impls::build_impls(cx, from, narrowed);
    ext_impls::build(cx, from.extensions);
    comparable::extension_impls(cx, from.extensions);
    iterable::extension_impls(cx, from.extensions);
    covariant::finish(cx, pending);
    operators::check(cx, from);
    crate::throws::slot_generators::share(cx, from.defs);
}

/// Collect std modules `ms`, added to the check once its bodies are being reached
/// (`crate::std_load`): as [`collect`] does, for what they declare alone. They follow the (a1) rule
/// (velt_loader `std_index`), so nothing collected before changes; the methods it lets them add
/// to the built-in vector types are checked here not to shadow any (`vector_extends`). Returns
/// where the additions start.
pub(crate) fn collect_added(cx: &mut Ctx, ms: &[usize]) -> Added {
    collect_added_in(cx, ms, None)
}

/// The app's modules `ms` in a check by units (`crate::units`), collected once std is frozen, as
/// [`collect_added`] collects added std modules.
pub(crate) fn collect_app(cx: &mut Ctx, ms: &[usize]) -> Added {
    collect_added_in(cx, ms, Some(false))
}

fn collect_added_in(cx: &mut Ctx, ms: &[usize], unit: Option<bool>) -> Added {
    let from = Added {
        unit,
        defs: cx.info.len() as u32,
        extensions: cx.extensions.len(),
        aliases: cx.aliases.len(),
        overrides: cx.generic_overrides.len(),
        modules: ms.first().copied().unwrap_or(cx.modules.len()),
    };
    let mut items = ItemDefs::new();
    // The app's unit is collected as a whole program's is: a type query in a signature that
    // needs a body defers it until collection is done, whether std's stage left bodies allowed
    // (checked in this process) or not (loaded from disk, `crate::units::disk`).
    let app = unit == Some(false);
    if app {
        cx.bodies_ok = false;
    }
    declare::declare_added(cx, ms, &mut items);
    // An interface made of the added ones is filled once they are flattened, as at first.
    cx.unflattened_synth_ifaces();
    // A utility type in a field type asks for fields while shapes are being resolved.
    cx.shapes_done = false;
    collect_items(cx, &items, from);
    if unit.is_none() {
        vector_extends::check(cx, from);
    }
    if app {
        cx.bodies_ok = true;
    }
    sigs::fill_deferred(cx, from.defs);
    cx.added_defs.push((from.defs, cx.info.len() as u32));
    from
}
