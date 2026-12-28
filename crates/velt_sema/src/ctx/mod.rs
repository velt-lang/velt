//! Whole-program checking context shared by all passes: definitions, module scopes, types.

mod codec;

use rustc_hash::{FxHashMap, FxHashSet};

use velt_common::{Diagnostic, Diagnostics, Span};

use crate::defs::{AliasInfo, DefInfo, Extension};
use crate::hir::{Def, DefId, ImplDef, LocalId, TyId};
use crate::types::Types;
use crate::SourceModule;

mod access;
mod classes;
pub(crate) mod def_table;
mod extension_lookup;
mod new;
mod protected;
mod scope;
mod scope_items;
mod slots;

pub(crate) use classes::ClassesBelow;
pub(crate) use def_table::DefTable;
pub(crate) use scope::{Item, ModuleScope};
pub(crate) use scope_items::ScopeItems;

/// The state of a check. `Clone` for the dev host's kept checking context: what a clone shares with
/// the original is in `ctx/new.rs`.
#[derive(Clone)]
pub(crate) struct Ctx<'m> {
    /// The program's modules, then the generated ones added during the check (`add_module`).
    pub modules: Vec<&'m SourceModule>,
    /// `hir::Program::fn_shapes`.
    pub fn_shapes: FxHashMap<Span, crate::hir::FnShape>,
    pub root: usize,
    /// Generated functions' code and its binding in this check (`crate::generated::Gen`).
    pub gen: crate::generated::Gen<'m>,
    pub ty: Types,
    /// Final HIR definitions, indexed by `DefId` (filled at the end).
    pub defs: DefTable<Option<Def>>,
    /// Sema information per `DefId`.
    pub info: DefTable<DefInfo<'m>>,
    /// In std's unit, the stub of each of its functions with a body (`lazy_std::fn_stub`): a
    /// check by units holds it for a std function its walk doesn't reach, as a whole-program
    /// check holds one for a function lazy std leaves unchecked, without decoding the function.
    pub(crate) std_stubs: DefTable<Option<Def>>,
    /// What the live walk finds in std's definitions, kept (`body::lazy_std::live::kept`).
    pub(crate) std_walks: DefTable<Option<crate::body::lazy_std::Walk>>,
    pub def_spans: DefTable<Span>,
    /// The check is by units (`CheckOptions::units`, `crate::units`).
    pub units: bool,
    /// What the passes after the bodies keep of a finished unit, which a later unit's check
    /// starts from (`crate::units`).
    pub unit_sums: crate::units::Summaries,
    /// Which part of a check by units this context checks (`crate::units`).
    pub units_stage: crate::units::Stage,
    /// Where the unit being checked starts (`crate::units`): the passes after the bodies take
    /// their functions from here ([`Ctx::unit_fns`]). 0 in a whole-program check.
    pub unit_base: u32,
    /// Where the program's modules start, by units ([`Ctx::in_first_unit`]).
    pub app_modules: usize,
    /// [`Ctx::note_package_vars`].
    pub package_var_sets: Vec<usize>,
    /// Where std's definitions end, with both units in one context (`lazy_std::walk_base`). Else 0.
    pub both_std_end: u32,
    /// An analysis whose answer is the program's, not std's own, is running in a check of both
    /// units in one context: the live walk applies to it (`body::lazy_std::walk_base`).
    pub program_walk: bool,
    /// This round's analysis reached the object copies' check: a round it left early (its throws
    /// sets grew) decides nothing about views (`Ctx::views_changed`).
    pub copies_checked: bool,
    /// What this round knows of its conversions that may stop (`Ctx::fills_stopped`).
    pub fills_early: crate::view_refusal::early_fills::EarlyFills,
    pub views_early: crate::view_refusal::early::Early,
    pub(crate) added_keys: crate::extra_keys::named::AddedKeys, // by casts and writes
    /// A function checked so far takes the arguments kept for its `never` parameters
    /// (`body/never_params.rs`): not whether that module of std is loaded, which it always is where
    /// all of std is.
    pub takes_never: bool,
    /// Functions of std's unit whose bodies are checked for the program (`crate::units::glue`).
    pub unit_glue: FxHashSet<DefId>,
    pub wasm32: bool, // the target is wasm32 (`CheckOptions::wasm32`)
    /// Each module's scope: by units, std's unit's are decoded on first use (`DefTable`), so a
    /// program pays for the scopes of the std modules it reads.
    pub scopes: DefTable<ModuleScope>,
    /// Exports of `std/prelude/*` modules, visible everywhere.
    pub prelude: FxHashMap<String, Item>,
    /// Some prelude name has a type key (`crate::type_meanings`).
    pub prelude_type_keys: bool,
    pub aliases: Vec<AliasInfo<'m>>,
    /// The names of type aliases without parameters that are read-only array or collection types
    /// and number-keyed record types, directly or through other such aliases
    /// ([`Ctx::marked_aliases`]).
    pub marked_aliases: std::cell::OnceCell<(FxHashSet<String>, FxHashSet<String>)>,
    /// Sites of `globalThis` whose variable key is not one of the listed keys, with the key
    /// (`body::expr::checked_key`): the key's error is the site's only one.
    pub bad_key_sites: Vec<(velt_common::Span, velt_common::Span)>,
    pub extensions: Vec<Extension>,
    /// What the check has of std's functions without their bodies, and whether it is the check
    /// of all of std that finds it (`crate::std_known`).
    pub(crate) std_known: crate::std_known::Applied,
    pub(crate) make_std_known: bool,
    /// The functions taken from std's prebuilt object (`hir::Program::entries`).
    pub(crate) entries: rustc_hash::FxHashMap<crate::hir::DefId, crate::hir::Entry>,
    pub(crate) entry: crate::entries::EntryFacts,
    /// Method lookup through `extend` blocks (`extension_lookup.rs`).
    pub(crate) ext_lookup: extension_lookup::ExtensionLookup,
    pub impls: Vec<ImplDef>,
    /// Interfaces written through and their setter slots (`crate::iface_writes`).
    pub(crate) iface_writes: crate::iface_writes::IfaceWrites,
    pub(crate) method_writes: crate::iface_method_writes::MethodWrites,
    pub(crate) part_ifaces: crate::intersection_members::PartIfaces,
    /// Interfaces made for intersections and `Pick`s of interfaces with methods.
    pub(crate) synth_ifaces: crate::synth_ifaces::SynthIfaces,
    pub(crate) generic_fns: crate::generic_fns::GenericFns,
    /// The generic methods called through interface values (`hir::Program::generic_dyn_methods`).
    pub(crate) generic_called: crate::generic_override_sites::GenericCalls,
    /// While a generic closure's body is checked: the type bounds of the type parameters in
    /// scope, its own included (`Ctx::constraint_of`).
    pub(crate) closure_constraints: Option<Vec<Option<TyId>>>,
    /// Each conversion through an interface adapter: the interface and where.
    pub(crate) adapter_uses: Vec<(DefId, Span)>,
    /// Views of unions of interfaces (`crate::union_views`).
    pub(crate) union_views: crate::union_views::UnionViews,
    pub(crate) any: Option<crate::any::AnyDefs>,
    /// `impls` by interface (`Ctx::find_impl`).
    pub impl_index: crate::infer::ImplIndex,
    /// Impls from `extend … implements I` blocks: impl index → extension index
    /// (collect/ext_impls.rs). Their bounds must hold for an impl to fit a type, and among the
    /// fitting ones the most specific wins (`Ctx::find_impl`).
    pub ext_impls: FxHashMap<u32, usize>,
    pub ext_by_iface: FxHashMap<DefId, Vec<u32>>, // `ext_impls` by interface, in order
    /// Finished `extend` lookups (infer/ext_impls.rs) and bound checks through blocks
    /// (infer/ext_exists.rs), valid while `impls` has `ext_memo_impls` entries.
    pub ext_memo: FxHashMap<(TyId, DefId), Option<crate::infer::FoundImpl>>,
    pub ext_exists_memo: FxHashMap<crate::infer::ExistsKey, bool>,
    pub ext_memo_impls: usize,
    /// Set while `Ctx::blanket_bounds` checks a blanket impl's bounds: the bounds a parameter
    /// has through blanket impls come from its declared bounds only, not from other blanket
    /// impls, so the check never recurses.
    pub in_blanket: bool,
    /// The type-parameter bounds in scope of the `satisfies` call running `find_impl`: an
    /// `extend` impl's bounds are checked in it (`Ctx::fitting_impl`).
    pub impl_scope: Vec<Vec<crate::defs::Bound>>,
    /// Anonymous object defs by shape: field names, declared types and flags, in order.
    pub anon: FxHashMap<Vec<crate::anon::ShapeField>, DefId>,
    /// Object type defs replaced before lowering (`crate::readonly`): anonymous ones with
    /// `readonly` fields → their twin without, and field-only interfaces' object types → the
    /// anonymous object type of their fields. With a template, the twin's type arguments are
    /// the template's types with the original arguments substituted (a param order change).
    pub readonly_twins: FxHashMap<DefId, (DefId, Option<Vec<TyId>>)>,
    /// Anonymous object type defs with a field holding a read-only array (`{ xs: readonly T[] }`,
    /// #3061) → their twin with mutable arrays, which `crate::readonly` makes them before
    /// lowering. Apart from [`Self::readonly_twins`], which other conversions take as one type
    /// in both directions: only `readonly_nested` converts between these, in one direction.
    pub array_twins: FxHashMap<DefId, DefId>,
    /// The object types std's code made that the program has too (`crate::shared_shapes`).
    pub(crate) shared_shapes: rustc_hash::FxHashSet<DefId>,
    /// What `crate::readonly::erase` replaced, once it ran.
    pub erasure: Option<crate::readonly::Erasure>,
    /// The entries of generic methods called through `any` (`crate::any_defaults::method_calls`).
    pub any_generic_entries: FxHashMap<DefId, DefId>,
    /// The last answer of `key_order_seen::observed`, with the sizes it was computed at.
    pub(crate) key_order_seen: Option<(
        (usize, usize, usize, usize),
        crate::key_order_seen::Observed,
    )>,
    /// The object types `erased_alike` replaces (`body/expr/readonly_nested.rs`), made from
    /// [`Self::array_twins`], [`Self::readonly_twins`] and `field_only_of` with their lengths
    /// then: the three only gain new keys, so it is made again when a length changes.
    pub(crate) erase_twins: crate::body::expr::readonly_nested::EraseTwins,
    /// Memo of `Ctx::without_readonly`.
    pub(crate) without_readonly: crate::readonly::WithoutReadonly,
    /// The `(from, to, out)` pairs `readonly_widens` is comparing: one met again inside itself
    /// (a recursive type, `L<T> { next: L<T> | null }`) holds, as structural relations take it.
    pub readonly_widening: Vec<(TyId, TyId, bool)>,
    /// Types that name themselves, equal but for their names (`throws::recursive_types`).
    pub(crate) recursive: crate::throws::recursive_types::Recursive,
    /// A container of `any` was used as one of `unknown` or back (`same_but_any_unknown`):
    /// `unknown` is erased to `any` before lowering (`crate::readonly`), so both are one type.
    pub any_unknown_views: bool,
    /// Whether a value of each type holds a function with properties whose call can't be made
    /// (`never_call`), as the walks so far found: a cache, not saved with a unit.
    pub never_call_memo: FxHashMap<TyId, bool>,
    /// The `toJSON` methods that may throw among the first so many definitions
    /// (`body/expr/json_errors.rs`): a cache, not saved with a unit.
    pub throwing_to_json: (usize, Vec<DefId>),
    /// The prelude classes asked for at every method call or type check, once found
    /// (`crate::known::PreludeClass`): a cache, not saved with a unit.
    pub prelude_classes: crate::known::PreludeClasses,
    /// The interfaces object literals implement whose methods use `this` (`iface_object.rs`): a
    /// value of one boxed into an `any` may load `ThisFn` (lazy_std `literal_method.rs`, #4678).
    pub literal_this_ifaces: FxHashSet<DefId>,
    /// What the `Object` built-ins make: frozen types, prototype-less records.
    pub objects: crate::anon::ObjectState,
    /// Branded type definitions → their primitive (`crate::brands`).
    pub brands: FxHashMap<DefId, TyId>,
    /// (primitive, object part) → the brand's definition.
    pub brand_keys: FxHashMap<(TyId, TyId), DefId>,
    /// Brands whose object part mentions type parameters (`symbol & { __t?: T }`): substitution
    /// brands the substituted object part (`Ctx::subst`). Empty in most programs.
    pub generic_brands: FxHashSet<DefId>,
    /// Constants holding a fresh symbol → their `unique symbol` type (`crate::unique_symbols`).
    pub unique_symbols: FxHashMap<DefId, TyId>,
    /// Brands of a `Record<string, any>` (or `unknown`) by the named members written next to
    /// its index signature → that object type of the named members (`crate::index_signatures`).
    pub record_views: FxHashMap<DefId, TyId>,
    /// Field-only interface → its object type's def (`collect::field_only`).
    pub field_only: FxHashMap<DefId, DefId>,
    pub field_only_of: FxHashMap<DefId, DefId>, // the reverse of `field_only`
    /// Fields that narrow an inherited one, checked once every interface has its fields
    /// (`collect::iface_extends`).
    pub narrowed_fields: Vec<crate::collect::iface_extends::NarrowedField>,
    pub narrowed_methods: Vec<crate::collect::iface_extends::NarrowedMethod>,
    /// Every declared type's fields are resolved (`collect::shapes`); before that, a utility
    /// type (`crate::utility_types`) may only read the fields of types already shaped.
    pub shapes_done: bool,
    /// Type queries (`crate::type_queries`): the locals a body's type annotation may name
    /// (`typeof x`), set by the body checker around each annotation it resolves.
    pub query_locals: Vec<(String, TyId)>,
    /// Collection is finished, so a type query may check a body (a function's inferred result,
    /// a constant without a type annotation).
    pub bodies_ok: bool,
    /// Free functions' signatures that wait for a body (`crate::type_queries::SigQueries`).
    pub sigq: crate::type_queries::SigQueries<'m>,
    /// Checking type aliases nothing uses (`resolve::check_unused_aliases`): a utility type on
    /// one of the alias's own type parameters is fine there (it is resolved at each use).
    pub checking_unused_aliases: bool,
    /// Some body has a type predicate on a type parameter's value (`MayHoldPrimitive`, #1251):
    /// error inference then drops what a guarded branch throws in object instances.
    pub primitive_guards: bool,
    /// The state of type-level evaluation (`crate::type_level`).
    pub(crate) type_level: crate::type_level::State,
    /// The program (not std) writes `undefined`: else the checks only it needs (`undefined_args`,
    /// a `toJSON()` returning `undefined`) are skipped (the prelude uses `T | undefined` itself).
    pub writes_undefined: bool,
    /// The program (not std) converts a literal nothing to a type that may not hold it
    /// (`hir::Program::nothing_slots`).
    pub nothing_slots: bool,
    /// Type definitions whose shape (`collect::shapes`) is resolved, and those being resolved now:
    /// a utility type in a field type shapes the type it reads first, whatever the order.
    pub shaped: FxHashSet<DefId>,
    pub shaping: Vec<DefId>,
    /// Classes whose fields are laid out base-first (`collect::shapes::layout_fields`).
    pub laid_out: FxHashSet<DefId>,
    /// Canonical form of each type canonicalized so far (`crate::anon`, `Ctx::canon`).
    pub canon_memo: FxHashMap<TyId, TyId>,
    /// The canonical error type of each error type canonicalized so far (`Ctx::canon_error`).
    pub canon_errors: FxHashMap<TyId, Option<TyId>>,
    /// The thrown types of each error type split so far (`Ctx::error_members`).
    pub error_member_memo: FxHashMap<TyId, Vec<TyId>>,
    /// The first member outside its bound of each (bound, error type) pair asked so far
    /// (`Ctx::error_outside`).
    pub error_outside_memo: FxHashMap<(Option<TyId>, Option<TyId>), Option<TyId>>,
    /// Object types `crate::replaced_holders` accepted assignments for because they are shared:
    /// lowering counts them from its first pass (`hir::Program::counted_objects`).
    pub counted_objects: Vec<TyId>,
    pub assigned_objects: FxHashSet<DefId>, // `hir::Program::assigned_objects` (finalize.rs)
    pub disposed_explicitly: FxHashSet<DefId>, // `hir::Program::disposed_explicitly` (dispose_call.rs)
    pub weak_crossed: FxHashSet<DefId>,        // `hir::Program::weak_crossed` (known_weak.rs)
    pub crossing_seen: FxHashSet<TyId>,        // the types `Ctx::note_crossing` walked
    pub unset_fields: FxHashSet<(DefId, u32)>, // `hir::Program::unset_fields` (ctor_reads)
    /// The method calls on `this` constructors make with fields not yet assigned (ctor_reads.rs).
    pub ctor_this_calls: Vec<crate::ctor_reads::ThisCall>,
    pub changes_held: FxHashSet<DefId>, // `hir::Program::changes_held` (local_async/record.rs)
    pub closure_changes: FxHashMap<DefId, (bool, Vec<(String, Span)>)>, // `hir::Program::closure_changes`
    /// The classes that declare a `valueOf()` of their own, found when there were this many
    /// definitions (body/expr/concat_sub_value_of.rs).
    pub value_of_classes: (usize, Vec<DefId>),
    /// The same of a `[Symbol.toPrimitive]` (body/expr/to_primitive_text.rs).
    pub to_primitive_classes: (usize, Vec<DefId>),
    /// The functions that may run code of the program not known where they are called, and the
    /// classes whose conversion to text, a number or JSON may run a hook (`toString`, `valueOf`,
    /// `[Symbol.toPrimitive]`, `toJSON`, inspect) of theirs, a base's or a subclass's: found by
    /// `ownership::exclusive` (runs_code.rs) for it and for lowering.
    pub runs_code: FxHashSet<DefId>,
    /// `runs_code`, and the functions that may run a known one changing a param it only borrows,
    /// which another param of its caller may be too: `hir::Program::runs_code`, for lowering only
    /// (no check refuses a program for them).
    pub reaches_writes: FxHashSet<DefId>,
    pub hooked_classes: FxHashSet<DefId>,
    pub glue_bodies: FxHashSet<DefId>, // `hir::Program::glue_bodies` (body/expr/object_own.rs)
    pub replaced_unions: FxHashSet<DefId>, // union defs readonly erasure replaced (union_layouts)
    /// A `match` over a union holding error-set variables was made (`FnCx::map_members_in`): such
    /// matches are collapsed once solved (`crate::solved_matches`).
    pub var_union_matches: bool,
    pub module_slots: Vec<DefId>, // module state, in initialization order (module_state.rs)
    pub lock_free_callbacks: FxHashSet<DefId>, // locked_props.rs
    pub viewless_callbacks: FxHashSet<DefId>, // locked_plain.rs
    pub module_scripts: Vec<DefId>, // imported modules' top-level statements (module_scripts.rs)
    pub promoted_consts: FxHashSet<Span>, // `const`s kept in module state (module_chunks.rs)
    pub asserted_rmw: FxHashSet<Span>, // `e! op= v` / `e!++` whose read is `e!` (asserted_targets.rs)
    pub read_bases: std::collections::BTreeSet<DefId>, // as `wider_bases`, in a program without errors
    pub wider_bases: std::collections::BTreeSet<DefId>, // classes to check again with (class_views.rs)
    pub state_refused: Vec<DefId>, // module-level variables that can't be state (script_locals.rs)
    pub lazy: crate::body::lazy_std::Lazy, // std definitions checked on demand (lazy_std.rs)
    pub global_props: crate::global_this::GlobalProps, // `globalThis`'s, used (global_this.rs)
    pub global_cycles: u32, // constants found to depend on themselves (driver::ensure_global)
    /// How many function values (arrows, function expressions, literal methods) are being
    /// checked inside the module constant being checked: a read of the constant there runs
    /// later, once it is initialized (`body::driver::ensure_global`).
    pub fn_value_depth: u32,
    /// The program converts an `any` to a type that is or holds a generator type
    /// (`body::expr::dynamic_generator`).
    pub any_generator_casts: bool,
    /// The type written in the assertion being checked, whose value is converted from `any`
    /// (`crate::throws` `promise_sites.rs`).
    pub cast_range: Option<velt_common::Span>,
    /// The receivers of `ThreadLocal` `get`/`set` calls, checked once every module constant is
    /// (`crate::thread_locals`): the constant's `DefId` when the receiver is one, and the span.
    pub thread_local_uses: Vec<(Option<DefId>, velt_common::Span)>,
    /// Module constants whose initializer is being checked on trial for its type, while it
    /// reads the constant inside a function value (`body::driver::ensure_global`).
    pub typing_globals: Vec<DefId>,
    pub unions: FxHashMap<Vec<TyId>, DefId>, // union enums by canonical member list (unions.rs)
    /// A union enum without type parameters: its members in the order its declaration first in
    /// source order (module path, offset) writes them, or with no declaration, its first
    /// spelling (`true`: not a declaration; `Ctx::note_union_written`).
    pub union_written: FxHashMap<DefId, (bool, String, u32, Vec<TyId>)>,
    /// Resolving a declaration's type (an alias's body, a class's or interface's field), whose
    /// unions are the spellings `union_written` prefers to a body's own types.
    pub decl_spelling: u32,
    pub canon_keys: FxHashMap<TyId, std::rc::Rc<str>>, // `Ctx::canon_key`, per type (canon_key.rs)
    pub(crate) open_unions: crate::recursive_unions::open_unions::OpenUnions,
    /// The object types and unions in those, as they are written there, and the parts each has.
    pub canon_parts: std::cell::RefCell<FxHashMap<TyId, (std::rc::Rc<str>, u32)>>,
    pub recursive_unions: FxHashMap<u32, Option<TyId>>, // by alias (crate::recursive_unions)
    /// Generic recursive union aliases (`crate::recursive_unions`): whether alias `a` is one,
    /// and its union at each list of arguments.
    pub generic_recursive: FxHashMap<u32, bool>,
    pub recursive_union_insts: FxHashMap<(u32, Vec<TyId>), TyId>,
    pub alias_names: FxHashMap<TyId, String>, // structural type aliases' names, for messages
    /// (class, method key) of every `override` of a generic method (no vtable slot).
    pub generic_overrides: Vec<(DefId, String)>,
    /// The throwing setters a getter-only override gets (`collect::classes`): a write through
    /// the class itself is a type error, as in TypeScript, one through a base class throws.
    pub getter_only_setters: FxHashSet<DefId>,
    /// The static methods of `extend` blocks of primitive types, with the type's name and the
    /// type, made on first use (`body::expr::primitive_statics`): what `this` is in their bodies.
    pub(crate) primitive_statics: Option<FxHashMap<DefId, (&'static str, TyId)>>,
    /// The abstract methods of abstract classes (`collect::abstracts`): never run, never called
    /// through `super`.
    pub abstract_methods: FxHashSet<DefId>,
    /// Setters of object literals' own interfaces that `Object.defineProperty` gives a
    /// getter-only property (`crate::defined_accessors`), by interface and method name: a
    /// write through the literal's own type is rejected, as TypeScript does (TS2540).
    pub defined_setters: FxHashSet<(DefId, String)>,
    /// Names of `Param(i)` in the definition being checked (for messages).
    pub display_params: Vec<String>,
    /// Functions whose parameter defaults are checked (or being checked): they are checked on
    /// first use, since a field default or constant may call with fewer arguments.
    pub defaults_checked: FxHashSet<DefId>,
    /// The functions whose parameter defaults are being checked, each with [`Self::adding`] then.
    pub defaults_open: Vec<(DefId, u32)>,
    /// How many batches of std modules are being added, one inside the other
    /// (`body::added_bodies::check_added`).
    pub adding: u32,
    /// Per class and vtable slot: the classes below it, deepest first, with the method each
    /// one's vtable calls there (`body::expr::virtual_defaults`).
    pub classes_below: FxHashMap<(DefId, u32), ClassesBelow>,
    /// The default-filling vtable entries (`collect::fill_defaults`).
    pub fills: FxHashMap<DefId, crate::collect::fill_defaults::Fill>,
    /// What each parameter default that may throw throws, by its span (`defaults::check_default`).
    pub default_throws: FxHashMap<Span, Vec<crate::defs::ThrowSrc>>,
    /// The parameter defaults of generic functions that hold a closure, by the span of the
    /// checked default (`defaults::GenericDefault`).
    pub generic_defaults: FxHashMap<Span, crate::body::defaults::GenericDefault<'m>>,
    /// Implementations of accessor interfaces for object types (`body::expr::iface_from_object`).
    pub object_impls: crate::body::expr::iface_from_object::ObjectImpls,
    /// The adapter of each `toString` / `toJSON` method glue calls through one (`crate::hooks`).
    pub hook_adapters: FxHashMap<DefId, DefId>,
    /// Types whose field defaults are checked (or being checked): checked up front, or on first
    /// use by a `new` or struct literal in a default checked before them.
    pub field_defaults_checked: FxHashSet<DefId>,
    /// The class fields without a written type (`crate::field_inference`).
    pub(crate) field_inference: crate::field_inference::FieldInference<'m>,
    /// Closure counters per top-level function name.
    pub closure_counts: FxHashMap<String, u32>,
    /// Closures a rolled-back check created, by name: the check that creates them again reuses
    /// them, so a closure's number doesn't depend on what was tried first (`recheck`, #1838).
    pub dropped_closures: FxHashMap<String, DefId>,
    /// Every function-like def, in creation order.
    pub fn_defs: Vec<DefId>,
    /// Named functions used as values (`FnRef`) with type arguments, checked after ownership.
    pub fn_values: Vec<(DefId, Vec<TyId>, Span)>,
    /// The entry each function with defaults its callers fill in is used through as a value
    /// (`any_defaults::value_entry`), one per function.
    pub value_entries: FxHashMap<DefId, DefId>,
    /// Declarations of the `for…of` bindings over a value read out of a `shared` (or what a
    /// method of one returns): the ownership pass refuses changing them
    /// (`ownership::finish::frozen_bindings`).
    pub frozen_elems: FxHashSet<Span>,
    /// Declarations of `for…of` bindings, with the local whose value the loop walks: a function
    /// changing such an element changes that local's value (`FnInfo::modified_params`; a map
    /// loop's bindings are not bound into its source, `ownership::evidence`).
    pub loop_roots: FxHashMap<Span, LocalId>,
    /// Some body reads a `shared` like its `T` (`Intrinsic::SharedRead`): only then does the
    /// ownership pass check what bodies change of values read out of one.
    pub frozen_reads: bool,
    /// Gated functions found so far (`body::gated`), for `hir::Program::cpu_targets`.
    pub cpu_targets: FxHashMap<DefId, crate::hir::CpuTargets>,
    /// Dispatch groups for error types (`crate::throws`), built on first use.
    pub groups: Option<crate::throws::Groups>,
    /// Getters of interface fields that read a method, until their bodies are checked.
    pub method_getters: Vec<crate::collect::optional_members::MethodGetter>,
    /// The interface fields (by declaration) some class fills with a method: a read of one may
    /// give a new function each time.
    pub method_filled: rustc_hash::FxHashSet<Span>,
    /// Bodies that may hold object literals implementing interfaces (`body::literal_hosts`).
    pub literal_hosts: crate::body::literal_hosts::LiteralHosts,
    /// What the methods of the object literals being checked throw, by interface slot, before
    /// their implementations exist (`body/expr/iface_object.rs`; read by `crate::throws`).
    pub provisional_slots: Vec<(DefId, u32, Vec<crate::defs::ThrowSrc>)>,
    /// The interfaces made from object literals with no expected type
    /// (`body/expr/literal_iface.rs`), whose methods all use `this`.
    pub literal_ifaces: FxHashSet<DefId>,
    /// The structs (or classes) of object literals implementing interfaces
    /// (`body/expr/iface_object.rs`), whose `set k` fields hold the setters.
    pub literal_structs: FxHashSet<DefId>,
    /// The closures calling a value held as `any` as a function type (`dynamic_as_fn`): what
    /// that call throws is theirs, never a dropped report (`throws::checks`).
    pub dynamic_fn_closures: FxHashSet<DefId>,
    /// The first function whose `throws` can't take the `any` of a call through `any`, and what.
    pub any_calls_off_at: Option<(Span, TyId)>,
    /// The `catch` clauses of the program's own code, in a check that follows the errors of calls
    /// through `any` (`throws::any_missed`).
    pub own_catches: Vec<crate::throws::any_missed::OwnCatch>,
    /// The `try` statements in which a call through `any` throws nothing, as such calls are off
    /// there (`throws::any_call_fns`), and the functions one leaves uncaught.
    pub any_off_catches: FxHashSet<Span>,
    pub any_off_fns: FxHashSet<DefId>,
    /// The closures with a call through `any` whose error their function type can't take
    /// (`Frame::any_calls_kept`), which ends the program there (`throws::any_missed`).
    pub any_kept_fns: FxHashSet<DefId>,
    /// The functions of the program that may give back a wrapper (`throws::wrappers`).
    pub wrapped_params: Option<std::rc::Rc<crate::throws::Wrapped>>,
    pub(crate) source_facts: Option<crate::source_facts::SourceFacts>, // One walk's answers.
    /// The generators whose errors end the program, and values that may throw (`throws::any_endings`).
    pub any_endings: Vec<crate::throws::any_endings::AnyEnding>,
    pub held_errors: FxHashSet<Span>,
    /// Where the `catch` clauses checked are, but for std's.
    pub catch_spans: FxHashSet<Span>,
    /// The function types a program's module writes with `throws` (`throws::fn_types`).
    pub written_throws_fns: FxHashSet<TyId>,
    /// The literal interfaces being displayed (`display.rs`): one inside its own members
    /// (`add(): this`) shows as `this`.
    pub literal_display: std::cell::RefCell<Vec<DefId>>,
    /// By module: the array literals whose elements the program may write through `any`
    /// (`body::expr::written_literals`), found on first use.
    pub(crate) written_literals: FxHashMap<usize, crate::body::expr::written_literals::Written>,
    /// The texts of types in the names of definitions (`Ctx::display_short`), with how many
    /// aliases had names then.
    pub short_texts: std::cell::RefCell<(usize, FxHashMap<TyId, std::rc::Rc<str>>)>,
    /// How many types the message being written shows so far (`display.rs`).
    pub types_shown: std::cell::Cell<u32>,
    /// The adapters converting generic interface values to `unknown` type arguments
    /// (`body/expr/iface_adapt.rs`), made on first use.
    pub iface_adapters: FxHashMap<
        crate::body::expr::iface_adapt::AdapterKey,
        crate::body::expr::iface_adapt::Adapter,
    >,
    /// The object types that may be seen at `never` as the same object (`iface_adapt_never`).
    pub never_seen: FxHashSet<DefId>,
    /// Checked conversions of dynamic values to generic interfaces (`iface_adapt_dynamic`).
    pub(crate) dyn_iface_targets: Vec<crate::body::expr::iface_adapt_dynamic::DynIfaceTarget>,
    pub(crate) fn_views: crate::body::expr::dynamic_fn_views::FnViews, // dynamic_fn_views.rs
    /// Error types committed to while checking bodies, re-checked after inference.
    pub throw_checks: Vec<crate::throws::ThrowCheck>,
    /// Function types written without `throws` and what is stored into them (`throws::fn_types`).
    pub fn_sites: crate::throws::FnSites,
    /// The number of definitions collected from declarations, before any body was checked.
    pub collected_defs: usize,
    /// Generator methods implementing an interface method (`Iterable.[Symbol.iterator]`) with an
    /// inferred error type, which must be `never` (the interface's is fixed; throws/checks.rs).
    pub iface_generators: Vec<(crate::hir::DefId, String)>,
    /// The error of the signature just compared (`collect::impls`), when only its result is
    /// wrong and may yet convert.
    pub unless_converts: Option<velt_common::Diagnostic>,
    /// The entries whose result converts to their own as a call's does, once bodies are checked.
    pub converted_results: Vec<crate::body::expr::converted_results::ConvertedResult>,
    /// Entries that call a method taking wider parameters (`body::expr::converted_params`).
    pub converted_params: Vec<crate::body::expr::converted_params::WiderParams>,
    /// Slot methods of object literals returning the promise of a function value that never
    /// rejects, and that type: made async when their dispatch group's promises may reject
    /// (`collect::forwarders::await_forwarded`).
    pub promise_forwarders: Vec<(crate::hir::DefId, TyId)>,
    /// Items declared inside blocks, visible by name within their block.
    pub nested: Vec<crate::collect::NestedItem>,
    /// Names bound in each nested definition's enclosing functions ("cannot capture" error).
    pub nested_locals: FxHashMap<DefId, Vec<String>>,
    /// The compile-time decorators checked so far (`crate::decorators`).
    pub decorator_uses: FxHashMap<crate::hir::DecoratorTarget, Vec<crate::hir::Decorator>>,
    /// The functions marked `@gpu` and the calls of `gpuCode` (`crate::gpu`).
    pub gpu: crate::gpu::Gpu,
    /// The functions C calls (`@export`, `crate::decorators::export`) checked so far.
    pub c_exports: Vec<crate::hir::CExport>,
    /// The decorated declarations `crate::decorators::check` has checked, by address: a std module
    /// added while the program's signatures are collected is checked when it is added and must not
    /// be again by the program's own pass (each `@export` recorded twice, #6407).
    pub decorated_checked: FxHashSet<usize>,
    /// The functions converted to C function pointers (`CFunction<F>`, #2187 step 5) and where:
    /// C may call them on any thread, so module state is refused in them as in `c_exports`.
    pub c_thunks: Vec<(crate::hir::DefId, velt_common::Span)>,
    /// The closures of `NativeCallback`s made with `thread: "any"`, and where: they run on C's
    /// threads, so module state is refused in them as in `c_thunks`.
    pub any_thread_callbacks: Vec<(crate::hir::DefId, velt_common::Span)>,
    /// Where each `NativeCallback` is made (`hir::Program::c_callbacks`).
    pub native_callbacks: Vec<velt_common::Span>,
    /// The order each object literal of a struct or object type checked so far writes its keys
    /// in (`hir::Program::key_orders`, #1593).
    pub key_orders: Vec<(DefId, Vec<u32>)>,
    /// The classes whose objects carry their own key order (`key_order::ordered_classes_in`),
    /// found once the classes are collected.
    pub ordered_classes: Option<rustc_hash::FxHashSet<DefId>>,
    /// The literals checked so far that write their keys out of declaration order
    /// (`hir::Program::literal_orders`, #1593).
    pub literal_orders: Vec<(velt_common::Span, Vec<u32>)>,
    /// `hir::Program::arrow_defaults`, made after the bodies (`any_defaults::arrows`).
    pub arrow_defaults: Vec<(velt_common::Span, u32, DefId)>,
    /// What calls and writes through `any` convert values to, without options (`dynamic_write_views`).
    pub(crate) any_arguments: FxHashSet<TyId>,
    /// For each item nested in a method (or constructor) of a class or struct: that type. Its
    /// body is inside the type's body, for `private` and `#x` (TypeScript).
    pub enclosing_class: FxHashMap<DefId, DefId>,
    /// Static methods using `this`/`super` and their copies: the class `this` is (`static_this`).
    pub static_this: FxHashMap<DefId, DefId>,
    /// The copy of a static method (using `this`) whose `this` is a given subclass.
    pub static_copies: FxHashMap<(DefId, DefId), DefId>,
    /// For each copy of a static method: the method.
    pub static_copy_of: FxHashMap<DefId, DefId>,
    /// Errors in copies of static methods reported only if the copy is used, and the copies
    /// used, each with the function using it (`None`: outside any) (`body::static_copy_uses`).
    pub copy_diags: Vec<(DefId, Diagnostic)>,
    pub copy_uses: Vec<(Option<DefId>, DefId)>,
    /// The diagnostics of what is checked once, at its first use (`body::once_errors`).
    pub once_diags: FxHashMap<DefId, Vec<Diagnostic>>,
    /// Interface values converted to the object type of their shape, checked once the bodies are
    /// (`body::expr::iface_from_object::check_unwraps`).
    pub unwraps: Vec<crate::body::expr::iface_from_object::Unwrap>,
    /// Name spans of the nested functions made from local generic arrows (`generic_arrows`).
    pub generic_arrow_fns: FxHashSet<Span>,
    /// Name spans of every function made from a generic arrow (diagnostics show arrows).
    pub generic_arrow_all: FxHashSet<Span>,
    /// Name spans of the functions made from local arrows inside unsafe code: their bodies are
    /// unsafe code (`body::unsafe_code`).
    pub unsafe_arrow_fns: FxHashSet<Span>,
    /// Name spans of the async C functions (`declare c("lib") async function`): their imports,
    /// made synchronous, run on the library's pool (`collect::c_async`).
    pub c_async_fns: FxHashSet<Span>,
    /// Why recursive aliases were not rewritten (`recursive_aliases::Blocked`).
    pub alias_blocked: crate::recursive_aliases::Blocked,
    /// Name spans of capturing nested functions reported by `crate::nested_closures`.
    pub kept_nested: FxHashSet<Span>,
    /// Name spans of the `const`s that closures in their own initializer use (`body::late_consts`):
    /// a closure may capture one before it is assigned.
    pub late_consts: FxHashSet<Span>,
    /// Per generator with a dynamic default (and its type arguments), the function its value
    /// is (`gen_value.rs`).
    pub generator_values: FxHashMap<(DefId, Vec<TyId>), (DefId, TyId)>,
    /// Recursive closure groups made by `crate::nested_closures`.
    pub closure_groups: Vec<crate::nested_closures::ClosureGroup>,
    /// Group and member of each group member, by the name span of its `const`.
    pub group_names: FxHashMap<Span, (usize, usize)>,
    /// Definitions of the closures that are members of a recursive closure group.
    pub group_defs: FxHashSet<DefId>,
    /// TypeScript-form overloads exist (`crate::overloads`): calls choose among `name#k`.
    pub has_overloads: bool,
    /// `typeof f` of an overloaded function has given a type (`crate::typeof_generic`): calls
    /// may go through a value of it.
    pub overload_sets: bool,
    /// A user module calls a `throw()` method (`crate::ts_protocol::calls_throw`).
    pub gen_throw: bool,
    /// A user module writes `R | Promise<R> | null` (`hir::Program::void_members_kept`).
    pub void_members_kept: bool,
    /// The keys the program tests with `in` (`source_scans::in_keys`).
    pub in_keys: std::collections::BTreeSet<String>,
    /// Names of overloaded methods (`crate::overloads::Rewritten::methods`).
    pub overloaded_methods: FxHashSet<String>,
    /// The JSX modules' runtimes.
    pub(crate) jsx: crate::body::expr::jsx::Runtimes,
    /// Sync wrappers of async closures (`body/expr/callback.rs`) and the type of the async
    /// closure each one calls: the thread analysis (`ownership::local_async`) matches a wrapper
    /// stored on the heap by that type, the function the user wrote.
    pub callback_wrappers: rustc_hash::FxHashMap<DefId, TyId>,
    /// Captured variables reported as modified by a closure that crosses threads, with the
    /// closure's span: the move analysis doesn't report the follow-on "use of moved value".
    pub reported_captures: Vec<(String, velt_common::Span)>,
    /// The changes to captures `report_mutated` reported, by variable and place.
    pub reported_mutations: Vec<(String, velt_common::Span)>,
    /// Closures followed to a `shared(...)` by `ownership::local_async` (`ownership::many`).
    pub in_shared: Vec<DefId>,
    /// The lists and unions whose text is being written in place (body/expr/to_primitive_text.rs).
    pub texts_written: Vec<TyId>,
    /// Callbacks a library runs on other threads, checked later (`local_async::changes`).
    pub crossing_callbacks: Vec<crate::ownership::Crossing>,
    /// The calls that install a value on the workers.
    pub value_installs: Vec<crate::ownership::ValueInstall>,
    /// Side tables for [`crate::ide`] (`None` when compiling).
    pub ide: Option<Box<crate::ide::record::Recorder>>,
    /// Memoized `Ctx::is_shared_value` answers (asked for every local of every body).
    pub shared_memo: FxHashMap<TyId, bool>,
    /// Function values kept by functions with fixed modes (`crate::ownership::KeptFns`).
    pub kept_fns: crate::ownership::KeptFns,
    /// Memoized purity of functions that initialize module constants (`body::pure_init`).
    pub pure_fns: crate::body::pure_init::PurityMemo,
    /// The constants `crate::kept_consts::keep` kept, in order (a rolled-back check undoes its own).
    pub kept_consts: Vec<DefId>,
    pub(crate) for_fns: crate::kept_consts::ForFns,
    /// The classes extending each class, directly or not (`ownership::locked::regions`), built
    /// on first use once every class is known.
    pub subclasses: Option<FxHashMap<DefId, Vec<DefId>>>,
    /// The defs that are object types (`ctx/classes.rs`): a cache, not saved with a unit.
    pub(crate) adt_defs: std::cell::RefCell<classes::AdtDefs>,
    /// What a pass of `ownership::local_async` looks up in the whole program: a cache of the pass.
    pub(crate) local_async: crate::ownership::WholeProgram,
    /// The member names symbols give (`crate::symbols`).
    pub symbol_keys: crate::symbols::KeyNames,
    /// The symbol constants that name members (`body/expr/spread_symbols.rs`), once asked for.
    pub(crate) symbol_members: Option<std::rc::Rc<Vec<(String, DefId)>>>,
    /// The types known to hold one an array has the fields of, or not (`view_refusal/lists.rs`).
    pub(crate) list_view_holders: crate::object_copies::holders::Holders,
    /// What of a match [`Ctx::match_context`] runs (`crate::infer`).
    pub matching_context: crate::infer::Matching,
    /// The [`Ctx::match_ty`] being run (`crate::infer`).
    pub(crate) match_walk: crate::infer::MatchWalk,
    /// Bodies being checked, outermost first (inferring one on it is recursion: `body::returns`).
    pub checking: Vec<DefId>,
    /// Signature comparisons waiting for inferred result types (`body::returns`).
    pub ret_checks: Vec<crate::defs::RetCheck>,
    /// Uses of functions whose return types are being inferred (`body::recursion`).
    pub rec: crate::body::recursion::RecState,
    /// Methods some subclass overrides (`collect::ret_infer`): a result inferred from JS-number
    /// integers is a `number` (`f64`) there, which an override may return a fraction in.
    pub overridden: FxHashSet<DefId>,
    /// The names of the program's `protected` members (`ctx/protected.rs`).
    pub protected_names: FxHashSet<String>,
    /// The address of a local near the bottom of the checking thread's stack, and how much of
    /// the stack inferring return types may use above it (`body::returns::ret_of`).
    pub stack_base: usize,
    pub stack_budget: usize,
    /// Closures held in a `const` and only called, and `const me = this`, may borrow instead of
    /// sharing (`crate::ownership::demote_local_closures`, `body::const_borrow`). Off for the
    /// second check of a program the borrowing version rejects (`crate::check_with`).
    pub held_borrows: bool,
    /// The errors that no round takes away.
    pub settled_errors: crate::settled_errors::Settled,
    /// Per module: namespace members visible only inside their namespace (`crate::namespaces`).
    pub ns_private: Vec<crate::namespaces::Private>,
    /// The namespaces of `declare global` blocks and their modules (`crate::namespaces`).
    pub global_namespaces: crate::namespaces::GlobalNamespaces,
    /// Some closure or `const me = this` was made to borrow.
    pub held_borrows_used: bool,
    /// Module constants taken over, reported: (constant, start of the value taken) → index in
    /// `diags` (`body::moved_const`).
    pub moved_consts: FxHashMap<(crate::hir::DefId, velt_common::Span), usize>,
    /// The passes from `demote_local_closures` on reported an error (`crate::retry_sharing`).
    pub borrow_pass_errors: bool,
    /// The errors of the passes up to the bodies' check that are not about what is thrown
    /// (`crate::rounds::plain_errors`).
    pub body_errors: Vec<crate::rounds::Error>,
    /// How many errors the inference of what functions throw reported.
    pub throws_errors: usize,
    /// Widened call results whose callees must return fresh values (`crate::fresh_returns`).
    pub fresh_checks: Vec<crate::fresh_returns::FreshCheck>,
    /// The `yield*` loops that close their generator in a `finally` of their own, by span, true
    /// for an async one (`crate::delegate_close`).
    pub delegate_closes: rustc_hash::FxHashMap<velt_common::Span, bool>,
    /// Functions hidden into types listing fewer parameters, and widenings (`crate::fn_hiding`).
    pub fn_hiding: Vec<crate::fn_hiding::Event>,
    /// The functions listing the values of objects with keys their types lack (`body/expr/kept_lists.rs`).
    pub(crate) kept_lists: crate::body::expr::kept_lists::KeptLists,
    /// Objects converted by copying their fields, and telling writes (`crate::object_copies`).
    pub object_copies: crate::object_copies::Copies,
    pub(crate) whole: crate::object_copies::whole_copies::Whole, // Copies of instances that hide keys.
    /// What bodies do that lets a program hold an array method under another name.
    pub(crate) method_facts: crate::body::expr::proxy_method_values::MethodFacts,
    /// Functions that write a type parameter's field (`struct_tuples::check_field_writes`).
    pub param_field_writes: Vec<(DefId, TyId)>,
    /// Functions that make a type parameter's `Proxy` (`struct_tuples::check_proxy_targets`).
    pub param_proxy_targets: Vec<(DefId, TyId)>,
    pub throwing_ops: rustc_hash::FxHashSet<velt_common::Span>, // `hir::Program::throwing_ops`
    /// The spans of the `super.m(args)` calls (`hir::Program::super_calls`).
    pub super_calls: rustc_hash::FxHashSet<velt_common::Span>,
    /// Resolved type-parameter defaults (`crate::type_defaults`).
    pub type_defaults: crate::type_defaults::TypeDefaults,
    /// Protocol types' second arguments written before base classes were known (`ts_protocol`).
    pub deferred_ts_returns: Vec<crate::ts_protocol::TsReturnCheck>,
    pub diags: Diagnostics,
    /// The checks under way, innermost last (`body::recheck`).
    pub rechecks: Vec<crate::body::recheck::Frame>,
    /// Which of what every body can find the body being checked made (`body::notes`).
    pub made: crate::body::Made,
    /// The places the body being checked noted (`body::notes::Places`).
    pub by_place: crate::body::Places,
    /// The bodies and constants checked, without their notes (`body::recheck::done`).
    pub checked: Vec<crate::body::Node>,
    /// What a reload from this check compares its own with (crate `kept`).
    pub for_reload: crate::kept_reload::ForReload,
    /// Each body's check, to do it again: for a kept check, and for `crate::asked_facts`
    /// (`recheck::record`).
    pub body_records: Option<FxHashMap<DefId, crate::body::recheck::BodyRecord>>,
    /// What the bodies asked before it was known, each one's own (`crate::asked_facts`).
    pub asked_facts: Vec<crate::asked_facts::Asked>,
    /// The body being checked was told that the program freezes nothing (`Asked::Freezes`): among
    /// what it asked once its check ends (`recheck::leave`).
    pub asked_freezes: std::cell::Cell<bool>,
    /// Does the program's own source name `Object.freeze` or `Object.isFrozen`, once asked?
    pub freezes_written: std::cell::OnceCell<bool>,
    /// What was answered before this round went on, for the rounds after it.
    pub answered: crate::asked_facts::Answered,
    /// The functions whose errors a body's check read (`throws::srcs_now`).
    pub throws_asked: FxHashSet<DefId>,
    /// Bodies are being checked again for such an answer.
    pub asking_again: bool,
    /// That could not be done in this round: another one starts, with what was found.
    pub again_refused: bool,
    /// A std module was demanded that the check could not load (it loads none: a kept check's
    /// clone, `kept`).
    pub std_missed: bool,
    /// The hooks `hook_fn` found missing and reported (each once, not again at every use).
    pub missing_hooks: Vec<&'static str>,
    /// A write through `any` may be refused: live code has `Construct::Refusals`.
    pub write_refusals: bool,
    /// One in a `try` with a `catch`, or a call through `any` (`hir::Program::refusals_caught`).
    pub refusals_caught: bool,
    /// A body calls std's `addedDefine` (`body::expr::added_props`): live code has
    /// `Construct::AddedProps`.
    pub added_props: bool,
    /// The keys it gives such a call that makes the property non-enumerable: a value whose type
    /// declares one may show it where Node wouldn't (`object_copies::added_hidden`).
    pub added_hidden: Vec<String>,
    /// Closures created by body checks, in order (`body::recheck`).
    pub closure_defs: Vec<DefId>,
    /// Closures that capture no `this` (local 0 of the function that makes them): one made in a
    /// constructor lets no `this` escape (`ctor_reads`, #4298). A closure not here counts as one
    /// that may.
    pub this_free_closures: FxHashSet<DefId>,
    /// What the generators that share a vtable slot with each generator throw, beside what its
    /// own body does (`throws::slot_generators`).
    pub slot_errors: FxHashMap<DefId, Vec<crate::defs::ThrowSrc>>,
    /// Arrows and calls whose value is of widening literal types (1: `id(a)` of `const a = c ?
    /// "x" : "y"`), or a function whose calls give one (2: `() => a`; 3: `() => () => a`), by
    /// their spans (`body::expr::widening_consts`). A trial check that is dropped (an overload
    /// attempt, a recheck) may leave a record behind; it is the same expression's, and only a
    /// `let`, a property or an inferred type argument taken from that expression reads it.
    pub widening_values: FxHashMap<velt_common::Span, u8>,
    /// The modules of the JS API (`body::expr::numbers::is_js_api`): each prelude module
    /// (`None`: all of it), and each module the prelude's globals re-export from, with the
    /// names re-exported from it (`Some`).
    pub js_api_modules: std::cell::OnceCell<FxHashMap<usize, Option<FxHashSet<String>>>>,
    /// Where the native libraries' modules are (`json::handles`): computed when first asked.
    pub native_libraries: std::cell::OnceCell<crate::json::handles::NativeLibraries>,
    pub tag_written: std::cell::Cell<(usize, bool)>, // `writes_string_tag`: modules seen, found
    pub cause_written: std::cell::OnceCell<bool>,    // `names_cause.rs` `writes_cause`
    /// May the program give an error a `cause` (`names_cause.rs` `gives_cause`)?
    pub cause_given: std::cell::OnceCell<bool>,
    /// What the program's `Promise.any` calls may be rejected with (`names_errors.rs`).
    pub any_reasons: std::cell::OnceCell<Option<Vec<TyId>>>,
    /// The program's functions that may move elements (`body::element_movers`), found when asked.
    pub(crate) element_movers: std::cell::OnceCell<crate::body::element_movers::Movers>,
    /// Each module's scopes below module level, for its decorators (`decorators::scope`):
    /// found for a module when one of them first asks.
    pub decorator_scopes: std::cell::RefCell<FxHashMap<usize, crate::decorators::Scopes>>,
    /// Integer types of locals declared from literals, by function and span (`literal_locals`).
    pub literal_types: FxHashMap<DefId, FxHashMap<Span, TyId>>,
    /// The unions of returned object literals, where a field left out reads as `undefined`.
    pub(crate) literal_unions: crate::body::literal_unions::LiteralUnions,
    /// The `catch`es that take a check's error as the program is written.
    pub(crate) catches_as_written: crate::body::expr::catch_as_written::AsWritten,
    /// The tests of members that may be tags of a union (`body::tag_tests`).
    pub(crate) tag_tests: crate::body::tag_tests::TagTests,
    /// The `f32`s joined with numbers (`body::number_reads`).
    pub number_joins: crate::body::number_reads::NumberJoins,
    /// What the last check of a body found about those locals.
    pub literal_found: FxHashMap<DefId, crate::body::literal_locals::LiteralLocals>,
    /// The type each field of an anonymous object type falls back to that holds the `any` of an
    /// `x || a` (`body::any_fallback`), by the field's name.
    pub any_fields: FxHashMap<(DefId, String), TyId>,
    /// The expressions and statements of a function whose operands convert to what their `any`
    /// remembers, and those its last check found.
    pub any_uses: FxHashMap<DefId, FxHashSet<Span>>,
    pub any_uses_found: FxHashMap<DefId, Vec<Span>>,
    /// The `catch`es of the bodies checked again for a later `return` (`body::late_returns`).
    pub late_returns: crate::body::late_returns::Decided,
    pub(crate) flat_bodies: crate::body::flat_uses::Flat,
    /// The bodies whose reads by an asserted key are their fields' type (`expr::key_tests`).
    pub key_bodies: crate::body::expr::KeyBodies,
    /// Modules whose parse reported errors (`velt check` goes on with the recovered syntax
    /// trees, [`crate::check_recovered`]), with the words of their source: a name missing from
    /// one may be a declaration the parser dropped (`collect::exports::maybe_dropped`).
    pub recovered: FxHashMap<usize, FxHashSet<String>>,
    /// Names (file, local name) bound by an import that found nothing (`Ctx::not_found`).
    pub poisoned: FxHashSet<(velt_common::FileId, String)>,
    /// What each module exports, computed once (`crate::collect::exports`).
    pub export_memo: std::cell::RefCell<crate::collect::exports::Memo>,
    /// The last units walk in the app's stage of a check by units.
    pub units_walk: crate::body::lazy_std::UnitsWalk,
    pub(crate) asking: crate::units::asked::Asking,
    /// What each module's import specifiers resolved to (`exports::import_target`).
    pub import_targets: Vec<FxHashMap<&'m str, usize>>,
    /// Of std's unit loaded from disk, each of its modules' imports in source order (specifier,
    /// path, whether it evaluates the module): what [`Ctx::module_imports`] gives for a stub of a
    /// std module, which has none of its own (`units::disk`). Empty otherwise.
    pub unit_imports: Vec<Vec<(&'m str, &'m str, bool)>>,
    /// The driver's load callback (`std_load`).
    pub loads: Option<crate::std_load::Loads<'m>>,
    /// By units, which loads nothing: the objects the build links (`Loads::serves`).
    pub(crate) unit_objects: Option<crate::std_load::Loads<'m>>,
    /// The batches of those this `Ctx` holds, in the order it added them.
    pub loads_added: Vec<usize>,
    pub recursive_union_instances: usize, // with a definition (`recursive_unions`)
    /// The ranges of definitions added with them, which count as collected (`Ctx::collected`).
    pub added_defs: Vec<(u32, u32)>,
}
