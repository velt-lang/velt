//! Function construction: dispatches each [`Work`] item to its builder, and for user functions
//! applies the calling convention documented in lib.rs (aggregate params by pointer, trailing
//! out-pointer for aggregate or `Result` returns, hidden env param for closures), allocates VIR
//! locals for HIR locals and drop flags, then lowers the body.

use rustc_hash::{FxHashMap, FxHashSet};

use velt_sema::hir::{self, DefId, FnDef, PassMode, TyId, TyKind};

use super::flags::FlagScan;
use super::operand::proj;
use super::param_attrs::PtrParam;
use super::reg_args::RegParam;
use super::{ice, Cx, FnLower, LInfo, LState, LkMode, ScopeKind, Work};
use crate::vir::{
    BlockId, Const, Function, Local, Operand, ParamAttrs, Place, Proj, Rvalue, SrcLoc, Ty,
};

impl<'c, 'h> FnLower<'c, 'h> {
    /// An empty function builder with an entry block (for user functions and glue alike).
    pub(super) fn bare(cx: &'c mut Cx<'h>, targs: Vec<TyId>) -> Self {
        let mut lw = FnLower {
            cx,
            targs,
            glue: false,
            concat_hint: false,
            many_strict: false,
            many_scoped: false,
            locals: vec![],
            // Most functions have a few blocks: room for them at once, not grown to in steps.
            blocks: Vec::with_capacity(8),
            half_locals: Default::default(),
            inline_calls: vec![],
            block_locs: Vec::with_capacity(8),
            loc: None,
            caller_loc: None,
            caller_arg: None,
            live: vec![],
            cur: BlockId(0),
            info: vec![],
            scopes: vec![],
            out_ptr: None,
            reg_slot: None,
            ret_ty: None,
            throws: None,
            never_throws: None,
            div_zero_bbs: vec![],
            ref_bindings: FxHashSet::default(),
            held_fns: FxHashMap::default(),
            frozen: FxHashSet::default(),
            frozen_args: false,
            proj_hold: None,
            unset_use: None,
            unset_deref: None,
            unset_exempt: None,
            changed: None,
            scope_stores: None,
            refers: FxHashMap::default(),
            known_fns: FxHashMap::default(),
            frozen_binds: false,
            read_target: false,
            owner_write: false,
            outlives_drops: false,
            view_writes: None,
            mirror_drop: false,
            any_context: None,
            cast_fail: Default::default(),
            any_write: false,
            any_exact_args: false,
            keeps_members: false,
            first_items: 0,
            any_fn_code: None,
            view_loops: Default::default(),
            str_datas: vec![],
            lk_mode: None,
            lk_needed: false,
            by_mode_branch: None,
            rw_reader: None,
            mode: LkMode::Plain,
            own_captures: false,
            own_deep: false,
            args_to_caller: false,
            kept_args: 0,
            changed_args: 0,
            kept_handed: vec![],
            kept_drops: vec![],
            read_info: Default::default(),
            lock_callback: None,
            lent_capture: None,
            scope_ends: FxHashMap::default(),
            asyncx: None,
            lazy_call: false,
            apart_callee: None,
            apart_ret: None,
            raw_leaf: false,
            awaited_error: false,
            in_any_error_glue: false,
            lazy_returns: vec![],
            awaited_call: false,
            awaited_result: None,
            view_widen: false,
            spread_last: false,
            retain_hops: false,
            pending_borrows: vec![],
            held_atomics: vec![],
            share_binds: false,
            read_copy: false,
            binds_copy: false,
            ref_binds: Default::default(),
            part_written: false,
            part_private: 0,
            part_stores: None,
            plain_tuples: FxHashSet::default(),
            instance: None,
            transfer_call: false,
            proxy_recv: None,
            super_call: false,
            tla_site: None,
            same_mode: false,
            value_mode: false,
            key_mode: false,
            bits_mode: false,
            init_locals: None,
            init_flagged: vec![],
            ctor_self: None,
            init_stack: vec![],
            frame_closures: FxHashSet::default(),
            closure_written: FxHashSet::default(),
            replacing: vec![],
            const_closures: FxHashMap::default(),
            direct_siblings: FxHashMap::default(),
            called_here: FxHashSet::default(),
            caller_bound: FxHashSet::default(),
            closure_assigned: None,
            closure_changed: None,
            self_env: None,
            in_reflect: false,
            ref_loads: false,
            epoch_exempt: false,
            entry_no_steps: false,
            joins: vec![],
            cancelling: false,
            proxy_routes: false,
            held_orders: vec![],
            kept_now: FxHashMap::default(),
            named_again: FxHashMap::default(),
            spread_reads: None,
            spreads_late: vec![],
            spread_vars: vec![],
            any_call_routes: false,
            other_key: false,
            cast_routes: false,
            refusing: false,
            slot_catch: false,
            finally_left: vec![],
            carrying_exits: 0,
            leaving_by_error: false,
            held_targets: vec![],
            for_heads: vec![],
            loop_conds: 0,
            pinned_base: None,
            user_body: false,
            uncaught_glue: super::frozen_mark::UncaughtVia::Inline,
            record_fill: 0,
            copied_members: false,
            string_site: false,
            string_fill: false,
            element: None,
            any_memo: None,
            items_up: None,
            fits_depth: None,
            pads: Default::default(),
            never_clean: Default::default(),
            never_clean_added: Vec::new(),
        };
        lw.mode = lw.cx.cur_mode;
        lw.own_captures = lw.cx.cur_own;
        lw.own_deep = lw.cx.cur_own_deep;
        let entry = lw.new_block();
        lw.live[entry.0 as usize] = true;
        lw
    }

    /// The function `work` asks for; an internal error of it names the function or type.
    pub(super) fn build(cx: &'c mut Cx<'h>, work: &Work) -> Function {
        let mut f = velt_common::ice::noting(
            cx,
            |cx| FnLower::build_work(cx, work),
            |cx| cx.place_of(work),
        );
        f.trim();
        f
    }

    fn build_work(cx: &'c mut Cx<'h>, work: &Work) -> Function {
        match work {
            // `Cx::build_now` builds the inner `Work` in checked mode.
            Work::Checked(w)
            | Work::Read(w)
            | Work::ReadOwn(w)
            | Work::ByMode(w)
            | Work::Deferred(w) => Self::build_work(cx, w),
            Work::Fn(def, targs) => Self::lower_fn(cx, *def, targs, None, 0, &[], false),
            Work::Apart(def, targs) => Self::lower_fn(cx, *def, targs, None, 0, &[], true),
            Work::Tracked(def, targs, at) => {
                Self::lower_fn(cx, *def, targs, Some(*at), 0, &[], false)
            }
            Work::Frozen(def, targs, mask, at, fns) => {
                Self::lower_fn(cx, *def, targs, *at, *mask, fns, false)
            }
            Work::Glue(g, t) => Self::build_glue(cx, *g, *t),
            Work::Thunk(kind, def, targs) => Self::build_thunk(cx, *kind, *def, targs),
            Work::EnvDrop(def, targs) => Self::build_env_drop(cx, *def, targs),
            Work::EnvDropFrame(def, targs) => Self::build_frame_env_drop(cx, *def, targs),
            Work::EnvClone(def, targs) => Self::build_env_clone(cx, *def, targs),
            Work::EnvTrace(def, targs) => Self::build_env_trace(cx, *def, targs),
            Work::EnvTransfer(def, targs) => Self::build_env_transfer(cx, *def, targs),
            Work::EnvLeft(def, targs, w) => Self::build_env_left(cx, *def, targs, *w),
            Work::FnRoot => Self::build_fn_root(cx),
            Work::FnSame => Self::build_fn_same(cx),
            Work::Oob(signed) => Self::build_oob(cx, *signed),
            Work::UndefinedIndex(signed, set) => Self::build_undefined_index(cx, *signed, *set),
            Work::ArrayGrow => Self::build_array_grow(cx),
            Work::ArrayTooLong => Self::build_array_too_long(cx),
            Work::RcOverflow => Self::build_rc_overflow(cx),
            Work::ArrayAppend(t) => Self::build_array_append(cx, *t),
            Work::ArrayOwnerDrop => Self::build_array_owner_drop(cx),
            Work::KeyOrderMove => Self::build_key_order_move(cx),
            Work::Main => Self::build_main(cx),
            Work::SyncMainRoot => Self::build_sync_main_root(cx),
            Work::MainFinish => Self::build_main_finish(cx),
            Work::MainFailed => Self::build_main_failed(cx),
            Work::Poll(def, targs) => Self::build_poll(cx, *def, targs),
            Work::AsyncDrop(def, targs) => Self::build_async_drop(cx, *def, targs),
            Work::AsyncCloseStart(def, targs) => Self::build_close_start(cx, *def, targs),
            Work::GenThrow(def, targs) => Self::build_gen_throw(cx, *def, targs),
            Work::GenReturn(def, targs) => Self::build_gen_return(cx, *def, targs),
            Work::GenError(def, targs) => Self::build_gen_error(cx, *def, targs),
            Work::ValuePoll(def, targs) => Self::build_value_poll(cx, *def, targs),
            Work::ValueDrop(def, targs) => Self::build_value_drop(cx, *def, targs),
            Work::AllPoll(t) => Self::build_all_poll(cx, *t),
            Work::AllDrop(t) => Self::build_all_drop(cx, *t),
            Work::RaceBoxPoll(t) => Self::build_race_box_poll(cx, *t),
            Work::RaceBoxDrop(t) => Self::build_race_box_drop(cx, *t),
            Work::SettledPoll => Self::build_settled_poll(cx),
            Work::WidenPoll(from, to) => Self::build_widen_poll(cx, *from, *to),
            Work::WidenDrop(from, to) => Self::build_widen_drop(cx, *from, *to),
            Work::AdoptPoll(p) => Self::build_adopt_poll(cx, *p),
            Work::AdoptDrop(p) => Self::build_adopt_drop(cx, *p),
            Work::Unclaimed(t) => Self::build_unclaimed(cx, *t),
            Work::Init(t, e) => Self::build_init(cx, *t, *e),
            Work::GenNew(def, targs) => Self::build_gen_new(cx, *def, targs),
            Work::GenFree(def, targs) => Self::build_gen_free(cx, *def, targs),
            Work::GenTrace(def, targs) => Self::build_gen_trace(cx, *def, targs),
            Work::ModuleInit(from, to) => Self::build_module_init(cx, *from, *to),
            Work::ModuleDrop => Self::build_module_drop(cx),
            Work::StaticsDrop => Self::build_statics_drop(cx),
            Work::ModuleAccess(a) => Self::build_module_access(cx, *a),
            Work::ModuleCopy => Self::build_module_copy(cx),
            Work::CExport(i) => Self::build_c_export(cx, *i),
            Work::CThunk(d, f) => Self::build_c_thunk(cx, *d, *f),
            Work::CTrampoline(c, k) => Self::build_c_trampoline(cx, *c, *k),
            Work::CDrain(c, k) => Self::build_c_drain(cx, *c, *k),
            Work::AddressThunk(def, targs) => Self::build_address_thunk(cx, *def, targs),
        }
    }

    /// Substitute the current type arguments into a HIR type.
    pub(super) fn sub(&mut self, t: TyId) -> TyId {
        let targs = std::mem::take(&mut self.targs);
        let r = self.cx.subst(t, &targs);
        self.targs = targs;
        r
    }

    /// VIR type of a HIR type in the current instance.
    pub(super) fn vty(&mut self, t: TyId) -> Ty {
        let t = self.sub(t);
        self.cx.ty(t)
    }

    pub(super) fn needs_drop(&mut self, t: TyId) -> bool {
        let t = self.sub(t);
        self.cx.needs_drop(t)
    }

    pub(super) fn kind(&mut self, t: TyId) -> TyKind {
        let t = self.sub(t);
        self.cx.kind(t)
    }

    /// A user function instance; `caller` is the call site of a caller-tracking instance, `apart`:
    /// its caller takes the result apart (apart_returns.rs).
    fn lower_fn(
        cx: &'c mut Cx<'h>,
        def: DefId,
        targs: &[TyId],
        caller: Option<SrcLoc>,
        frozen: u64,
        fns: &[super::frozen::KnownFn],
        apart: bool,
    ) -> Function {
        let hir_prog = cx.hir;
        let hir::Def::Fn(f) = hir_prog.def(def) else {
            ice("function instance is not a Def::Fn")
        };
        if frozen != 0 && (f.is_generator || f.is_async) {
            ice("a frozen instance of an async function or generator");
        }
        if cx.hir.entry_of(def).is_some() {
            return cx.declare_entry(f, caller.is_some());
        }
        if f.is_generator {
            return Self::build_gen_fn(cx, def, targs);
        }
        if f.is_async {
            return Self::build_async_new(cx, def, targs);
        }
        let instance = (f.captures.is_empty()).then(|| cx.callee_id(def, targs));
        let mut lw = FnLower::bare(cx, targs.to_vec());
        lw.instance = instance;
        // The prologue (binding params and captures, copying modified params, making cells) has
        // no source location: a debugger stopping at a function's first located code finds its
        // params and captures bound. `lower_body` locates the code from there on.
        lw.loc = None;
        // A text helper writes its caller's site into its stops itself (track_caller.rs).
        lw.caller_loc = caller.or_else(|| {
            lw.cx
                .reports_own_site(def)
                .then_some(super::srcloc::UNKNOWN_LOC)
        });
        let ret = lw.sub(f.ret);
        lw.apart_ret = apart.then(|| lw.cx.apart_ty(ret)).flatten();
        let ret = lw.apart_ret.unwrap_or(ret);
        lw.ret_ty = Some(ret);
        lw.set_throws(def, targs);
        lw.ctor_self = lw.ctor_class(def, f);
        lw.epoch_exempt = f.name.starts_with(super::epoch_sections::EPOCH_MODULE);
        lw.in_reflect = f
            .name
            .starts_with(super::any_proxy::PRELUDE_REFLECT_METHODS);
        let mut pick = |c: &hir::Expr| lw.const_cond(c);
        let scan = FlagScan::run_picking(hir_prog, &f.body, Some(&mut pick));
        lw.ref_bindings = scan.ref_bindings.iter().copied().collect();
        let found = super::frame_envs::scan(hir_prog, f);
        (lw.frame_closures, lw.direct_siblings) = (found.frame, found.siblings);
        lw.called_here = found.called_here;
        let (params, attrs) = lw.declare_locals(def, f);
        // A `Work::ByMode` instance: in read mode its entry runs the closure's other instance.
        if let Some(target) = lw.cx.by_mode_target.take() {
            let abi = lw.cx.ret_abi(ret, lw.throws);
            lw.by_mode_entry(target, params.len(), abi.ret);
        }
        // Lowering the body may build other functions first: their params are not these.
        let unique = std::mem::take(&mut lw.cx.declared_unique);
        // Bit `i`: `params[i]`, whose leading entries are the captures (bound to their inner
        // locals).
        lw.frozen = (0..f.params.len().min(64))
            .filter(|i| frozen & (1 << i) != 0)
            .map(|i| match f.captures.get(i) {
                Some(c) => c.inner,
                None => f.params[i].local,
            })
            .collect();
        lw.known_fns = fns
            .iter()
            .filter_map(|k| Some((f.params.get(k.param as usize)?.local, k.clone())))
            .collect();
        lw.declare_drop_flags(f, &scan);
        if !lw.cx.by_ref_param(def, &lw.targs) {
            for p in &f.params {
                lw.copy_modified_param(f, p);
                let i = p.local.0 as usize;
                // One in a cell gets its share as the cell is made (cells.rs `box_param`).
                if scan.assigned[i] && !f.body.locals[i].boxed {
                    lw.own_assigned_param(p);
                }
            }
        }
        let abi = lw.cx.ret_abi(ret, lw.throws);
        lw.lazy_returns = lw.cx.lazy_returns_of(def, f);
        lw.call_same_fn(def, f);
        lw.lower_body(f);
        lw.by_mode_done();
        lw.describe_locals(f, f.params.len());
        lw.describe_dict(def, f);
        let mut symbol = lw.cx.instance_symbol(&f.name, targs);
        match caller {
            // `_L` never follows a mangled name or `_T` list, so instances stay distinct.
            Some(super::srcloc::ARG_LOC) => symbol.push_str("_LA"),
            Some(at) => {
                let file = lw.cx.file_tag(at.file);
                symbol.push_str(&format!("_L{file:x}_{}_{}", at.line, at.col))
            }
            None => {}
        }
        if frozen != 0 {
            // `_Z` follows no mangled name, list or `_L` suffix either.
            symbol.push_str(&format!("_Z{frozen:x}"));
        }
        if apart {
            symbol.push_str("_P");
        }
        for k in fns {
            // `_K` neither: the param, the closure and its instance.
            let c = lw.cx.instance_symbol("", &k.targs);
            let def = lw.cx.number_of(super::program::Numbered::Def, k.def.0);
            symbol.push_str(&format!("_K{}_{def}_{:x}{c}", k.param, k.captures));
        }
        lw.cx.declared_unique = unique;
        // A `never` function (a throw helper such as `corrupt(what): never`) returns only
        // through its error, if at all: its calls are cold (`Function::cold`).
        let cold = lw.cx.is_never(ret);
        let inline = lw.cx.inline_of(def);
        let rare = lw.cx.is_rare(def);
        let mut func = lw.finish(symbol, params, abi.ret);
        func.param_attrs = attrs;
        func.cold = cold;
        func.inline = inline;
        func.rare = rare;
        // `@targetFeature`'s set (sema and velt_vir share the features' table).
        func.target = hir_prog
            .cpu_targets()
            .get(&def)
            .copied()
            .unwrap_or_default();
        func
    }

    /// Env param (closures), params in HIR order, the out-pointer, then all other HIR locals.
    /// Returns the VIR param types and their attributes (param_attrs.rs).
    fn declare_locals(&mut self, def: DefId, f: &FnDef) -> (Vec<Ty>, Vec<ParamAttrs>) {
        let mut info: Vec<Option<LInfo>> = f.body.locals.iter().map(|_| None).collect();
        let mut params = vec![];
        let mut attrs = vec![];
        let env = (!f.captures.is_empty()).then(|| {
            params.push(Ty::Ptr);
            attrs.push(ParamAttrs::default());
            self.new_local(Ty::Ptr, Some("env".into()))
        });
        let captured: FxHashSet<_> = f.captures.iter().map(|c| c.inner).collect();
        let by_ref = self.cx.by_ref_param(def, &self.targs);
        // Params passed in a register (`reg_param`): (HIR local, VIR param, its slot layout).
        let mut in_regs: Vec<(usize, Vec<Local>, RegParam)> = vec![];
        // A rest parameter that is a tuple here, taken as its elements (`rest_tuple_params.rs`).
        let mut rest_tuple = None;
        for p in &f.params {
            if captured.contains(&p.local) {
                continue;
            }
            let decl = &f.body.locals[p.local.0 as usize];
            if let Some(ts) = self.rest_tuple_of(def, f, p) {
                let name = decl.name.clone();
                rest_tuple = Some(self.rest_tuple_params(p, &ts, &name, &mut params, &mut attrs));
                continue;
            }
            let ty = self.sub(p.ty);
            let vt = self.cx.ty(ty);
            if let Some(reg) = (!by_ref)
                .then(|| self.cx.reg_param(def, ty, p.mode))
                .flatten()
            {
                let mut vs = vec![];
                for t in reg.tys() {
                    params.push(t);
                    attrs.push(ParamAttrs::default());
                    vs.push(self.new_local(t, Some(decl.name.clone())));
                }
                let mut li = LInfo::new(Some(vs[0]), ty, true, false, LState::Init);
                li.fixed = !decl.mutable;
                info[p.local.0 as usize] = Some(li);
                in_regs.push((p.local.0 as usize, vs, reg));
                continue;
            }
            let indirect = match vt {
                Ty::Unit => false,
                Ty::Agg(_) => true,
                _ => by_ref,
            };
            let vir = (vt != Ty::Unit).then(|| {
                let pt = if indirect { Ty::Ptr } else { vt };
                params.push(pt);
                // Every class-typed param points to its object (not only `this`): sema's
                // exclusivity rule covers all params alike (param_attrs.rs).
                let shape = match (indirect, self.cx.is_class(ty)) {
                    (true, _) => PtrParam::Value(vt),
                    (false, true) => PtrParam::Object,
                    (false, false) => PtrParam::NotPtr,
                };
                // `Mutex.with` callbacks write the locked value through a by-reference param
                // whatever its mode; a param the body modifies (`mutable`) is never read-only.
                let mode = match by_ref && !matches!(vt, Ty::Agg(_)) {
                    true => None,
                    false => Some(p.mode),
                };
                // A function that may run a hook of the program (sema's `runs_code`: `${q}` of
                // a `q: T`, loose `==`, `JSON.stringify`, `console.log`, ...) may write an object
                // whose class has one, while sema infers the param unchanged (#4475).
                let hooked =
                    self.cx.hir.runs_code().contains(&def) && self.cx.code_may_write(ty, 0);
                let written = decl.mutable || by_ref || hooked;
                let a = self.cx.param_attrs(mode, ty, shape, written);
                if a.noalias || a.frozen {
                    self.cx.note_unique_param(attrs.len(), ty);
                }
                attrs.push(a);
                self.new_local(pt, Some(decl.name.clone()))
            });
            let droppable = p.mode == PassMode::Owned && self.cx.tracked(ty);
            let mut li = LInfo::new(vir, ty, indirect, droppable, LState::Init);
            li.fixed = p.mode == PassMode::Copy && !by_ref && !decl.mutable;
            info[p.local.0 as usize] = Some(li);
        }
        // A shared instance: its dictionary, after the user's params (shape/).
        if let Some(inst) = self.cx.shared_being_built(def, &self.targs) {
            params.push(Ty::Ptr);
            attrs.push(ParamAttrs::default());
            let l = self.new_local(Ty::Ptr, Some("$types".into()));
            self.cx
                .shapes
                .insts
                .get_mut(&inst)
                .expect("ICE: shared")
                .param = Some(l);
        }
        // An instance that takes its caller's location: the pointer to it (track_caller.rs).
        if self.caller_loc == Some(super::srcloc::ARG_LOC) {
            params.push(Ty::Ptr);
            attrs.push(ParamAttrs::default());
            self.caller_arg = Some(self.new_local(Ty::Ptr, Some("caller.at".into())));
        }
        let abi = self
            .cx
            .ret_abi(self.ret_ty.unwrap_or_else(|| ice("ret")), self.throws);
        if let Some(out) = abi.out {
            self.out_ptr = Some(self.new_local(Ty::Ptr, Some("ret.out".into())));
            params.push(Ty::Ptr);
            attrs.push(self.cx.out_ptr_attrs(out));
        }
        if let Some(reg) = abi.reg {
            // The result is written through `ret.out` as through an out-pointer, into a slot
            // of this frame; `return` hands back the slot's `V128` (`exit_return`).
            let slot = self.new_local(Ty::Agg(reg.slot), Some("ret.slot".into()));
            let out = self.new_local(Ty::Ptr, Some("ret.out".into()));
            let a = self.addr(proj(&Place::local(slot), Proj::Cast(reg.value)));
            self.assign(Place::local(out), Rvalue::Use(a));
            self.out_ptr = Some(out);
            self.reg_slot = Some(slot);
        }
        // A param passed in a register is written to a slot of the frame, and read through a
        // pointer to it as a param passed by pointer is.
        for (l, vs, reg) in in_regs {
            let p = self.reg_incoming(&vs, &reg);
            if let Some(i) = info[l].as_mut() {
                i.vir = Some(p);
            }
        }
        if let Some(env) = env {
            let env = self.wrapper_own_env(def, env);
            self.self_env = Some(env);
            // Of a variable in a cell, another closure or the creator may assign it.
            let cells = f.captures.iter().map(|c| c.inner);
            self.closure_written = cells
                .filter(|l| f.body.locals[l.0 as usize].boxed)
                .collect();
            self.bind_captures(def, f, env, &mut info);
        }
        if let Some(r) = rest_tuple {
            self.finish_rest_tuple(r, &mut info);
        }
        self.declare_body_locals(f, info);
        (params, attrs)
    }

    /// Every HIR local not declared yet (params, captures): a VIR local of its value type, or a
    /// pointer for bindings by reference. Installs the complete `info` table.
    pub(super) fn declare_body_locals(&mut self, f: &FnDef, mut info: Vec<Option<LInfo>>) {
        for (i, ld) in f.body.locals.iter().enumerate() {
            if info[i].is_none() {
                let ty = self.sub(ld.ty);
                let by_ref = self.ref_bindings.contains(&hir::LocalId(i as u32));
                let t = self.cx.ty(ty);
                let cell = ld.boxed && t != Ty::Unit;
                let (vt, indirect) = match t {
                    _ if cell => (Ty::Ptr, true),
                    Ty::Agg(_) if by_ref => (Ty::Ptr, true),
                    t => (t, false),
                };
                let vir = (vt != Ty::Unit).then(|| self.new_local(vt, Some(ld.name.clone())));
                let cursor = ld
                    .cursor
                    .then(|| self.bare_cursor(hir::LocalId(i as u32), t, cell));
                let bare = cursor == Some(true);
                let droppable = cell || vir.is_some() && !by_ref && !bare && self.cx.tracked(ty);
                let mut li = LInfo::new(vir, ty, indirect, droppable, LState::Uninit);
                li.cursor = cursor;
                li.cell = cell;
                li.in_cell = cell;
                li.fixed = !ld.mutable && !cell && !by_ref && !ld.weak;
                li.weak = ld.weak.then_some(ty);
                info[i] = Some(li);
            }
        }
        self.info = info
            .into_iter()
            .map(|i| i.unwrap_or_else(|| ice("undeclared local")))
            .collect();
    }

    /// Allocate drop flags (initialized to `false` in the entry block so they are always defined)
    /// and record which locals zero their moved-out fields (`LInfo::zero_parts`).
    pub(super) fn declare_drop_flags(&mut self, f: &FnDef, scan: &super::flags::Scan) {
        for (i, &zero) in scan.zero_parts.iter().enumerate() {
            self.info[i].zero_parts = zero;
            self.info[i].fate = scan.fate[i];
            self.info[i].assigned = scan.assigned[i];
        }
        for (i, &needs_flag) in scan.flagged.iter().enumerate() {
            let ty = self.info[i].ty;
            let frees = self.info[i].cell || self.cx.needs_drop(ty);
            if self.info[i].droppable && needs_flag && frees {
                let name = format!("{}.dropflag", f.body.locals[i].name);
                let fl = self.new_local(Ty::Bool, Some(name));
                self.info[i].flag = Some(fl);
                self.assign(
                    Place::local(fl),
                    Rvalue::Use(Operand::Const(Const::Bool(false), Ty::Bool)),
                );
            }
        }
    }

    pub(super) fn lower_body(&mut self, f: &FnDef) {
        self.user_body = !(f.name).starts_with(velt_common::std_modules::CANONICAL_PREFIX);
        let in_module = |ms: &[&str]| {
            ms.iter().any(|m| {
                f.name
                    .strip_prefix(m)
                    .is_some_and(|rest| rest.starts_with("::"))
            })
        };
        // With one error type for all, std's functions hand on what an `any` they ask throws too
        // (can_throw/ finds which do).
        let all = self.cx.hir.types().one_error.is_some();
        self.proxy_routes = self.user_body
            || in_module(&velt_common::std_modules::PROXY_MODULES)
            || all && self.cx.trap_errors();
        self.any_call_routes =
            self.user_body || all || velt_common::std_modules::calls_any_for_caller(&f.name);
        self.cast_routes = in_module(&velt_common::std_modules::CAST_CATCH_MODULES);
        // Before a param moves into its cell: a state dropped unstarted still holds the value.
        if self.asyncx.is_some() {
            self.cancel_before_start(f);
        }
        // Outermost scope: owned params, dropped on every return.
        self.push_scope(ScopeKind::Block);
        for p in &f.params[f.captures.len()..] {
            self.box_param(f, p);
        }
        for p in &f.params {
            if self.info[p.local.0 as usize].droppable {
                self.mark_init(p.local);
                self.register_local_drop(p.local);
            }
        }
        // One called as a function that throws nothing has no one to hand an error to.
        let plain = self.cx.cur_def.is_some_and(|d| self.cx.plain_fn(d));
        self.push_scope(match plain {
            true => ScopeKind::Uncaught,
            false => ScopeKind::Block,
        });
        self.enter_span(f.span);
        self.note_scope_ends(&f.body.block, true);
        let block = &f.body.block;
        let taken = self.never_params_taken(&block.stmts);
        self.ctor_entry_inits();
        let unit_super = self.unit_super_at(f);
        // `return <union holding the promise of the body's only call>;` as the whole body: that
        // promise is left unstarted for the caller (async_fn/lazy_union.rs).
        let lazy_return = match (&block.stmts[..], &block.value) {
            ([s], None) => match &s.kind {
                hir::StmtKind::Return(Some(v)) => {
                    self.asyncx.is_none() && !self.in_generator() && self.lazy_union_body(v)
                }
                _ => false,
            },
            _ => false,
        };
        for (i, s) in block.stmts.iter().enumerate().skip(taken) {
            if lazy_return {
                self.lazy_call = true;
            }
            let rest = (&block.stmts[i + 1..], block.value.as_deref());
            self.note_spread_reads(s, rest);
            self.note_awaited_join(s, rest);
            self.stmt(s);
            self.lazy_call = false;
            if unit_super == Some(i) {
                self.unit_super_inits();
            }
            self.note_str_data(s, (&block.stmts[i + 1..], block.value.as_deref()));
        }
        // A generator's body yields its values and returns nothing.
        let returns_value = !self.returns_unit() && !self.in_generator();
        if let Some(v) = &f.body.block.value {
            // A trailing value expression of a function body is its return value.
            self.push_scope(ScopeKind::Temps);
            if returns_value {
                // A union holding the promise of the body's only call: that promise is left
                // unstarted for the caller (async_fn/lazy_union.rs).
                if block.stmts.is_empty() && self.asyncx.is_none() && self.lazy_union_body(v) {
                    self.lazy_call = true;
                }
                // A call's promise returned unstarted (async_fn/lazy_return.rs).
                self.lazy_call |= self.lazy_return(v);
                let op = self.returned_value(v);
                self.lazy_call = false;
                self.emit_return(Some(op));
            } else {
                self.expr(v);
            }
            self.pop_scope();
        }
        if returns_value {
            // Sema guarantees non-void functions return on every path.
            self.terminate(crate::vir::Terminator::Unreachable);
        } else {
            self.emit_return(None);
        }
        self.pop_scope();
        self.pop_scope();
        self.note_read_params(f);
    }

    /// A Copy aggregate param the body modifies gets its own copy: calls through the borrow ABI
    /// (function values, vtables) pass a pointer to the caller's value, which must not change.
    /// (Not for `Mutex.with` callbacks, which write the locked value on purpose, nor for a
    /// captured cell: its local is the cell pointer, which a closure made here captures in turn
    /// and through which every write must go, #3853 #3973.)
    fn copy_modified_param(&mut self, f: &FnDef, p: &hir::Param) {
        let l = p.local.0 as usize;
        if p.mode != PassMode::Copy || !f.body.locals[l].mutable || self.info[l].in_cell {
            return;
        }
        // A tuple the body changes is the caller's tuple in JavaScript: its type is counted once
        // the program also writes it (boxing/tuples.rs), and the param then points to it. (The
        // caller records nothing for a `Copy` argument, call.rs `lower_args`.)
        let info = &self.info[l];
        let ty = info.ty;
        self.cx.note_tuple_copy(ty);
        let (Some(ptr), true) = (info.vir, info.indirect) else {
            return;
        };
        let vt = self.cx.ty(ty);
        let copy = self.new_local(vt, Some(f.body.locals[l].name.clone()));
        let src = Place {
            local: ptr,
            proj: vec![Proj::Deref(vt)],
        };
        self.assign(Place::local(copy), Rvalue::Use(Operand::Copy(src)));
        self.info[l].vir = Some(copy);
        self.info[l].indirect = false;
    }

    /// A `Copy` param with a counted tuple in it that the body gives another value: the function
    /// owns what the variable holds (a share of the caller's, then what it is given), which each
    /// assignment releases. One it only reads or changes in place is lent.
    fn own_assigned_param(&mut self, p: &hir::Param) {
        let i = p.local.0 as usize;
        let (ty, held) = (self.info[i].ty, self.info[i].vir);
        if p.mode != PassMode::Copy || self.info[i].in_cell || !self.cx.needs_drop(ty) {
            return;
        }
        let Some(l) = held else { return };
        let v = self.share_value(Operand::Copy(Place::local(l)), ty);
        self.assign(Place::local(l), Rvalue::Use(v));
        self.info[i].droppable = true;
    }

    /// The function's declared result is `void`/`never` (possibly wrapped in a `Result`).
    fn returns_unit(&mut self) -> bool {
        let r = self.ret_ty.unwrap_or_else(|| ice("ret"));
        self.cx.is_unit(r)
    }

    /// Place of the value written through the out-pointer (the Ok payload for throwing fns).
    pub(super) fn out_place(&mut self) -> Place {
        let out = self.out_ptr.unwrap_or_else(|| ice("no out pointer"));
        let ret = self.ret_ty.unwrap_or_else(|| ice("ret"));
        match self.out_error() {
            Some(e) => {
                let r = self.cx.intern(TyKind::Result(ret, e));
                let rv = self.cx.ty(r);
                let view = self.cx.view(r, 0);
                Place {
                    local: out,
                    proj: vec![Proj::Deref(rv), Proj::Cast(view), Proj::Field(1)],
                }
            }
            None => {
                let rv = self.cx.ty(ret);
                Place {
                    local: out,
                    proj: vec![Proj::Deref(rv)],
                }
            }
        }
    }
}
