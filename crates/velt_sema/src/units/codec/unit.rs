//! A finished unit's checking context, encoded whole (#2943 M2): [`encode_unit`] and
//! [`decode_unit`]. What a later unit's stage reads of the context is saved (definitions, types,
//! scopes, interning tables and the side tables of the passes); what is a memo, state of one
//! check or one pass, or the app's alone is not, and a decoded
//! context has it as [`Ctx::over`] makes it. The context is destructured field by field
//! ([`unit_fields!`]), so a field added to `Ctx` fails to compile until it is saved or skipped
//! here.
//!
//! The encoding: [`FORMAT`], the unit's file table (each file as the module it is the file of),
//! the AST fragments ([`super::Frags`]), then the fields in order. The modules themselves are
//! the caller's ([`decode_unit`]). The definition tables ([`DefTable`]) keep where each entry
//! is, and a decoded unit decodes an entry when the check first reads it.

use velt_common::{Diagnostic, FileId, Fix, Label, Severity};

use super::{Arena, Codec, Frags, Reader, Writer};
use crate::ctor_reads::{Target, ThisCall};
use crate::ctx::Ctx;
use crate::hir::{TyId, TyTable};
use crate::types::Types;
use crate::units::disk::bytes::Bytes;
use crate::units::imports::Kept;
use crate::SourceModule;

/// The version of the encoding: the first bytes of every encoded unit, before the checksum of
/// the rest ([`checksum`]).
pub(crate) const FORMAT: &[u8; 8] = b"vunit\x00\x00\xcc";

/// The fields of `Ctx` a unit saves (`save`), in order, then those it does not: `skip` (the
/// caller's, what every check installs again), `memo` (built again on demand: one built over a
/// unit's definitions alone is stale once a later unit's are added, [`clear_memos`]) and
/// `empty` (state of one pass, or the app's alone: at a unit's end as `Ctx::over` makes it,
/// which a test checks, [`empty_fields_differing`]). Generates the field walk of the encoder and
/// decoder.
macro_rules! unit_fields {
    (
        save: [$($p:ident),* $(,)?],
        special: [$($sp:ident),* $(,)?],
        skip: [$($s:ident),* $(,)?],
        memo: [$($m:ident),* $(,)?],
        empty: [$($e:ident),* $(,)?] $(,)?
    ) => {
        /// Drop the memos of `cx` (a finished unit's): a later unit's stage builds them again
        /// over its own definitions too, as it does from a unit loaded from disk.
        pub(crate) fn clear_memos(cx: &mut Ctx) {
            $(cx.$m = Default::default();)*
            cx.iface_writes.forget_names();
            // The keys `defineProperty` hides: the program's brands are not std's.
            cx.objects.hidden = None;
        }

        /// Encode the saved fields of `cx`, with the bytes each took.
        fn enc_fields(cx: &Ctx, w: &mut Writer, sizes: &mut Vec<(&'static str, usize)>) {
            let Ctx { $($p,)* $($sp,)* $($s: _,)* $($m: _,)* $($e: _,)* } = cx;
            $(
                let at = w.out.len();
                Codec::enc($p, w);
                sizes.push((stringify!($p), w.out.len() - at));
            )*
            $(
                let at = w.out.len();
                special::enc(stringify!($sp), $sp, w);
                sizes.push((stringify!($sp), w.out.len() - at));
            )*
        }

        fn dec_fields(cx: &mut Ctx, r: &mut Reader) {
            $(
                cx.$p = Codec::dec(r);
            )*
            $(special::dec(stringify!($sp), &mut cx.$sp, r);)*
        }

        /// The fields of `cx` a unit does not save for being the caller's, std's own or one pass's
        /// (`skip`, `empty`), each with its shape ([`Fresh`]; none for a type that has none).
        pub(crate) fn left_out(cx: &Ctx) -> Vec<(&'static str, Option<String>)> {
            use shapes::{Known as _, Shape, Unknown as _};
            vec![
                $((stringify!($s), (&Shape(&cx.$s)).shape_of()),)*
                $((stringify!($e), (&Shape(&cx.$e)).shape_of()),)*
            ]
        }

        /// How many entries each list in the fields a unit saves holds, by its place; a flag, whose
        /// place ends in `?`, one when it is set.
        pub(crate) fn saved_lists(cx: &Ctx) -> Vec<(String, usize)> {
            let mut out = vec![];
            $(Codec::lists(&cx.$p, stringify!($p), &mut out);)*
            out
        }

        /// The `empty` fields of a finished unit `cx` that are not as in `fresh` (a context
        /// `Ctx::over` made): name, then each one's shape ([`Fresh`]).
        #[cfg(test)]
        pub(super) fn empty_fields_differing(cx: &Ctx, fresh: &Ctx) -> Vec<(&'static str, String, String)> {
            let mut out = vec![];
            $(
                let (a, b) = (Fresh::shape(&cx.$e), Fresh::shape(&fresh.$e));
                if a != b {
                    out.push((stringify!($e), a, b));
                }
            )*
            out
        }
    };
}

unit_fields! {
    save: [
        fn_shapes, ty, defs, info, std_stubs, std_walks, def_spans, scopes, prelude, prelude_type_keys, unit_sums,
        aliases, extensions, impls, iface_writes, part_ifaces, synth_ifaces, generic_fns,
        generic_called, union_views, any, ext_impls, ext_by_iface, anon, readonly_twins,
        array_twins, any_fields, any_generic_entries,
        any_unknown_views, literal_this_ifaces, objects, brands, brand_keys, generic_brands, unique_symbols,
        record_views, field_only, field_only_of, primitive_guards, writes_undefined,
        nothing_slots, shaped, laid_out, counted_objects, disposed_explicitly, changes_held, closure_changes, weak_crossed,
        lock_free_callbacks, viewless_callbacks,
        module_scripts, state_refused, lazy, unions, recursive_unions, generic_recursive,
        recursive_union_insts, alias_names, generic_overrides, getter_only_setters,
        abstract_methods, defined_setters, defaults_checked, fills, default_throws, object_impls,
        hook_adapters, field_defaults_checked, closure_counts, fn_defs, fn_values, value_entries,
        frozen_reads, added_props, added_hidden,
        cpu_targets, provisional_slots, literal_ifaces, literal_structs, dynamic_fn_closures, written_throws_fns, iface_adapters,
        dyn_iface_targets, fn_views, fn_sites, promise_forwarders, nested, nested_locals,
        decorator_uses, c_exports, c_thunks, any_thread_callbacks, native_callbacks, key_orders, literal_orders, enclosing_class, static_this, static_copies,
        static_copy_of,
        generator_values, delegate_closes, overload_sets, callback_wrappers, kept_fns, kept_consts,
        symbol_keys,
        held_borrows_used, object_copies, method_facts, super_calls, throwing_ops, type_defaults, diags,
        widening_values, recursive_union_instances, js_api_modules, glue_bodies, method_writes,
        var_union_matches,
        // What the bodies of the unit's packages noted that a check matches with the program's own
        // (`Ctx::keep_of_packages`), and what their declarations have that std's have not.
        ctor_this_calls, param_field_writes, any_generator_casts, protected_names, method_filled,
        union_written, write_refusals, refusals_caught, kept_lists, whole,
    ],
    // Saved in part (`special`).
    special: [sigq, type_level, gen],
    skip: [
        // The program's own functions.
        literal_unions, flat_bodies, tag_tests, catches_as_written, for_fns,
        // The caller's (`decode_unit`), or set again by every check that uses the unit.
        modules, root, units, wasm32, import_targets, unit_imports, loads, std_known,
        make_std_known, entries, entry,
        unit_objects,
        // Of the program's classes: a std field without a stated type has it written.
        field_inference,
        loads_added, unit_base, app_modules, package_var_sets, both_std_end, program_walk, copies_checked, fills_early, views_early, added_keys, takes_never, unit_glue, units_stage,
        stack_base, stack_budget, held_borrows, settled_errors, ide, for_reload, body_records, std_missed,
        never_call_memo, open_unions,
        missing_hooks,
        // The syntax of defaults, which a unit's functions don't keep.
        generic_defaults, defaults_open, adding,
        // Made after the bodies of every check of a program (`any_defaults::arrows`).
        arrow_defaults, any_arguments,
        // What the source rewrites found, installed again by every check.
        promoted_consts, asserted_rmw, read_bases, wider_bases, global_props, generic_arrow_fns, generic_arrow_all,
        unsafe_arrow_fns, c_async_fns, alias_blocked, kept_nested, closure_groups, group_names,
        has_overloads, gen_throw, void_members_kept, in_keys, overloaded_methods, ns_private, global_namespaces, recovered,
        // Set again by the app's collection (`collect::collect_app`).
        shapes_done, bodies_ok, collected_defs,
        // std's own: read or taken only by std's bodies' check and std's passes after the
        // bodies, never by a later unit's (whose passes look at their unit's functions,
        // `Ctx::unit_fns`). A unit is saved once std is a check of its own, after those passes.
        thread_local_uses, throw_checks, loop_roots, closure_defs, rec, made, by_place, checked,
        // The marks and calls of the unit being checked: std has none.
        gpu,
        // Read only by the check of the constructor that made the closure, in the same unit.
        this_free_closures,
        // Read only by the check of the bodies of the same unit's generators.
        slot_errors,
        // Found again over every function by each check's `ownership::exclusive` pass.
        runs_code, reaches_writes, hooked_classes,
        // Addresses of this process's syntax; a later unit's `decorators::check` starts after a
        // decoded unit's definitions, never at them.
        decorated_checked,
    ],
    memo: [
        throwing_to_json, marked_aliases, wrapped_params, ext_lookup, impl_index, ext_memo, ext_exists_memo, ext_memo_impls,
        canon_memo, canon_errors, error_member_memo, error_outside_memo, canon_keys, canon_parts, primitive_statics, classes_below, groups,
        shared_memo, pure_fns, subclasses, native_libraries, element_movers, tag_written, cause_written, cause_given, any_reasons, value_of_classes, to_primitive_classes,
        decorator_scopes, export_memo, crossing_seen, units_walk, asking, erase_twins, without_readonly, short_texts,
        prelude_classes, adt_defs, local_async, ordered_classes, key_order_seen, erasure,
        written_literals,
        // The program's constants are not known while std is checked.
        symbol_members, list_view_holders,
    ],
    empty: [
        // State within one pass or one body's check, empty when a unit is finished.
        bad_key_sites, closure_constraints, adapter_uses, in_blanket, impl_scope,
        narrowed_fields, narrowed_methods, query_locals, checking_unused_aliases, shaping,
        assigned_objects, unset_fields, replaced_unions, module_slots, global_cycles,
        fn_value_depth, types_shown, cast_range,
        typing_globals, display_params, dropped_closures, frozen_elems,
        literal_hosts, method_getters, literal_display,
        iface_generators, copy_diags, copy_uses, unwraps, reported_captures, reported_mutations,
        unless_converts, converted_results, converted_params,
        in_shared, texts_written, crossing_callbacks, value_installs, matching_context, match_walk,
        checking, ret_checks, overridden,
        moved_consts, borrow_pass_errors, body_errors, throws_errors, fresh_checks, fn_hiding,
        any_calls_off_at, own_catches, catch_spans, any_off_catches, any_off_fns, any_kept_fns,
        any_endings, held_errors,
        param_proxy_targets, deferred_ts_returns, rechecks, literal_types,
        literal_found, number_joins, any_uses, any_uses_found, late_returns, key_bodies, late_consts, group_defs, readonly_widening,
        recursive,
        // The app's alone: empty in std's unit.
        jsx, once_diags, poisoned, added_defs, decl_spelling,
        shared_shapes, never_seen,
    ],
}

/// A field's shape, to tell it from a fresh context's ([`empty_fields_differing`]): how many
/// entries a collection holds, a flag's or a counter's value.
pub(crate) trait Fresh {
    fn shape(&self) -> String;
}

/// The [`Fresh::shape`] of a field whose type may have none ([`left_out`]).
mod shapes {
    pub(super) struct Shape<'a, T>(pub(super) &'a T);

    pub(super) trait Known {
        fn shape_of(&self) -> Option<String>;
    }

    impl<T: super::Fresh> Known for Shape<'_, T> {
        fn shape_of(&self) -> Option<String> {
            Some(self.0.shape())
        }
    }

    /// Found by one more reference, so only where [`Known`] isn't.
    pub(super) trait Unknown {
        fn shape_of(&self) -> Option<String> {
            None
        }
    }

    impl<T> Unknown for &Shape<'_, T> {}
}

mod fresh {
    use std::collections::{BTreeMap, BTreeSet};

    use rustc_hash::{FxHashMap, FxHashSet};

    use super::Fresh;

    macro_rules! by_len {
        ($($t:ident<$($g:ident),*>),*) => {$(
            impl<$($g),*> Fresh for $t<$($g),*> {
                fn shape(&self) -> String {
                    format!("{} entries", self.len())
                }
            }
        )*};
    }
    by_len!(Vec<T>, BTreeMap<K, V>, BTreeSet<K>, FxHashMap<K, V>, FxHashSet<K>);

    macro_rules! by_value {
        ($($t:ty),*) => {$(
            impl Fresh for $t {
                fn shape(&self) -> String {
                    format!("{self}")
                }
            }
        )*};
    }
    by_value!(bool, u32, usize);

    impl<T> Fresh for Option<T> {
        fn shape(&self) -> String {
            format!("some: {}", self.is_some())
        }
    }

    impl Fresh for crate::body::expr::kept_lists::KeptLists {
        fn shape(&self) -> String {
            self.len().to_string()
        }
    }
    impl Fresh for crate::throws::recursive_types::Recursive {
        fn shape(&self) -> String {
            format!("{} {}", self.same.len(), self.wrapping.len())
        }
    }
    impl Fresh for crate::body::expr::jsx::Runtimes {
        fn shape(&self) -> String {
            format!("{} {}", self.providers.shape(), self.refusals.shape())
        }
    }

    impl Fresh for crate::body::Made {
        fn shape(&self) -> String {
            let (f, c) = (self.fns.len(), self.consts.len());
            format!("{f} {c} {} {}", self.values.len(), self.reported.len())
        }
    }

    impl Fresh for crate::infer::Matching {
        fn shape(&self) -> String {
            matches!(self, crate::infer::Matching::No).to_string()
        }
    }
    impl Fresh for crate::infer::MatchWalk {
        fn shape(&self) -> String {
            self.known.shape()
        }
    }

    impl<T: Copy + Fresh> Fresh for std::cell::Cell<T> {
        fn shape(&self) -> String {
            self.get().shape()
        }
    }

    impl<T: Fresh> Fresh for std::cell::RefCell<T> {
        fn shape(&self) -> String {
            self.borrow().shape()
        }
    }
}

/// The fields saved in part.
mod special {
    use super::{Codec, Reader, Writer};
    use crate::type_level;
    use crate::type_queries::SigQueries;

    pub(super) trait Part {
        fn enc_part(&self, w: &mut Writer);
        fn dec_part(&mut self, r: &mut Reader);
    }

    pub(super) fn enc(_name: &str, v: &impl Part, w: &mut Writer) {
        v.enc_part(w);
    }

    pub(super) fn dec(_name: &str, v: &mut impl Part, r: &mut Reader) {
        v.dec_part(r);
    }

    /// The deferred signatures are filled and the flags reset once collection is done: only
    /// the read-only parameters and those with a default stay.
    impl Part for SigQueries<'_> {
        fn enc_part(&self, w: &mut Writer) {
            let SigQueries {
                sig_fill: _,
                sig_deferred: _,
                deferred_sigs: _,
                filling_sigs: _,
                readonly_params,
                defaulted_params,
                erase_generics: _,
                in_field: _,
                field_erased: _,
                param_props: _,
            } = self;
            readonly_params.enc(w);
            defaulted_params.enc(w);
        }
        fn dec_part(&mut self, r: &mut Reader) {
            self.readonly_params = Codec::dec(r);
            self.defaulted_params = Codec::dec(r);
        }
    }

    /// Where each top-level alias of std is declared: the app's check keeps a type's alias of
    /// std for messages only where the program loads that module (`units::own_names`), and
    /// generated code names the type by it. The rest is the caller's or the generation's own.
    impl Part for crate::generated::Gen<'_> {
        fn enc_part(&self, w: &mut Writer) {
            self.binding.alias_homes.enc(w);
        }
        fn dec_part(&mut self, r: &mut Reader) {
            self.binding.alias_homes = Codec::dec(r);
        }
    }

    /// The deferred types and what is known of them, and the C pointees refused (so a later
    /// unit neither reports one again nor refuses a C signature for it); not the state of an
    /// expansion in progress, nor the memo of property-name kinds.
    impl Part for type_level::State {
        fn enc_part(&self, w: &mut Writer) {
            let type_level::State {
                alias_site: _,
                ptr_site: _,
                open_union: _,
                keeps_enums: _,
                ptr_refused,
                ptr_refusals,
                ptr_refused_types,
                use_site: _,
                open_rest: _,
                tuple_rest_miss: _,
                key_kinds: _,
                deferring: _,
                stuck: _,
                callable_params: _,
                mentioned: _,
                op_sites,
                failed_sites,
                op_modules,
                intersection_parts,
                converts,
                converts_made,
                spread_into,
                reduced,
                kept,
                inline,
                alias_canon,
                alias_shapes,
                expanded: _,
            } = self;
            op_sites.enc(w);
            failed_sites.enc(w);
            op_modules.enc(w);
            intersection_parts.enc(w);
            converts.enc(w);
            converts_made.enc(w);
            spread_into.enc(w);
            reduced.enc(w);
            // Where each kept error was placed is this check's: not saved.
            kept.of.enc(w);
            kept.errors.enc(w);
            inline.enc(w);
            alias_canon.enc(w);
            alias_shapes.enc(w);
            ptr_refused.enc(w);
            ptr_refusals.enc(w);
            ptr_refused_types.enc(w);
        }
        fn dec_part(&mut self, r: &mut Reader) {
            self.op_sites = Codec::dec(r);
            self.failed_sites = Codec::dec(r);
            self.op_modules = Codec::dec(r);
            self.intersection_parts = Codec::dec(r);
            self.converts = Codec::dec(r);
            self.converts_made = Codec::dec(r);
            self.spread_into = Codec::dec(r);
            self.reduced = Codec::dec(r);
            let of = Codec::dec(r);
            self.kept = crate::type_level::kept::Kept::loaded(of, Codec::dec(r));
            self.inline = Codec::dec(r);
            self.alias_canon = Codec::dec(r);
            self.alias_shapes = Codec::dec(r);
            self.ptr_refused = Codec::dec(r);
            self.ptr_refusals = Codec::dec(r);
            self.ptr_refused_types = Codec::dec(r);
        }
    }
}

/// `cx`, a finished unit, encoded.
pub(crate) fn encode_unit(cx: &Ctx) -> Vec<u8> {
    encode_unit_sized(cx).0
}

/// [`encode_unit`], with the bytes each saved field took (and last, how many of them are AST
/// fragments).
pub(crate) fn encode_unit_sized(cx: &Ctx) -> (Vec<u8>, Vec<(&'static str, usize)>) {
    // The functions whose bodies each program's check checks again keep their source.
    super::ast_refs::keep_bodies(crate::units::glue::sources(cx));
    let mut w = Writer::new();
    let mut sizes = vec![];
    // The modules' files first, in order: a decoder maps them to the modules it is given.
    for m in &cx.modules {
        w.file(m.file);
    }
    w.module_files();
    enc_fields(cx, &mut w, &mut sizes);
    sizes.push(("(of which AST)", w.ast_bytes));
    let (body, files) = w.finish();
    let mut head = Writer::new();
    head.out.extend_from_slice(FORMAT);
    head.uint(cx.modules.len() as u64);
    head.uint(files.len() as u64);
    // A file that is no module's (none so far) keeps its id, which only this session knows.
    for &f in &files[cx.modules.len().min(files.len())..] {
        head.uint(u64::from(f.0));
    }
    // The modules' paths, in order: a decoder puts the modules it is given in this order
    // ([`unit_module_paths`]).
    for m in &cx.modules {
        m.path.enc(&mut head);
    }
    // Each module's imports: a check that has a std module only as a stub (no parse of its
    // source, `SourceModule::imports` empty) takes them from here ([`decode_unit`]).
    for imports in crate::units::imports::of_modules(&cx.modules) {
        imports.enc(&mut head);
    }
    let mut rest = head.out.split_off(FORMAT.len());
    rest.extend_from_slice(&body);
    let mut out = head.out;
    out.extend_from_slice(&checksum(&rest).to_le_bytes());
    out.extend_from_slice(&rest);
    (out, sizes)
}

/// The checksum of a unit's bytes after its [`FORMAT`] and the checksum itself: a damaged unit
/// (a cut file, a flipped bit) is refused before anything of it is decoded, and so is a cache
/// miss. Not a defence against a unit made to collide: the store is the user's own.
fn checksum(bytes: &[u8]) -> u64 {
    use std::hash::Hasher;
    let mut h = rustc_hash::FxHasher::default();
    h.write(bytes);
    h.write_usize(bytes.len());
    h.finish()
}

/// The unit [`encode_unit`] encoded, over `modules` (the unit's modules, in the order it had
/// them, with this session's files), its AST nodes decoded into `arena`; `None` when `bytes` is
/// not a whole encoding of this [`FORMAT`] or not of as many modules. The fields a unit does not
/// save are as [`Ctx::over`] makes them, and the definitions are frozen.
///
/// Runs on a thread with sema's stack (`SEMA_STACK_BYTES`): decoding nests as deep as the
/// unit's expressions, the fragments are decoded right there (`velt_syntax::with_stack_of`),
/// and the unit's decode stack is sema's (`with_decode_stack`). A unit whose checksum does not
/// match is `None`: with a thread to spare it is taken while this one decodes, which ends on
/// damaged bytes too, and nothing decoded is used before the sum is known.
///
/// # Safety
///
/// `arena` must outlive the context returned and every copy of it ([`Arena`]).
pub(crate) unsafe fn decode_unit<'m>(
    bytes: &std::rc::Rc<Bytes>,
    arena: &Arena,
    modules: Vec<&'m SourceModule>,
) -> Option<(Ctx<'m>, Opened)> {
    let sealed = bytes.strip_prefix(FORMAT.as_slice())?;
    let (sum, rest) = sealed.split_at_checked(8)?;
    let sum = u64::from_le_bytes(sum.try_into().ok()?);
    let is_whole = || sum == checksum(rest);
    // SAFETY: as the caller of this function promises.
    let decoded = || unsafe { decode_sealed(bytes, rest, arena, modules) };
    std::thread::scope(|s| {
        let summing = (crate::par::threads() > 1).then(|| {
            let thread = std::thread::Builder::new().name("velt-unit-sum".into());
            thread.spawn_scoped(s, is_whole)
        });
        let Some(Ok(summing)) = summing else {
            return is_whole().then(decoded).flatten();
        };
        let decoded = decoded();
        decoded.filter(|_| summing.join().is_ok_and(|whole| whole))
    })
}

/// [`decode_unit`] of `bytes`, whose part after the checksum is `rest`.
///
/// # Safety
///
/// As [`decode_unit`]'s.
unsafe fn decode_sealed<'m>(
    bytes: &std::rc::Rc<Bytes>,
    rest: &[u8],
    arena: &Arena,
    modules: Vec<&'m SourceModule>,
) -> Option<(Ctx<'m>, Opened)> {
    let mut head = Reader::bare(rest, &[]);
    let n = head.len();
    let nfiles = head.len();
    if n != modules.len() || nfiles < n {
        return None;
    }
    let mut files: Vec<FileId> = modules.iter().map(|m| m.file).collect();
    for _ in n..nfiles {
        files.push(FileId(head.u32()));
    }
    for m in &modules {
        if String::dec(&mut head) != m.path {
            return None;
        }
    }
    let imports: Vec<Kept> = (0..n).map(|_| Codec::dec(&mut head)).collect();
    if head.failed {
        return None;
    }
    let body_at = FORMAT.len() + 8 + head.pos;
    let files = std::rc::Rc::new(files);
    let frags = Frags::read(bytes, body_at, files.clone(), Some(arena as *const Arena))?;
    let opened = Opened {
        bytes: bytes.clone(),
        files,
        frags: std::rc::Rc::new(frags),
        imports: arena.keep(imports),
    };
    // SAFETY: the caller keeps `arena` alive longer than the context (above).
    let cx = unsafe { opened.decode(modules) }?;
    Some((cx, opened))
}

/// A unit whose bytes were found whole ([`decode_unit`]), to decode again for a later round of the
/// check: over the same declarations, which are decoded once for all rounds.
pub(crate) struct Opened {
    bytes: std::rc::Rc<Bytes>,
    files: std::rc::Rc<Vec<FileId>>,
    frags: std::rc::Rc<Frags>,
    /// In the arena.
    imports: *const Vec<Kept>,
}

impl Opened {
    /// The unit over `modules`, the ones it was opened with; `None` when they are others, or it is
    /// damaged past its checksum. On a thread as [`decode_unit`] asks for.
    ///
    /// # Safety
    ///
    /// The arena the unit was opened with must outlive the context returned and every copy of it.
    pub(crate) unsafe fn decode<'m>(&self, modules: Vec<&'m SourceModule>) -> Option<Ctx<'m>> {
        let n = modules.len();
        if !(modules.iter().map(|m| &m.file)).eq(self.files.iter().take(n)) {
            return None;
        }
        let mut cx = Ctx::over(modules, 0);
        // So a module given as a stub resolves its imports as the module does.
        // SAFETY: the caller keeps the arena alive longer than `cx` (above).
        let imports: &'m [Kept] = unsafe { &*self.imports };
        cx.unit_imports = (imports.iter())
            .map(|i| {
                i.iter()
                    .map(|(s, p, e)| (s.as_str(), p.as_str(), *e))
                    .collect()
            })
            .collect();
        cx.import_targets = crate::units::imports::targets(&cx.unit_imports, &cx.modules);
        // On sema's stack, as the caller's thread is: the unit's readers, and with them every entry
        // of its tables decoded later, stop at that stack's depth (`Src` keeps it).
        let done = velt_syntax::with_stack_of(crate::SEMA_STACK_BYTES, || {
            super::with_decode_stack(crate::SEMA_STACK_BUDGET, || {
                // SAFETY: the caller keeps the arena alive longer than `cx` (above).
                let mut r =
                    unsafe { Reader::over_frags(&self.bytes, &self.files, self.frags.clone()) };
                for i in 0..n {
                    if r.uint() != i as u64 {
                        return false;
                    }
                }
                dec_fields(&mut cx, &mut r);
                r.done()
            })
        });
        if !done {
            return None;
        }
        cx.freeze_defs();
        Some(cx)
    }
}

/// The type table as its kinds in order: decoding interns them again, which gives each its id
/// back (a damaged table that does not is refused) and rebuilds the intern map.
impl Codec for Types {
    fn enc(&self, w: &mut Writer) {
        let Types {
            table,
            unit,
            never,
            error,
            bool_,
            str_,
            i32,
            i64,
            u64,
            usize,
            f64,
            bigint_named,
            inferred_fns,
            // The inverse of `readonly_elems`: built again when decoding.
            readonly_arrays: _,
            readonly_elems,
            array_rests,
            // From `array_rests` and `readonly_elems`: built again when decoding.
            array_rest_ids: _,
            // The inverse of `void_plains`: built again when decoding.
            void_unions: _,
            void_plains,
            // The inverse of `any_fallbacks`: built again when decoding.
            any_twins: _,
            // Only the program's code makes one, never std's.
            overload_anys: _,
            any_fallbacks,
        } = self;
        // Before the table: a read-only array is a twin of `T[]` (`TyTable::twin`), and a
        // `T | void` one of `T | undefined`, which interning its kind again would not give back.
        readonly_elems.enc(w);
        array_rests.enc(w);
        void_plains.enc(w);
        any_fallbacks.enc(w);
        w.uint(table.len() as u64);
        for i in 0..table.len() as u32 {
            table.kind(TyId(i)).enc(w);
        }
        for t in [unit, never, error, bool_, str_, i32, i64, u64, usize, f64] {
            t.enc(w);
        }
        bigint_named.enc(w);
        inferred_fns.enc(w);
    }

    fn dec(r: &mut Reader) -> Self {
        let readonly_elems: rustc_hash::FxHashMap<TyId, TyId> = Codec::dec(r);
        let array_rests: rustc_hash::FxHashMap<TyId, crate::array_rest::ArrayRest> = Codec::dec(r);
        let readonly_arrays = (readonly_elems.iter())
            .filter(|(a, _)| !array_rests.contains_key(a))
            .map(|(&a, &e)| (e, a))
            .collect();
        let array_rest_ids = (array_rests.iter())
            .filter_map(|(t, parts)| Some(((*readonly_elems.get(t)?, parts.clone()), *t)))
            .collect();
        let void_plains: rustc_hash::FxHashMap<TyId, TyId> = Codec::dec(r);
        let void_unions = void_plains.iter().map(|(&v, &p)| (p, v)).collect();
        let any_fallbacks: rustc_hash::FxHashMap<TyId, (TyId, TyId)> = Codec::dec(r);
        let any_twins = any_fallbacks.iter().map(|(&t, &(_, f))| (f, t)).collect();
        let n = r.len();
        let mut table = TyTable::new();
        for i in 0..n as u32 {
            let k = Codec::dec(r);
            if r.failed {
                break;
            }
            let twin = readonly_elems.contains_key(&TyId(i))
                || void_plains.contains_key(&TyId(i))
                || any_fallbacks.contains_key(&TyId(i));
            let id = match twin {
                true => table.twin(k),
                false => table.intern(k),
            };
            if id != TyId(i) {
                r.fail();
                break;
            }
        }
        let mut ids = [TyId(0); 10];
        for t in &mut ids {
            *t = TyId::dec(r);
        }
        let [unit, never, error, bool_, str_, i32, i64, u64, usize, f64] = ids;
        Types {
            table,
            unit,
            never,
            error,
            bool_,
            str_,
            i32,
            i64,
            u64,
            usize,
            f64,
            bigint_named: Codec::dec(r),
            inferred_fns: Codec::dec(r),
            readonly_arrays,
            readonly_elems,
            array_rests,
            array_rest_ids,
            void_unions,
            void_plains,
            any_twins,
            any_fallbacks,
            overload_anys: Default::default(),
        }
    }
}
super::structs! {
    Diagnostic { severity, message, labels, notes, code, fixes }
    Label { span, message }
    Fix { title, edits, applicability }
}

super::enums! {
    Severity {
        0 => Error,
        1 => Warning,
        2 => Note,
    }
    Applicability {
        0 => Safe,
        1 => Review,
        2 => Manual,
    }
}

use velt_common::Applicability;

impl Codec for Box<str> {
    fn enc(&self, w: &mut Writer) {
        String::from(&**self).enc(w);
    }
    fn dec(r: &mut Reader) -> Self {
        String::dec(r).into_boxed_str()
    }
}

/// The paths of the modules of the unit [`encode_unit`] encoded, in its order (`None` when
/// `bytes` is not of this [`FORMAT`]): [`decode_unit`] takes its modules in this order.
pub(crate) fn unit_module_paths(bytes: &[u8]) -> Option<Vec<String>> {
    let rest = bytes.strip_prefix(FORMAT.as_slice())?.get(8..)?;
    let mut head = Reader::bare(rest, &[]);
    let n = head.len();
    let nfiles = head.len();
    for _ in n..nfiles {
        head.u32();
    }
    let paths = (0..n).map(|_| String::dec(&mut head)).collect();
    // (each module's imports follow)
    (!head.failed).then_some(paths)
}

super::structs! {
    ThisCall { class, target, unassigned, escapes }
}

super::enums! {
    @fielded Target {
        0 => Method(method),
        1 => Slot(slot),
        2 => Ctor(ctor),
    }
}
