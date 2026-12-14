//! Program-level lowering state: interning of externs and static data, and the worklist of
//! functions to build ([`Work`] → [`FuncId`], each built exactly once, in request order).

use rustc_hash::{FxHashMap, FxHashSet};
use std::collections::VecDeque;

use velt_sema::hir::{self, DefId, TyId};

use super::layout::Layouts;
use super::rt::Rt;
use super::{ice, Cx, Work};
use crate::vir::Ty;
use crate::vir::{self, AggLayout, ExternFn, ExternId, FuncId, Function, StaticData, StaticId};

/// What [`Cx::number_of`] numbers.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Numbered {
    /// A type a view, an error tag or a generic function's table names.
    Type,
    /// A source file.
    File,
    /// A definition.
    Def,
}

impl<'h> Cx<'h> {
    /// A pass over `hir` with the type table `types` (the HIR's, plus what earlier passes
    /// interned) and the counted types `boxing`.
    pub(super) fn new(
        hir: &'h hir::Program,
        types: hir::TyTable,
        boxing: super::boxing::Boxing,
    ) -> Self {
        Cx {
            numbered: Default::default(),
            hir,
            prelude_proxy: None,
            view_fn: None,
            std_fns: std::cell::OnceCell::new(),
            keeps_roots: std::cell::OnceCell::new(),
            link_slots: std::cell::OnceCell::new(),
            prelude_defs: std::cell::OnceCell::new(),
            weak_targets: std::cell::OnceCell::new(),
            to_primitive_classes: std::cell::OnceCell::new(),
            any_call_unions: std::cell::OnceCell::new(),
            cell_checks: false,
            heap_hooks: false,
            heap_checks: false,
            target: String::new(),
            cpu_checks: Default::default(),
            unavailable: vec![],
            unreduced: vec![],
            rest_closures: Default::default(),
            instance_errors: vec![],
            c_clashes: vec![],
            c_symbols: Default::default(),
            c_globals: Default::default(),
            jit: false,
            c_clashes_reported: Default::default(),
            ffi_hooks: Default::default(),
            std_calls: FxHashMap::default(),
            reg_slot_agg: None,
            no_await_steps: false,
            entry_no_steps: false,
            facts_only: false,
            cycle_facts: false,
            deferred: FxHashMap::default(),
            deferred_new: vec![],
            versioned: 0,
            types,
            aggs: vec![AggLayout {
                name: "string".into(),
                size: 24,
                align: 8,
                fields: vec![(Ty::U64, 0), (Ty::U64, 8), (Ty::U64, 16)],
            }],
            externs: vec![],
            cur_tuple_writes: vec![],
            cur_read_params: vec![],
            extern_map: FxHashMap::default(),
            c_shapes: Vec::new(),
            statics: vec![],
            module_desc: None,
            static_atomics: FxHashMap::default(),
            slot_index: (hir.module_state.iter())
                .flat_map(|m| m.slots.iter().enumerate())
                .map(|(i, &d)| (d, i as u32))
                .collect(),
            fut_header: None,
            sched_tasks: false,
            sched_used: false,
            sched_observers: Default::default(),
            sched_steps: false,
            module_hooks_declared: std::cell::OnceCell::new(),
            hook_externs: std::cell::OnceCell::new(),
            held: Some(vec![]),
            statics_table: None,
            value_ids: FxHashMap::default(),
            reassigned_slots: None,
            assigned_fields: None,
            key_orders: None,
            fn_writes: None,
            prelude_error: None,
            prelude_type_error: None,
            tla_mark: None,
            static_map: FxHashMap::default(),
            tables: FxHashMap::default(),
            funcs: vec![],
            work_map: FxHashMap::default(),
            queue: VecDeque::new(),
            iface_glues: vec![],
            fn_tables: vec![],
            unique_params: vec![],
            declared_unique: vec![],
            building: FxHashSet::default(),
            built_log: None,
            asyncs: FxHashMap::default(),
            by_ref_params: FxHashSet::default(),
            lay: Layouts::default(),
            glue_slots: Default::default(),
            locs: None,
            debug: None,
            tracked: FxHashMap::default(),
            tracked_size: FxHashMap::default(),
            quiet: FxHashMap::default(),
            field_writes: None,
            value_params: None,
            dispose_types: FxHashMap::default(),
            callee_stores: FxHashMap::default(),
            callees: vec![],
            callee_ids: FxHashMap::default(),
            str_objects: FxHashMap::default(),
            symbol_records: Default::default(),
            boxing,
            facts: Default::default(),
            dyn_call_lookup: false,
            shapes: Default::default(),
            iface_impls: None,
            ext_memo: Default::default(),
            exists_memo: Default::default(),
            own_clones: None,
            honoured_clones: FxHashMap::default(),
            dyn_modes_memo: FxHashMap::default(),
            anon: Default::default(),
            generated_canon: None,
            cur_def: None,
            cur_mode: super::LkMode::Plain,
            cur_own: false,
            cur_own_deep: false,
            by_mode_target: None,
            closure_parents: FxHashMap::default(),
            nothing_clashes: vec![],
            atomic_copies: vec![],
            user_site: velt_common::Span::DUMMY,
            fn_sites: Default::default(),
            inst_site: velt_common::Span::DUMMY,
            outer_sites: Default::default(),
            outer_site: velt_common::Span::DUMMY,
            share_sites: Default::default(),
            shared_locks: Default::default(),
            share_from: Default::default(),
            map_fields: 0,
            unwinding: Default::default(),
        }
    }

    /// Errors for `nothing_clashes`, one per function.
    pub(super) fn nothing_clash_diagnostics(&self) -> Vec<velt_common::Diagnostic> {
        let mut seen = FxHashSet::default();
        let mut out = vec![];
        for d in &self.nothing_clashes {
            if !seen.insert(*d) {
                continue;
            }
            let (name, span) = match d.map(|d| self.hir.def(d)) {
                Some(hir::Def::Fn(f)) => (f.name.rsplit("::").next().unwrap_or(&f.name), f.span),
                _ => ("the program", velt_common::Span::DUMMY),
            };
            out.push(
                velt_common::Diagnostic::error(
                    format!("an instance of `{name}` would hold both `null` and `undefined` in one value, which is not supported yet (#930)"),
                    span,
                )
                .with_note("a type argument with one nothing (`T | undefined`) meets an option with the other (`T | null`) in this code"),
            );
        }
        out
    }

    /// Queue the user entry (`velt_main` is queued once everything it reaches is lowered:
    /// `lower_program`). Everything else (callees, generic instances, glue, thunks, vtables) is
    /// queued on demand by `func`, so unused functions are never lowered.
    pub(super) fn seed_functions(&mut self) {
        // An async main is reached through its poll function (entry.rs), not its constructor.
        match self.hir.entry {
            Some(e) if self.is_async_fn(e) => self.func(Work::Poll(e, vec![])),
            Some(e) => self.func(Work::Fn(e, vec![])),
            None => return,
        };
    }

    pub(super) fn finish(mut self) -> vir::Program {
        self.fill_registry();
        self.prune_glue_slots();
        let mut funcs: Vec<Function> = self
            .funcs
            .into_iter()
            .map(|f| f.unwrap_or_else(|| ice("function never lowered")))
            .collect();
        super::keys::disambiguate(&mut funcs);
        vir::Program {
            aggs: self.aggs,
            funcs,
            externs: self.externs,
            statics: self.statics,
            files: self.locs.map(|m| m.files).unwrap_or_default(),
            debug_types: self.debug.map(|d| d.types).unwrap_or_default(),
        }
    }

    /// [`Self::finish`], keeping the context (kept.rs): the program is a copy.
    pub(super) fn finish_copy(&mut self) -> vir::Program {
        self.fill_registry();
        self.prune_glue_slots();
        let mut funcs: Vec<Function> = (self.funcs.iter())
            .map(|f| f.clone().unwrap_or_else(|| ice("function never lowered")))
            .collect();
        super::keys::disambiguate(&mut funcs);
        vir::Program {
            aggs: self.aggs.clone(),
            funcs,
            externs: self.externs.clone(),
            statics: self.statics.clone(),
            files: self
                .locs
                .as_ref()
                .map(|m| m.files.clone())
                .unwrap_or_default(),
            debug_types: self
                .debug
                .as_ref()
                .map(|d| d.types.clone())
                .unwrap_or_default(),
        }
    }

    /// The function built for `work`; queued for building on first request.
    /// The function for `work`, whose address may be taken: it may run in any mode.
    pub(super) fn func(&mut self, work: Work) -> FuncId {
        self.func_in(work, super::LkMode::Checked)
    }

    /// The function for `work` called directly from code of read mode `mode`: it runs in the
    /// same mode.
    pub(super) fn func_direct(&mut self, work: Work, mode: super::LkMode) -> FuncId {
        self.func_in(work, mode)
    }

    /// The function for `read` callback literal `work` that code outside read mode calls
    /// (`Work::ReadOwn`).
    /// With `deep`, the literal is in a `Work::Deferred` instance (`FnLower::own_deep`).
    pub(super) fn func_read_own(&mut self, work: Work, deep: bool) -> FuncId {
        let work = match deep {
            true => Work::Deferred(Box::new(work)),
            false => work,
        };
        match self.has_lock_set() {
            true => self.func_in(Work::ReadOwn(Box::new(work)), super::LkMode::Plain),
            false => self.func_in(work, super::LkMode::Read),
        }
    }

    /// `func_in` for shape/: the function for `work` in mode `mode`.
    pub(super) fn func_in_mode(&mut self, work: Work, mode: super::LkMode) -> FuncId {
        self.func_in(work, mode)
    }

    fn func_in(&mut self, work: Work, mode: super::LkMode) -> FuncId {
        use super::LkMode as M;
        // At a placeholder type inside a shared instance: a dictionary entry (shape/).
        if let Some(id) = self.shape_work(&work, mode) {
            return id;
        }
        // A shared instance's work, kept to register it once it has its id (shape/).
        let shared =
            (!self.shapes.no_placeholders() && self.work_names_shared(&work)).then(|| work.clone());
        // Without a lock set every function counts the same way: one version.
        let fixed = matches!(
            work,
            Work::Checked(_)
                | Work::Read(_)
                | Work::ReadOwn(_)
                | Work::ByMode(_)
                | Work::Deferred(_)
                | Work::Main
                | Work::ModuleInit(..)
                | Work::ModuleDrop
                | Work::StaticsDrop
                | Work::CExport(_)
                | Work::CThunk(..)
                | Work::CTrampoline(..)
                | Work::CDrain(..)
                | Work::AddressThunk(..)
                | Work::ArrayGrow
                | Work::ArrayTooLong
                | Work::RcOverflow
                | Work::ArrayAppend(_)
                | Work::ArrayOwnerDrop
                | Work::KeyOrderMove
                | Work::Oob(_)
                | Work::UndefinedIndex(..)
        ) || self.has_one_version(&work);
        let work = self.generated_instance(work);
        let work = match (fixed, mode) {
            (true, _) | (false, M::Plain) => work,
            (false, M::Read) => Work::Read(Box::new(work)),
            (false, M::Checked) => Work::Checked(Box::new(work)),
            (false, M::Deferred) => Work::Deferred(Box::new(work)),
        };
        if let Some(&id) = self.work_map.get(&work) {
            return id;
        }
        let id = FuncId(self.funcs.len() as u32);
        self.funcs.push(None);
        self.work_map.insert(work.clone(), id);
        if self.user_site != velt_common::Span::DUMMY {
            self.fn_sites.insert(id, self.user_site);
            self.outer_sites.insert(id, self.inst_site);
        }
        self.queue.push_back((id, work));
        if let Some(w) = shared {
            self.register_inst(id, &w);
        }
        id
    }

    /// A number for the type, file or definition `id`, for a symbol or a key in the program, in
    /// the order lowering meets them: never the id itself, which depends on what sema loaded and
    /// when, and the VIR must not (docs/internals/design/lazy-std.md "Loading on demand").
    pub(super) fn number_of(&mut self, kind: Numbered, id: u32) -> u32 {
        let next = self.numbered.len() as u32 + 1;
        *self.numbered.entry((kind, id)).or_insert(next)
    }

    /// `work` for an instance of a generated function built from its generated definition
    /// instead (`hir::Program::generated`; docs/internals/design/source-generators.md).
    fn generated_instance(&mut self, mut work: Work) -> Work {
        if self.hir.generated.is_empty() {
            return work;
        }
        if self.generated_canon.is_none() {
            // Work items carry canonical type arguments (one type per anonymous shape), which
            // the instances' own may not be (a generic object type at its arguments).
            let hir = self.hir;
            let entries: Vec<_> = (hir.generated.iter())
                .map(|((g, targs), body)| {
                    let targs = targs.iter().map(|t| self.canon(*t)).collect();
                    ((*g, targs), *body)
                })
                .collect();
            self.generated_canon = Some(canonical_generated(entries));
        }
        let map = self.generated_canon.as_ref().expect("ICE: made above");
        if let Some((d, targs)) = work_target(&mut work) {
            if let Some(&body) = map.get(&(*d, targs.clone())) {
                *d = body;
                targs.clear();
            } else if map.keys().any(|(g, _)| g == d) {
                let name = &self.fn_def(*d).name;
                ice(format_args!(
                    "no generated code for an instance of `{name}`"
                ));
            }
        }
        work
    }

    /// Build the function for `work` now unless it is already built or being built (in which
    /// case the caller sees no result: recursion through eagerly built poll functions).
    pub(super) fn build_now(&mut self, fid: FuncId, work: &Work) {
        if self.funcs[fid.0 as usize].is_some() || !self.building.insert(fid) {
            return;
        }
        self.glue_slots.enter(fid);
        let deferred_mark = self.deferred_new.len();
        let outer = self.cur_def;
        if let Some(d) = work_def(work).filter(|d| self.hir.unchecked.contains(d)) {
            let name = &self.fn_def(d).name;
            ice(format_args!(
                "`{name}` was left unchecked: no checked code reaches it"
            ));
        }
        if let Some(d) = work_def(work) {
            self.assert_live(d);
        }
        self.cur_def = work_def(work).or(outer);
        let site = self.fn_sites.get(&fid).copied();
        let outer_site = std::mem::replace(&mut self.user_site, site.unwrap_or_default());
        let outer_inst = std::mem::replace(&mut self.inst_site, site.unwrap_or_default());
        let req = self.outer_sites.get(&fid).copied().unwrap_or_default();
        let outer_req = std::mem::replace(&mut self.outer_site, req);
        let outer_mode = std::mem::take(&mut self.cur_mode);
        let outer_tuples = self.start_fn_tuples();
        let prof = super::lower_profile::enter();
        let shared = self.start_shared(fid);
        let func = match work {
            Work::Checked(w)
            | Work::Read(w)
            | Work::ReadOwn(w)
            | Work::ByMode(w)
            | Work::Deferred(w) => {
                let deep = matches!(work, Work::ReadOwn(w) if matches!(**w, Work::Deferred(_)));
                let (mode, suffix) = match work {
                    Work::Read(_) => (super::LkMode::Read, "_R"),
                    Work::ReadOwn(_) if deep => (super::LkMode::Read, "_OD"),
                    Work::ReadOwn(_) => (super::LkMode::Read, "_O"),
                    Work::ByMode(_) => (super::LkMode::Checked, "_M"),
                    Work::Deferred(_) => (super::LkMode::Deferred, "_D"),
                    _ => (super::LkMode::Checked, "_K"),
                };
                // The instance its entry calls in read mode (abi.rs `lower_fn`).
                if let Work::ByMode(inner) = work {
                    let own = self.func_read_own((**inner).clone(), true);
                    self.by_mode_target = Some(own);
                }
                self.cur_mode = mode;
                self.cur_own = matches!(work, Work::ReadOwn(_));
                self.cur_own_deep = deep;
                let mut f = super::FnLower::build(self, w);
                self.by_mode_target = None;
                self.cur_own = false;
                self.cur_own_deep = false;
                // `_K` / `_R` follow no mangled name or suffix the plain version has.
                f.symbol.push_str(suffix);
                f
            }
            _ => super::FnLower::build(self, work),
        };
        let func = self.finish_shared(fid, func, shared, deferred_mark);
        self.cur_mode = outer_mode;
        self.cur_def = outer;
        self.user_site = outer_site;
        self.inst_site = outer_inst;
        self.outer_site = outer_req;
        self.finish_fn_tuples(fid, outer_tuples);
        self.bind_unique_params(fid);
        super::lower_profile::leave(prof, &func);
        self.funcs[fid.0 as usize] = Some(func);
        if let Some(log) = self.built_log.as_mut() {
            log.push(fid);
        }
        self.building.remove(&fid);
        self.glue_slots.leave();
        self.claim_deferred(fid, deferred_mark);
    }

    /// Where sema worked the live set out in full (`hir::Program::live`: a debug compiler, or
    /// `VELT_LIVE_CHECK=1`), `d`, a function lowering builds or a constant or module slot it
    /// reads, must be in it: what lowering builds that sema's walk didn't see could have a
    /// construct that demands a hook (velt_common `hook_demand.rs`).
    #[inline]
    pub(super) fn assert_live(&self, d: DefId) {
        if self
            .hir
            .live
            .as_ref()
            .is_some_and(|live| !live.contains(&d))
        {
            let name = match self.hir.def(d) {
                hir::Def::Fn(f) => f.name.as_str(),
                hir::Def::Global(g) => g.name.as_str(),
                _ => "?",
            };
            ice(format_args!(
                "`{name}` built by lowering but not live: the live set (velt_sema \
                 `body/lazy_std/live.rs`) has no rule for what reached it"
            ));
        }
    }

    /// Instance of a user function with concrete type args.
    pub(super) fn func_for(&mut self, def: DefId, targs: Vec<hir::TyId>) -> FuncId {
        self.func(Work::Fn(def, targs))
    }

    /// Whether the code built so far starts promises or tasks (a synchronous `main` then runs as a
    /// task, entry.rs).
    pub(super) fn reaches_tasks(&self) -> bool {
        self.sched_tasks
    }

    /// [`func_for`](Self::func_for), called directly from code that is `checked` or not.
    pub(super) fn func_for_direct(
        &mut self,
        def: DefId,
        targs: Vec<hir::TyId>,
        mode: super::LkMode,
    ) -> FuncId {
        self.func_direct(Work::Fn(def, targs), mode)
    }

    pub(super) fn rt(&mut self, r: Rt) -> ExternId {
        let (sym, params, ret, noreturn) = r.sig();
        if self.heap_hooks && !self.extern_map.contains_key(sym) {
            self.heap_hook_for(r);
        }
        self.extern_sym(sym, params, ret, noreturn)
    }

    /// With `heap_hooks`, std's hook that takes the place of the allocator call `r` once the
    /// optimizer is done (`velt_opt::heap_calls`), lowered with the first such call.
    fn heap_hook_for(&mut self, r: Rt) {
        let name = match r {
            Rt::Alloc => velt_common::std_hook!(heap_alloc),
            Rt::Realloc => velt_common::std_hook!(heap_realloc),
            Rt::Free => velt_common::std_hook!(heap_free),
            _ => return,
        };
        self.lower_heap_hook(name);
    }

    /// With `heap_checks`, std's `heapExit`, which takes the place of every call of `endProcess`
    /// once the optimizer is done (`velt_opt::heap_calls`): every exit reports and checks first.
    pub(super) fn heap_exit_hook(&mut self) {
        self.lower_heap_hook(velt_common::std_hook!(heap_exit));
    }

    fn lower_heap_hook(&mut self, name: &str) {
        let def = self.std_hook(name);
        if self.hir.unchecked.contains(&def) {
            ice(format_args!("std hook `{name}` left unchecked"))
        }
        self.func_for(def, vec![]);
    }

    /// Intern an extern by symbol; the same symbol must always have the same signature.
    /// The signature extern `symbol` has so far, if it has one.
    /// The parameters, result and `variadic` of the extern `symbol`, if there is one yet.
    pub(super) fn extern_signature(&self, symbol: &str) -> Option<(&[Ty], Ty, bool)> {
        let id = self.extern_map.get(symbol)?;
        let e = &self.externs[id.0 as usize];
        Some((&e.params[..], e.ret, e.variadic))
    }

    /// [`Self::extern_sym`] of a C function, `variadic` (`params` its fixed parameters) or not.
    /// c_call.rs checked its declaration against the symbol's extern so far; the compiler's
    /// own variadic extern of a symbol the program declared otherwise is an error at that
    /// declaration.
    pub(super) fn extern_sym_c(
        &mut self,
        symbol: &str,
        params: Vec<Ty>,
        ret: Ty,
        variadic: bool,
        c_abi: Option<crate::vir::CAbi>,
    ) -> ExternId {
        if !variadic {
            let id = self.extern_sym(symbol, params, ret, false);
            let had = &self.externs[id.0 as usize].c_abi;
            // c_call.rs refused a declaration whose convention differs (a clash), so a symbol's
            // calls agree on it.
            if had.is_some() && *had != c_abi {
                ice(format_args!(
                    "C extern `{symbol}` interned with two calling conventions"
                ));
            }
            self.externs[id.0 as usize].c_abi = c_abi;
            return id;
        }
        if let Some(&id) = self.extern_map.get(symbol) {
            let e = &self.externs[id.0 as usize];
            if e.params != params || e.ret != ret || !e.variadic {
                if self.c_declared_clash(symbol, true) {
                    return id;
                }
                ice(format_args!(
                    "variadic extern `{symbol}` declared with two different signatures"
                ));
            }
            return id;
        }
        let id = self.extern_sym(symbol, params, ret, false);
        self.externs[id.0 as usize].variadic = true;
        id
    }

    pub(super) fn extern_sym(
        &mut self,
        symbol: &str,
        params: Vec<Ty>,
        ret: Ty,
        noreturn: bool,
    ) -> ExternId {
        if let Some(&id) = self.extern_map.get(symbol) {
            let e = &self.externs[id.0 as usize];
            if e.params != params || e.ret != ret || e.variadic {
                // The program declared it as a C function first (c_call.rs).
                if self.c_declared_clash(symbol, false) {
                    return id;
                }
                ice(format_args!(
                    "extern `{symbol}` declared with two different signatures"
                ));
            }
            return id;
        }
        let id = ExternId(self.externs.len() as u32);
        self.externs.push(ExternFn {
            symbol: symbol.to_string(),
            params,
            ret,
            noreturn,
            host: None,
            c_decl: None,
            variadic: false,
            c_abi: None,
        });
        self.extern_map.insert(symbol.to_string(), id);
        id
    }

    /// The extern of host function `import`, with the VIR signature `params` → `ret` (lower/
    /// host.rs). Interned by a symbol made of the module and the name, which is only the
    /// function's name in the object: sema checked that every declaration of one import has
    /// the same types and passes them the same way (`same_imports`).
    pub(super) fn host_extern(
        &mut self,
        import: vir::HostImport,
        params: Vec<Ty>,
        ret: Ty,
    ) -> ExternId {
        let symbol = format!("velt_host.{}.{}", import.module, import.name);
        let id = self.extern_sym(&symbol, params, ret, false);
        let slot = &mut self.externs[id.0 as usize].host;
        if slot.as_ref().is_some_and(|h| *h != import) {
            ice(format_args!(
                "host function `{symbol}` imported with two manifests"
            ));
        }
        *slot = Some(import);
        id
    }

    /// The immortal box of `undefined` as an `any` (an `Option<bool>` that holds nothing: its
    /// first two bytes, zero): `any_nothing_into` points every `undefined` at it, and the box's
    /// drop glue frees every box but this one (`dyn_drop_body`). It is a static of its own, never
    /// shared with other zero bytes, and its relocation (a pointer to itself, past the payload)
    /// gives it identity: std code served from the std cache refers to the program's box, not a
    /// copy of its own (veltc `std_cache::statics::has_identity`). Memoized under a key no
    /// content has (alignment 0).
    pub(super) fn undefined_box(&mut self) -> StaticId {
        let key = (b"undefined box".to_vec(), 0);
        if let Some(&id) = self.static_map.get(&key) {
            return id;
        }
        let id = StaticId(self.statics.len() as u32);
        self.statics.push(StaticData {
            bytes: vec![0; 16],
            align: 8,
            relocs: vec![(8, vir::Const::Static(id))],
            mutable: None,
            ..Default::default()
        });
        self.static_map.insert(key, id);
        id
    }

    /// The read-only static `bytes`, whose address means nothing (`StaticData::address_free`):
    /// equal bytes are one static, and the program may have copies of it.
    pub(super) fn static_bytes(&mut self, bytes: Vec<u8>, align: u32) -> StaticId {
        let key = (bytes, align);
        if let Some(&id) = self.static_map.get(&key) {
            return id;
        }
        let id = StaticId(self.statics.len() as u32);
        self.statics.push(StaticData {
            bytes: key.0.clone(),
            align,
            address_free: true,
            ..Default::default()
        });
        self.static_map.insert(key, id);
        id
    }

    /// A read-only `VeltStr` object (not just its bytes) holding `s`, for pointers that must
    /// outlive any stack frame (e.g. the throw location kept by the runtime). Memoized.
    pub(super) fn static_str_object(&mut self, s: &str) -> StaticId {
        if let Some(&id) = self.str_objects.get(s) {
            return id;
        }
        let mut bytes = s.as_bytes().to_vec();
        if bytes.is_empty() {
            bytes.push(0);
        }
        let text = self.static_bytes(bytes, 1);
        let mut object = vec![0u8; 24];
        object[8..16].copy_from_slice(&super::strings::str_w1(s).to_le_bytes());
        let id = StaticId(self.statics.len() as u32);
        self.statics.push(StaticData {
            bytes: object,
            align: 8,
            relocs: vec![(0, vir::Const::Static(text))],
            mutable: None,
            ..Default::default()
        });
        self.str_objects.insert(s.to_string(), id);
        id
    }
}

/// The function `work` builds an instance (or a part) of.
/// The function and type arguments `work` builds code for.
pub(super) fn work_target(work: &mut Work) -> Option<(&mut DefId, &mut Vec<TyId>)> {
    match work {
        Work::Checked(w)
        | Work::Read(w)
        | Work::ReadOwn(w)
        | Work::ByMode(w)
        | Work::Deferred(w) => work_target(w),
        Work::Fn(d, a)
        | Work::Thunk(_, d, a)
        | Work::EnvDrop(d, a)
        | Work::EnvDropFrame(d, a)
        | Work::EnvClone(d, a)
        | Work::EnvTrace(d, a)
        | Work::EnvTransfer(d, a)
        | Work::Tracked(d, a, _)
        | Work::Frozen(d, a, _, _, _)
        | Work::Poll(d, a)
        | Work::AsyncDrop(d, a)
        | Work::AsyncCloseStart(d, a)
        | Work::GenThrow(d, a)
        | Work::GenReturn(d, a)
        | Work::ValuePoll(d, a)
        | Work::ValueDrop(d, a)
        | Work::GenNew(d, a)
        | Work::GenFree(d, a)
        | Work::GenTrace(d, a) => Some((d, a)),
        _ => None,
    }
}

pub(super) fn work_def(work: &Work) -> Option<DefId> {
    match work {
        Work::Checked(w)
        | Work::Read(w)
        | Work::ReadOwn(w)
        | Work::ByMode(w)
        | Work::Deferred(w) => work_def(w),
        Work::Fn(d, _)
        | Work::Thunk(_, d, _)
        | Work::EnvDrop(d, _)
        | Work::EnvDropFrame(d, _)
        | Work::EnvClone(d, _)
        | Work::EnvTrace(d, _)
        | Work::EnvTransfer(d, _)
        | Work::Tracked(d, _, _)
        | Work::Frozen(d, _, _, _, _)
        | Work::Poll(d, _)
        | Work::AsyncDrop(d, _)
        | Work::AsyncCloseStart(d, _)
        | Work::GenThrow(d, _)
        | Work::GenReturn(d, _)
        | Work::ValuePoll(d, _)
        | Work::ValueDrop(d, _)
        | Work::GenNew(d, _)
        | Work::GenFree(d, _)
        | Work::GenTrace(d, _) => Some(*d),
        _ => None,
    }
}

/// The generated definitions by canonical instance (`hir::Program::generated` with canonical
/// type arguments). Two instances can have one canonical form, such as two unions that erase to
/// one layout, and their generated bodies are then the same code; which one is used must not
/// depend on the map's iteration order (#2243: it changed from run to run), so the smallest
/// `DefId` wins.
fn canonical_generated(
    entries: impl IntoIterator<Item = ((DefId, Vec<TyId>), DefId)>,
) -> FxHashMap<(DefId, Vec<TyId>), DefId> {
    let mut map: FxHashMap<(DefId, Vec<TyId>), DefId> = FxHashMap::default();
    for (key, body) in entries {
        let kept = map.entry(key).or_insert(body);
        *kept = (*kept).min(body);
    }
    map
}

#[cfg(test)]
mod canonical_generated_tests {
    use super::*;

    /// Two instances with one canonical form: whatever order they come in, the same body.
    #[test]
    fn the_same_body_whatever_the_order() {
        let key = (DefId(7), vec![TyId(3)]);
        let a = ((key.clone(), DefId(20)), (key.clone(), DefId(12)));
        let other = ((DefId(7), vec![TyId(4)]), DefId(30));
        let forward = canonical_generated([a.0.clone(), a.1.clone(), other.clone()]);
        let backward = canonical_generated([other, a.1, a.0]);
        assert_eq!(forward, backward);
        assert_eq!(forward[&key], DefId(12));
    }
}
