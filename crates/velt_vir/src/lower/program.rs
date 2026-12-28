//! Program-level lowering state: interning of externs and static data, and the worklist of
//! functions to build ([`Work`] → [`FuncId`], each built exactly once, in request order).

use rustc_hash::{FxHashMap, FxHashSet};

use velt_sema::hir::{self, DefId};

use super::layout::Layouts;
pub(super) use super::numbering::Numbered;
use super::record::{self, Said, Say};
use super::rt::Rt;
use super::whole::Whole;
use super::work_defs::work_def;
use super::{ice, Cx, Work};
use crate::vir::{self, AggLayout, ExternFn, ExternId, FuncId, Function, StaticData, StaticId, Ty};

/// Before a position's text in `Cx::str_objects`, apart from an ordinary string of that text.
const POSITION: char = '\u{0}';

impl<'h> Cx<'h> {
    /// A pass over `hir` with the type table `types` (the HIR's, plus what earlier passes
    /// interned) and the counted types `boxing`.
    pub(super) fn new(hir: Whole<'h>, types: hir::TyTable, boxing: super::boxing::Boxing) -> Self {
        Cx {
            rejecting: Default::default(),
            numbered: Default::default(),
            hir,
            can_throw: None,
            missed: Default::default(),
            counted_missed: Default::default(),
            answered_shapes: Default::default(),
            instances_throw: FxHashMap::default(),
            prelude_proxy: None,
            view_fn: None,
            nothing_carrier: None,
            fn_views: None,
            std_fns: std::cell::OnceCell::new(),
            keeps_roots: std::cell::OnceCell::new(),
            lazy_tuples: std::cell::OnceCell::new(),
            link_slots: std::cell::OnceCell::new(),
            prelude_defs: std::cell::OnceCell::new(),
            weak_targets: std::cell::OnceCell::new(),
            refs: Default::default(),
            to_primitive_classes: std::cell::OnceCell::new(),
            promise_captured: None,
            any_call_unions: std::cell::OnceCell::new(),
            never_taken: std::cell::OnceCell::new(),
            cell_checks: false,
            executor_object: false,
            entries: false,
            heap_hooks: false,
            heap_checks: false,
            target: String::new(),
            cpu_checks: Default::default(),
            native_threads: vec![],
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
            may_sketch: false,
            borrowed_start: false,
            sketched: 0,
            late: Default::default(),
            cycle_facts: false,
            report_sites: false,
            proxy_loaded: false,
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
            slot_index: (hir.module_state().iter())
                .flat_map(|m| m.slots.iter().enumerate())
                .map(|(i, &d)| (d, i as u32))
                .collect(),
            fut_header: None,
            sched_tasks: false,
            sched_used: false,
            isolates: false,
            isolate_mark: None,
            app_fn_values: Default::default(),
            sched_observers: Default::default(),
            sched_steps: false,
            module_hooks_declared: std::cell::OnceCell::new(),
            hook_externs: std::cell::OnceCell::new(),
            unread: Default::default(),
            held: Some(vec![]),
            traces: Default::default(),
            statics_table: None,
            cycle_descs: Default::default(),
            cycle_table: None,
            value_ids: FxHashMap::default(),
            reassigned_slots: None,
            assigned_fields: None,
            captured_types: None,
            key_orders: None,
            fn_writes: None,
            prelude_error: None,
            prelude_type_error: None,
            tla_mark: None,
            static_map: FxHashMap::default(),
            undefined_unions: None,
            tables: FxHashMap::default(),
            funcs: vec![],
            work_map: FxHashMap::default(),
            queue: Default::default(),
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
            debug_std: false,
            untracked: Default::default(),
            tracked_size: FxHashMap::default(),
            kept_params: FxHashMap::default(),
            quiet: Default::default(),
            started_returns: Default::default(),
            lazy_hands: FxHashMap::default(),
            field_writes: None,
            value_params: None,
            dispose_types: FxHashMap::default(),
            known_calls: None,
            callee_nodes: FxHashMap::default(),
            callee_stores: FxHashMap::default(),
            readers: FxHashMap::default(),
            plain_returns: Default::default(),
            literal_returns: FxHashMap::default(),
            callees: vec![],
            callee_ids: FxHashMap::default(),
            str_objects: FxHashMap::default(),
            shapes_made: FxHashMap::default(),
            watch_descs: FxHashMap::default(),
            str_box_words: FxHashMap::default(),
            finds_keys_in_tables: false,
            key_tables: FxHashMap::default(),
            text_tables: FxHashMap::default(),
            symbol_records: Default::default(),
            boxing,
            facts: Default::default(),
            dyn_call_lookup: false,
            shapes: Default::default(),
            iface_impls: None,
            impl_indexes: Default::default(),
            held_types: Default::default(),
            ext_memo: Default::default(),
            exists_memo: Default::default(),
            own_clones: None,
            honoured_clones: FxHashMap::default(),
            reaches_fn_memo: FxHashMap::default(),
            program_disposes: None,
            captured_ends: None,
            reaches_dispose_memo: FxHashMap::default(),
            new_tags: FxHashMap::default(),
            fn_replaceable_memo: FxHashMap::default(),
            reenters_memo: FxHashMap::default(),
            dyn_modes_memo: FxHashMap::default(),
            mutex_memo: FxHashMap::default(),
            anon: Default::default(),
            names: std::cell::OnceCell::new(),
            spellings: Default::default(),
            generated_canon: None,
            cur_def: None,
            why: vec![],
            why_by: Default::default(),
            cur_func: None,
            cur_mode: super::LkMode::Plain,
            cur_own: false,
            cur_own_deep: false,
            by_mode_target: None,
            asks_mode: FxHashSet::default(),
            closure_parents: FxHashMap::default(),
            nothing_clashes: vec![],
            too_large: vec![],
            atomic_copies: vec![],
            user_site: velt_common::Span::DUMMY,
            fn_sites: Default::default(),
            inst: Default::default(),
            share_sites: Default::default(),
            shared_locks: Default::default(),
            share_from: Default::default(),
            map_fields: 0,
            unwinding: Default::default(),
        }
    }

    /// Queue the user entry (`velt_main` is queued once everything it reaches is lowered:
    /// `lower_program`). Everything else (callees, generic instances, glue, thunks, vtables) is
    /// queued on demand by `func`, so unused functions are never lowered.
    pub(super) fn seed_functions(&mut self) {
        for fact in self.hir.entry_facts() {
            self.note_std_use(fact);
        }
        // An async main is reached through its poll function (entry.rs), not its constructor.
        match self.hir.entry() {
            Some(e) if self.is_async_fn(e) => self.func(Work::Poll(e, vec![])),
            // In the version its entry calls (entry.rs `call_main`).
            Some(e) => self.func_direct(Work::Fn(e, vec![]), super::LkMode::Plain),
            None => return,
        };
        if self.entries {
            self.seed_entries();
        }
    }

    pub(super) fn finish(mut self) -> vir::Program {
        self.fill_registry();
        self.prune_glue_slots();
        self.assert_all_built();
        let mut funcs: Vec<Function> = self.funcs.into_iter().flatten().collect();
        super::keys::disambiguate(&mut funcs);
        super::entries::hooks_to_externs(&mut funcs, &mut self.externs, &mut self.statics);
        vir::Program {
            aggs: self.aggs,
            funcs,
            externs: self.externs,
            statics: self.statics,
            files: (self.locs).map_or_else(Vec::new, |m| {
                std::rc::Rc::try_unwrap(m).map_or_else(|m| m.files.clone(), |m| m.files)
            }),
            debug_types: self.debug.map(|d| d.types).unwrap_or_default(),
        }
    }

    /// [`Self::finish`], keeping the context (kept.rs): the program is a copy.
    pub(super) fn finish_copy(&mut self) -> vir::Program {
        self.fill_registry();
        self.prune_glue_slots();
        self.assert_all_built();
        let mut funcs: Vec<Function> = self.funcs.iter().flatten().cloned().collect();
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

    /// Every function asked for is built: one asked for after the queue was empty for good is an
    /// internal error, which says what it is.
    fn assert_all_built(&self) {
        let Some(i) = self.funcs.iter().position(Option::is_none) else {
            return;
        };
        let work = (self.work_map.iter()).find(|(_, id)| id.0 as usize == i);
        let name = work
            .and_then(|(w, _)| work_def(w))
            .map(|d| &self.fn_def(d).name);
        ice(format_args!(
            "function never lowered: {} {:?}, asked for by {:?}",
            name.map_or("", |n| n.as_str()),
            work.map(|(w, _)| w),
            self.fn_sites.get(&FuncId(i as u32)),
        ));
    }

    /// The function for `work` (queued for building on first request), whose address may be taken: it may run in any mode.
    pub(super) fn func(&mut self, work: Work) -> FuncId {
        self.func_in(work, super::LkMode::Checked)
    }

    /// The function for `work` called directly from code of read mode `mode`: it runs in the
    /// same mode.
    pub(super) fn func_direct(&mut self, work: Work, mode: super::LkMode) -> FuncId {
        self.func_in(work, mode)
    }

    /// The function for `read` callback literal `work` that code outside read mode calls
    /// (`Work::ReadOwn`). With `deep`, the literal is in a `Work::Deferred` instance (`FnLower::own_deep`).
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
        let id = self.find_func_in(work, mode);
        record::called(id);
        id
    }

    fn find_func_in(&mut self, work: Work, mode: super::LkMode) -> FuncId {
        let work = self.one_for_functions(work);
        // At a placeholder type inside a shared instance: a dictionary entry (shape/).
        if let Some(id) = self.shape_work(&work, mode) {
            return id;
        }
        // A shared instance's work, kept to register it once it has its id (shape/).
        let shared =
            (!self.shapes.no_placeholders() && self.work_names_shared(&work)).then(|| work.clone());
        let work = self.in_mode(work, mode);
        if let Some(&id) = self.work_map.get(&work) {
            return id;
        }
        let id = FuncId(self.funcs.len() as u32);
        self.funcs.push(None);
        self.work_map.insert(work.clone(), id);
        if let Work::Checked(w) = &work {
            // A program's function is called in its caller's mode; one of std's that asks calls
            // the program's code through a pointer. Glue runs a dispose at most.
            let runs = match **w {
                Work::Fn(..) => false,
                Work::Glue(_, ty) => self.drops_dispose(ty),
                _ => true,
            };
            if runs {
                self.asks_mode.insert(id);
            }
        }
        if self.user_site != velt_common::Span::DUMMY {
            self.fn_sites.insert(id, self.user_site);
            self.inst.outer_sites.insert(id, self.inst.site);
        }
        if why_on() {
            let by = self.why.last().cloned().unwrap_or_default();
            let w = self.why_name(&work);
            self.why_by.entry(w).or_insert(by);
        }
        self.queue.push_back((id, work));
        if let Some(w) = shared {
            self.register_inst(id, &w);
        }
        id
    }

    /// The function `func` gives for `work`, if something asked for it before: this never makes one.
    pub(super) fn func_made(&mut self, work: Work) -> Option<FuncId> {
        let work = self.one_for_functions(work);
        let work = self.in_mode(work, super::LkMode::Checked);
        self.work_map.get(&work).copied()
    }

    /// `work` as it is run in mode `mode`.
    fn in_mode(&mut self, work: Work, mode: super::LkMode) -> Work {
        use super::LkMode as M;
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
                | Work::ModuleSlot(_)
                | Work::Constant(_)
                | Work::ModuleDrop
                | Work::ModuleCopy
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
        match (fixed, mode) {
            (true, _) | (false, M::Plain) => work,
            (false, M::Read) => Work::Read(Box::new(work)),
            (false, M::Checked) => Work::Checked(Box::new(work)),
            (false, M::Deferred) => Work::Deferred(Box::new(work)),
        }
    }

    /// Build the function for `work` now unless it is already built or being built (in which
    /// case the caller sees no result: recursion through eagerly built poll functions).
    pub(super) fn build_now(&mut self, fid: FuncId, work: &Work) {
        if self.funcs[fid.0 as usize].is_some() || !self.building.insert(fid) {
            return;
        }
        self.glue_slots.enter(fid);
        let outer_noes = self.late.enter();
        super::record::enter();
        if let Some(d) = work_def(work) {
            // One of the program makes the function the program's own.
            record::asked("def", || d.say(), || Said::Content(d));
        }
        record::asked("debug_info", || ().say(), || self.debug.is_some().say());
        record::asked("debug_std", || ().say(), || self.debug_std.say());
        let deferred_mark = self.deferred_new.len();
        let outer = self.cur_def;
        if let Some(d) = work_def(work).filter(|d| self.hir.unchecked().contains(d)) {
            let name = &self.fn_def(d).name;
            ice(format_args!(
                "`{name}` was left unchecked: no checked code reaches it"
            ));
        }
        if let Some(d) = work_def(work) {
            self.assert_live(d);
            self.note_isolates(d);
        }
        if why_on() {
            let w = self.why_name(work);
            self.why.push(w);
        }
        let written = work_def(work).is_some_and(|d| self.is_written(d));
        let outer_own = super::tell::own_code(written);
        self.cur_def = work_def(work).or(outer);
        let outer_func = self.cur_func.replace(fid);
        let site = self.fn_sites.get(&fid).copied();
        let outer_site = std::mem::replace(&mut self.user_site, site.unwrap_or_default());
        let outer_inst = self.inst.enter(fid, site.unwrap_or_default());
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
        super::tell::own_code(outer_own);
        self.cur_mode = outer_mode;
        self.cur_def = outer;
        if why_on() {
            self.why.pop();
        }
        self.cur_func = outer_func;
        self.user_site = outer_site;
        self.inst.leave(outer_inst);
        self.finish_fn_tuples(fid, outer_tuples);
        self.bind_unique_params(fid);
        super::lower_profile::leave(prof, &func);
        self.funcs[fid.0 as usize] = Some(func);
        if let Some(log) = self.built_log.as_mut() {
            log.push(fid);
        }
        self.building.remove(&fid);
        self.late.leave(fid, work, outer_noes);
        super::record::leave(fid);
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
            .live()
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
        if self.heap_hooks {
            self.heap_hook_for(r, sym);
        }
        self.extern_sym(sym, params, ret, noreturn)
    }

    /// With `heap_hooks`, std's hook that takes the place of the allocator call `r` once the
    /// optimizer is done (`velt_opt::heap_calls`), lowered with the first such call.
    fn heap_hook_for(&mut self, r: Rt, sym: &str) {
        let name = match r {
            Rt::Alloc => velt_common::std_hook!(heap_alloc),
            Rt::Realloc => velt_common::std_hook!(heap_realloc),
            Rt::Free => velt_common::std_hook!(heap_free),
        };
        record::named("heap_hook", || name.say());
        if !self.extern_map.contains_key(sym) {
            let _apart = record::apart();
            self.lower_heap_hook(name);
        }
    }

    /// With `heap_checks`, std's `heapExit`, which takes the place of every call of `endProcess`
    /// once the optimizer is done (`velt_opt::heap_calls`): every exit reports and checks first.
    pub(super) fn heap_exit_hook(&mut self) {
        self.lower_heap_hook(velt_common::std_hook!(heap_exit));
    }

    fn lower_heap_hook(&mut self, name: &str) {
        let def = self.std_hook(name);
        if self.hir.unchecked().contains(&def) {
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

    /// The string object of `s`, a text that says where in the source something is
    /// (`StaticData::position`), at `place`. Memoized apart from other strings of that text.
    pub(super) fn position_object(&mut self, s: &str, place: Option<vir::SrcLoc>) -> StaticId {
        let key = format!("{POSITION}{s}");
        if let Some(&id) = self.str_objects.get(&key) {
            return id;
        }
        let text = self.static_bytes(s.as_bytes().to_vec(), 1);
        let id = StaticId(self.statics.len() as u32);
        self.statics.push(StaticData {
            bytes: vir::position_words(s).to_vec(),
            align: 8,
            relocs: vec![(0, vir::Const::Static(text))],
            address_free: true,
            position: true,
            place,
            ..Default::default()
        });
        self.str_objects.insert(key, id);
        id
    }
}

/// `VELT_WHY_VIEW=1`: says on stderr what makes a type held as `any`, and what an array view type.
pub(super) fn why_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VELT_WHY_VIEW").is_some())
}

impl Cx<'_> {
    fn why_name(&self, w: &Work) -> String {
        match w {
            Work::Glue(g, t) => format!("glue {g:?} of {}", self.type_name(*t)),
            Work::Checked(w) | Work::Read(w) | Work::ReadOwn(w) | Work::ByMode(w) | Work::Deferred(w) => self.why_name(w),
            w => match work_def(w) {
                Some(d) => match self.hir.def(d) {
                    hir::Def::Fn(f) => format!("fn {}", f.name),
                    _ => format!("{w:?}"),
                },
                None => format!("{w:?}"),
            },
        }
    }

    pub(super) fn say_why(&self, what: &str, t: hir::TyId) {
        if why_on() {
            let mut chain = vec![];
            let mut at = self.why.last();
            while let Some(w) = at.filter(|w| !w.is_empty() && !chain.contains(w) && chain.len() < 14) {
                chain.push(w);
                at = self.why_by.get(w);
            }
            let by: Vec<&str> = chain.iter().map(|w| w.as_str()).collect();
            eprintln!("why: {} {what} | {}", self.type_name(t), by.join(" <- "));
        }
    }
}
