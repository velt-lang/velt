//! Calls to user functions and `declare function` externs: argument passing per `PassMode`,
//! aggregate results through a caller-provided out-pointer, and `Result` checks after calls to
//! throwing functions (convention in lib.rs). Calls through function values, vtables and
//! interface values use the borrow ABI (callee.rs).

use velt_sema::hir::{self, DefId, PassMode, TyId, TyKind};

use super::arg_moves::PartOp;
use super::callee::Gives;
pub(super) use super::copied_args::transferred;
use super::operand::proj;
use super::spawn_args::GivenArgs;
use super::stabilize::ArgReach;
pub(super) use super::stabilize::Stabilize;
use super::view_unswitch::plain::FLOAT_INDEX;
use super::{ice, unit, FnLower, LkMode, Work};
use crate::vir::{self, Operand, Place, Proj, Rvalue, Ty};

impl FnLower<'_, '_> {
    pub(super) fn call_expr(
        &mut self,
        callee: &hir::Callee,
        args: &[hir::Expr],
        ty: TyId,
        used: bool,
    ) -> Operand {
        let transfer = std::mem::take(&mut self.spawning.transfer_call);
        self.note_call_use(callee, args);
        match callee {
            hir::Callee::Intrinsic(i) => self.intrinsic(*i, args, ty),
            hir::Callee::Def(def, targs) => match self.cx.hir.def(*def) {
                hir::Def::Fn(f) => {
                    self.note_std_call(*def, f.span);
                    self.check_undefined_receiver(*def, args);
                    let targs: Vec<TyId> = targs.iter().map(|&t| self.sub(t)).collect();
                    if let Some(v) = self.type_test_call(*def, &targs, args) {
                        return v;
                    }
                    if let Some(v) = self.builder_append_literal(&f.name, args) {
                        return v;
                    }
                    if let Some(v) = self.std_builder_call(&f.name, args) {
                        return v;
                    }
                    // `join` of symbols in a `try` (template/symbol_join.rs).
                    if let Some(v) = self.symbol_join(&f.name, args, ty) {
                        return v;
                    }
                    // A `TypeError` of `Proxy` or `Reflect` a `catch` here takes
                    // (fault_variants.rs).
                    if let Some(v) = self.fault_variant_call(*def, &targs, &f.name, args) {
                        return v;
                    }
                    let v = self.call_def(*def, targs, vec![], args);
                    self.after_super_inits(*def);
                    v
                }
                hir::Def::ExternFn(x) if x.host.is_some() => self.host_call(*def, args),
                hir::Def::ExternFn(x) if x.c.is_some() => self.c_call(*def, args),
                hir::Def::ExternFn(_) => self.extern_call(*def, args),
                _ => ice(format_args!(
                    "call of a non-function definition ({})",
                    def.0
                )),
            },
            hir::Callee::Indirect(f) => self.call_indirect(f, args, ty, transfer, used),
            hir::Callee::Virtual { slot } => self.call_virtual(*slot, args, ty, transfer),
            hir::Callee::Dyn {
                slot,
                method_type_args,
            } => self.call_dyn(*slot, method_type_args, args, ty, transfer),
            hir::Callee::ParamMethod {
                iface,
                iface_args,
                slot,
                method_type_args,
            } => {
                let recv = args
                    .first()
                    .unwrap_or_else(|| ice("method call without receiver"));
                let recv_ty = self.sub(recv.ty);
                let iargs: Vec<TyId> = iface_args.iter().map(|&t| self.sub(t)).collect();
                let own = self.cx.dyn_own_impl(*iface, &iargs, recv_ty);
                if let Some(slot) = (!own)
                    .then(|| self.dyn_slot_for(*iface, *slot, recv_ty))
                    .flatten()
                {
                    // An interface value instantiating a type parameter bound by an
                    // interface its interface is or extends (#1368): through its table.
                    return self.call_dyn(slot, method_type_args, args, ty, transfer);
                }
                if let Some(field) = self.dyn_getter_only(*iface, *slot, recv_ty) {
                    // A write to a field the value has only a getter for: Node's `TypeError`
                    // in strict code.
                    self.panic_msg(&format!(
                        "TypeError: Cannot set property {field} of #<Object> which has only a getter"
                    ));
                    self.terminate(vir::Terminator::Unreachable);
                    let dead = self.new_block();
                    self.switch_to(dead);
                    let vt = self.cx.ty(ty);
                    return self.zero_value(vt);
                }
                let want = self.sub(ty);
                if let Some(v) = self.param_field_routed((*iface, *slot), recv, (recv_ty, want)) {
                    // A typed proxy's field, its trap's error routed (proxy_routed.rs).
                    return v;
                }
                if let Some(v) = self.param_field_write_routed((*iface, *slot), args, recv_ty) {
                    // A typed proxy's field written, its trap's error routed.
                    return v;
                }
                let (def, mut targs) = self.resolve_param_method(*iface, &iargs, *slot, recv_ty);
                // A generic method's own type args follow its owner's.
                targs.extend(method_type_args.iter().map(|&t| self.sub(t)));
                self.same_function_type(def, &targs, ty);
                self.call_def(def, targs, vec![], args)
            }
        }
    }

    /// Direct call of a function instance; `pre` are already-lowered leading arguments.
    pub(super) fn call_def(
        &mut self,
        def: DefId,
        targs: Vec<TyId>,
        pre: Vec<Operand>,
        args: &[hir::Expr],
    ) -> Operand {
        let f = self.cx.fn_def(def);
        let modes: Vec<PassMode> = f.params[pre.len()..].iter().map(|p| p.mode).collect();
        let (ret, throws) = self.cx.call_sig(def, &targs);
        // Its result is taken apart at once (apart_returns.rs).
        let apart = self.apart_callee.take() == Some(def);
        let lent = self.frozen_shares_lent(args, &modes);
        let args = lent.as_deref().unwrap_or(args);
        // Frozen counted arguments and counted tables go to an instance that never counts them.
        let tables = self.table_mask(f, &modes, args, pre.len());
        let frozen = match self.cx.hir.entry_of(def) {
            // An entry of std's prebuilt object has the one instance.
            Some(_) => 0,
            None => self.frozen_mask(&modes, args, pre.len()) | tables,
        };
        let at = self.panic_loc().filter(|_| self.cx.tracks_caller(def));
        // A large caller-tracking callee, or any called from an instance that takes its own
        // caller's location, takes the location as its last argument (track_caller.rs).
        let arg_loc = super::srcloc::ARG_LOC;
        let by_arg = at.is_some_and(|l| l == arg_loc || self.cx.tracks_by_arg(def));
        let at = if by_arg { Some(arg_loc) } else { at };
        let loc_arg = by_arg.then(|| self.panic_at());
        // A direct call: the callee runs in this function's mode (`Work::Checked`).
        let work = match (frozen, at) {
            (0, Some(at)) => Work::Tracked(def, targs.clone(), at),
            (0, None) => Work::direct(def, targs.clone(), apart),
            (mask, at) => {
                let fns = self.known_fns_of(&modes, args, pre.len());
                Work::Frozen(def, targs.clone(), mask, at, fns)
            }
        };
        // A method of what a `read` callback captured (the caller's `push`, `set`, `add`), or a
        // function changing it, runs by the counts outside read mode, freeing after the reads
        // (`LkMode::Deferred`): what it is given to keep is counted the same way, or a copy of
        // what may be the store's (caller_stores.rs `keep_for_caller`), and its result is handed
        // to the reader (`hand_to_reader`). A result it couldn't take over (an object outside the
        // lock set holding lock-set objects, as an iterator) leaves the call in read mode.
        let changes_captured = pre.is_empty()
            && args.iter().zip(&modes).enumerate().any(|(i, (a, m))| {
                (i == 0 && f.self_ty.is_some() || *m == PassMode::BorrowMut)
                    && (self.captured_root(a) || self.callers_outside(a))
            });
        self.note_unknown(def, args, (pre.len(), ret));
        let rty = ret;
        let plain = changes_captured && self.runs_for_caller(def, rty, args, &modes);
        let own = matches!(work, Work::Apart(..));
        let mode = match plain {
            true => LkMode::Deferred,
            false => self.mode,
        };
        let fid = self.cx.func_direct(work, mode);
        // Not `super.m()`: JavaScript calls the base method without reading it from `this`.
        let sup = std::mem::take(&mut self.super_call);
        if f.self_ty.is_some() && !args.is_empty() && pre.is_empty() && !sup {
            let rty = self.sub(args[0].ty);
            if self.cx.is_class(rty) && self.cx.proxiable(rty) && !self.slots_call(def) {
                if let Some(name) = self.accessor_name(def, args.len()) {
                    let v = self.proxy_accessor_call((def, targs), args, (&name, ret));
                    return match apart.then(|| self.cx.apart_ty(ret)).flatten() {
                        Some(to) => self.apart_made(v, ret, to),
                        None => v,
                    };
                }
                self.proxy_recv = Some((def, targs.clone()));
            }
        }
        let mut argv = pre;
        // A quiet callee (quiet.rs) cannot reach what a borrow goes through: no shares. Nor can one quiet
        // for borrows, but it may move the buffer of an array it pushes onto.
        let quiet = self.cx.quiet(def);
        let lends = self.cx.quiet_for_borrows(def) && !args.iter().any(|a| self.in_array_buffer(a));
        let how = match quiet || lends {
            true => Stabilize::Facts,
            false if self.only_walks(&f.name, args) => Stabilize::Walks,
            false if self.quiet_for_plain_array(def, args) => Stabilize::IfView,
            false => Stabilize::Direct(self.cx.callee_id(def, &targs)),
        };
        if quiet || f.name == FLOAT_INDEX {
            // (An index's conversion reads only the number it is given.)
            self.note_quiet_call(fid, def, by_arg);
        }
        let outer = std::mem::replace(&mut self.frozen_args, frozen != 0);
        let to_caller = std::mem::replace(&mut self.args_to_caller, plain);
        let gives = self.gives(args);
        let gives = std::mem::replace(&mut self.read_info.gives, gives);
        let kept = match plain {
            true => self.kept_args_of(args, &modes),
            false => 0,
        };
        let kept = std::mem::replace(&mut self.kept_args, kept);
        let handed = std::mem::take(&mut self.kept_handed);
        let drops = std::mem::take(&mut self.kept_drops);
        // A modified param of a function also used as a value is `Borrow` (sema demotes it, as
        // calls through a value may alias it): the argument must still be the caller's object.
        let changed = (f.params[f.params.len() - modes.len()..].iter().enumerate())
            .filter(|(i, p)| *i < 64 && p.mode == PassMode::Borrow)
            .filter(|(_, p)| f.body.locals[p.local.0 as usize].mutable)
            .fold(0u64, |m, (i, _)| m | 1 << i);
        let changed = std::mem::replace(&mut self.changed_args, changed);
        self.cx.lent_args = self.cx.lent_mask(def, argv.len());
        argv.extend(self.lower_args(args, &modes, how, Some(def), tables >> argv.len()));
        self.changed_args = changed;
        argv.extend(loc_arg);
        let handed = std::mem::replace(&mut self.kept_handed, handed);
        let drops = std::mem::replace(&mut self.kept_drops, drops);
        self.kept_args = kept;
        self.args_to_caller = to_caller;
        self.read_info.gives = gives;
        self.frozen_args = outer;
        let whole = ret;
        let parts = apart.then(|| self.cx.apart_ty(whole)).flatten();
        let ret = parts.filter(|_| own).unwrap_or(whole);
        let view_sort = self.view_sort_branch(def, &targs, &argv);
        let refusable = self.refusable_set(def, &modes, args, &argv);
        let routed = match &refusable {
            Some(_) => None,
            None => self.record_routed(def, &modes, args, &argv, ret),
        };
        let routed = self.record_view_caught(routed, def, &modes, args, &argv, ret);
        let thrown = refusable.or_else(|| self.caught_write(def, &modes, args, &argv));
        let fault = thrown.is_none() && self.fault_call(&f.name);
        let (fid, argv, throws) = thrown.unwrap_or((fid, argv, throws));
        let callee = vir::Callee::Func(fid);
        // A frozen write's error, `ToString`'s or `JSON.stringify`'s, outside typed throw sets
        // (frozen_mark.rs): the call's own, not its arguments'.
        let json = velt_common::std_hooks::is_json_fault(&f.name);
        // (array_view/vectors.rs)
        let vector = (frozen == 0 && !fault).then(|| self.vector_access_of(&f.name, args));
        let r = match fault {
            _ if let Some(a) = vector.flatten() => self.vector_access(&a, &argv, ret, |lw| {
                lw.finish_call(vir::Callee::Func(fid), argv.clone(), ret, throws)
            }),
            true if json => self.json_fault(|lw| lw.finish_call(callee, argv, ret, throws)),
            true => self.frozen_fault(|lw| lw.finish_call(callee, argv, ret, throws)),
            false => self.finish_call(callee, argv, ret, throws),
        };
        let r = self.record_routed_join(routed, r, ret);
        if let Some(join) = view_sort {
            self.goto(join);
            self.switch_to(join);
        }
        if plain && self.needs_drop(ret) {
            self.hand_to_reader(&r, ret);
        }
        for (v, t, was) in handed {
            self.hand_back(&v, t, was);
        }
        for (p, t, m) in drops {
            let mode = std::mem::replace(&mut self.mode, m);
            self.drop_glue(p, t);
            self.mode = mode;
        }
        match parts.filter(|_| !own) {
            Some(to) => self.apart_made(r, whole, to),
            None => r,
        }
    }

    /// Externs use the same mapping as Velt functions: aggregates by pointer (read-only borrow),
    /// aggregate results via a trailing out-pointer; a `never` result marks the extern noreturn.
    /// Types containing boxed values cross in their foreign layout (foreign.rs).
    fn extern_call(&mut self, def: DefId, args: &[hir::Expr]) -> Operand {
        let hir::Def::ExternFn(x) = self.cx.hir.def(def) else {
            ice("not an extern")
        };
        // Only the runtime's declarations: the executor's own `declare c` of one of these symbols
        // (sched_end.velt's probe) calls the runtime.
        if self.cx.executor_extern(def) {
            let (symbol, ret) = (x.symbol.clone(), x.ret);
            return self.sched_extern(&symbol, args, ret);
        }
        if let Some(v) = self.std_builder_call(&x.symbol.clone(), args) {
            return v;
        }
        let foreign = x
            .params
            .iter()
            .chain([&x.ret])
            .any(|&t| self.cx.foreign_differs(t));
        if foreign && !x.is_async {
            return self.foreign_extern_call(x, args);
        }
        let mut params = vec![];
        let mut modes = vec![];
        for &p in &x.params {
            match self.cx.foreign_ty(p) {
                Ty::Unit => modes.push(PassMode::Copy),
                Ty::Agg(_) => {
                    params.push(Ty::Ptr);
                    modes.push(PassMode::Borrow);
                }
                s => {
                    params.push(s);
                    modes.push(PassMode::Copy);
                }
            }
        }
        let ret = match self.cx.ty(x.ret) {
            Ty::Agg(_) => {
                params.push(Ty::Ptr);
                Ty::Unit
            }
            t => t,
        };
        let never = self.cx.is_never(x.ret);
        let id = self.cx.extern_sym(&x.symbol, params, ret, never);
        let mut bufs = vec![];
        let argv = match foreign {
            true => self.foreign_args(&x.params, args, false, &mut bufs),
            false => self.lower_args(args, &modes, Stabilize::No, None, 0),
        };
        let fut = self.finish_call(vir::Callee::Extern(id), argv, x.ret, None);
        self.free_foreign_bufs(bufs);
        let rt = self.sub(x.ret);
        let adopt = x.is_async && {
            let slot = self.cx.promise_slot(rt);
            self.cx.foreign_differs(slot) || self.cx.extern_rejects(rt)
        };
        match adopt {
            // The result slot is foreign or has no error where the type has one: every use of the
            // promise sees it adopted.
            true => self.adopt_foreign_promise(fut, rt),
            false => fut,
        }
    }

    /// Arguments of a direct call per the callee's modes, borrows through counted objects
    /// stabilized as `how` says; a table to a `Borrow` param in `tables` (bit `i`: `args[i]`)
    /// is passed as it is stored (frozen.rs `table_arg`).
    pub(super) fn lower_args(
        &mut self,
        args: &[hir::Expr],
        modes: &[PassMode],
        how: Stabilize,
        callee: Option<DefId>,
        tables: u64,
    ) -> Vec<Operand> {
        if args.len() != modes.len() {
            ice("argument count does not match parameter count");
        }
        let mut argv: Vec<Operand> = vec![];
        let later = self.later_args(args, how);
        let outer = self.start_borrows();
        let mut recv = self.proxy_recv.take();
        let kept = std::mem::take(&mut self.kept_args);
        let changed = std::mem::take(&mut self.changed_args);
        let lent_args = std::mem::take(&mut self.cx.lent_args);
        // Owned arguments evaluated before a later one that may throw: dropped on that path
        // until the call takes them (`pending_owned`).
        let mut pending: Vec<Place> = vec![];
        // Where each argument's operands start, and which went in a register already.
        let (mut starts, mut in_reg) = (vec![], vec![]);
        // Arguments moving a part a later one reads; the deferred ones (#4779, arg_moves.rs).
        let parts = self.part_moves_read_later(args);
        let mut deferred: Vec<(usize, usize)> = vec![];
        let mut never = vec![];
        for (i, ((a, mode), later)) in args.iter().zip(modes).zip(later).enumerate() {
            starts.push(argv.len());
            if self.never_arg(a, &mut never) {
                continue;
            }
            let part = parts[i].filter(|_| *mode == PassMode::Owned);
            match self.part_operand(args, i, part, later, recv.is_some(), &mut pending) {
                PartOp::Here => {}
                PartOp::Shared(v) => {
                    argv.push(v);
                    continue;
                }
                PartOp::Deferred => {
                    deferred.push((i, argv.len()));
                    argv.push(unit());
                    continue;
                }
            }
            self.owner_write = false;
            if *mode == PassMode::BorrowMut {
                // Held inline in an object (caller_stores.rs).
                self.owner_barrier(a);
            }
            let lent = matches!(mode, PassMode::Borrow | PassMode::BorrowMut);
            if self.args_to_caller && lent && transferred(a) {
                let v = self.lent_copy(a);
                argv.push(v);
                continue;
            }
            if i < 64 && kept >> i & 1 == 1 {
                let v = self.keep_mut_arg(a);
                argv.push(v);
                continue;
            }
            if i == 1 {
                if let (Some(r), Some(v)) = (recv.take(), argv.first()) {
                    self.proxy_recv_lowered(r, &v.clone());
                }
            }
            // A table to a param that only reads it: its read-only data (#1334).
            if let Some(v) = self.table_arg(a, *mode, i < 64 && tables >> i & 1 == 1) {
                argv.push(v);
                continue;
            }
            self.framed = self.frames_arg(a, *mode, callee, (i, modes.len()));
            match (self.vty(a.ty), mode) {
                (Ty::Unit, _) => {
                    self.expr(a);
                }
                // A place moved into an argument that the callee only borrows (a local at its
                // last use, converted for the parameter): the caller owns it now, and drops it
                // after the call, as for a function value (`borrow_args`).
                (t, PassMode::Borrow | PassMode::BorrowMut) if self.moved_arg(a) => {
                    let v = self.own_moved_arg(a);
                    argv.push(match t {
                        Ty::Agg(_) => self.operand_addr(v, t),
                        _ => v,
                    });
                }
                (t @ Ty::Agg(_), PassMode::Borrow | PassMode::BorrowMut) => {
                    // A union made for a read-only borrow holds a borrowed payload (#3537).
                    if *mode == PassMode::Borrow && !(i < 64 && changed >> i & 1 == 1) {
                        if let Some(v) = self.lent_variant(a, later) {
                            argv.push(self.operand_addr(v, t));
                            continue;
                        }
                    }
                    let v = match how {
                        Stabilize::Share | Stabilize::Direct(_) => {
                            let reach = self.arg_reach(how, args, modes, i, changed);
                            self.stable_borrow_in(a, &args[i + 1..], true, reach)
                        }
                        Stabilize::No => self.borrowed_arg(a),
                        _ => self.stable_borrow_as(a, &args[i + 1..], false),
                    };
                    // A value the callee modifies stays where it is (it may only be shared). A
                    // frozen one changes for nobody, and is not counted (frozen.rs).
                    let held = match i < 64 && changed >> i & 1 == 1 {
                        true => self.changed_hold(args, i, later),
                        false => Some(later),
                    };
                    let v = match (mode, held) {
                        (PassMode::Borrow, Some(l)) if !self.frozen_root(a) => {
                            self.hold(v, a.ty, l)
                        }
                        _ => v,
                    };
                    argv.push(self.operand_addr(v, t));
                }
                (Ty::Agg(_), PassMode::Copy) if self.arg_reg(callee, a.ty, *mode).is_some() => {
                    // A small struct in a register (abi.rs `reg_param`).
                    let reg = self
                        .arg_reg(callee, a.ty, *mode)
                        .unwrap_or_else(|| ice("reg"));
                    let v = self.copy_arg(a);
                    let ops = self.reg_arg(v, &reg);
                    argv.extend(ops);
                    in_reg.push(i);
                }
                (t @ Ty::Agg(_), PassMode::Copy) if self.fixed_local(a) => {
                    // A value that cannot change during the call: its own address, no copy.
                    let v = self.borrowed_arg(a);
                    argv.push(self.operand_addr(v, t));
                }
                (t @ Ty::Agg(_), PassMode::Owned | PassMode::Copy) => {
                    // A fresh copy the callee now owns (Owned) or only reads (Copy structs).
                    let v = match mode {
                        PassMode::Owned => self.owned_arg(a),
                        _ => self.copy_arg(a),
                    };
                    let tmp = self.copy_to_temp(v, t);
                    if *mode == PassMode::Owned {
                        self.pending_owned(Place::local(tmp), a.ty, later, &mut pending);
                    }
                    argv.push(self.addr(Place::local(tmp)));
                }
                (_, PassMode::Owned) => {
                    let view = self.converted_early(a, &args[i + 1..]);
                    let v = self.view_widened(view, |lw| lw.owned_arg(a));
                    let v = self.hold_owned(v, a.ty, later);
                    argv.push(self.pending_scalar(v, a.ty, later, &mut pending));
                }
                (_, m) => {
                    // A `Copy` parameter's tuple that is a counted object (boxing/tuples.rs) is
                    // lent, as an object is.
                    let lent = *m != PassMode::Copy || self.needs_drop(a.ty);
                    let v = match how {
                        Stabilize::IfView if lent => self.borrow_if_plain(a),
                        _ if lent && how != Stabilize::No => {
                            let share = !matches!(how, Stabilize::Facts | Stabilize::Walks);
                            let reach = self.arg_reach(how, args, modes, i, changed);
                            let v = self.stable_borrow_in(a, &args[i + 1..], share, reach);
                            // A frozen one changes for nobody, and is not counted (frozen.rs);
                            // a number read out of one is still read now, before a later
                            // argument may free its box (a copy counts nothing).
                            let number = super::place::number(self.vty(a.ty));
                            match self.frozen_root(a) && !number {
                                true => v,
                                false => self.hold(v, a.ty, later),
                            }
                        }
                        _ => self.expr_held(a, later),
                    };
                    argv.push(v);
                }
            }
        }
        for (i, k) in deferred {
            argv[k] = self.deferred_arg(&args[i]);
        }
        self.owner_write = false;
        // An argument for a param passed in a register that a path above lowered to a pointer
        // (a frozen or kept argument, one lent to the caller): the value it points to, read
        // when the callee would have read it.
        // Last to first, as one operand may become several.
        let pointed: Vec<(usize, super::reg_args::RegParam, Ty)> = (0..args.len())
            .filter(|i| !in_reg.contains(i) && starts.get(*i).is_some_and(|&k| k < argv.len()))
            .filter_map(|i| {
                let (a, mode) = (&args[i], modes[i]);
                let reg = self.arg_reg(callee, a.ty, mode)?;
                let vt = self.vty(a.ty);
                matches!(vt, Ty::Agg(_)).then_some((i, reg, vt))
            })
            .collect();
        let lent = super::param_attrs::lent_args(lent_args, args, (&argv, &starts));
        let mut reads = vec![];
        for (i, reg, vt) in &pointed {
            // Read in argument order, when the callee would have read them.
            let k = starts[*i];
            let p = self.temp(Ty::Ptr);
            self.assign(Place::local(p), Rvalue::Use(argv[k].clone()));
            let v = Operand::Copy(proj(&Place::local(p), Proj::Deref(*vt)));
            reads.push((k, self.reg_arg(v, reg)));
        }
        for (k, ops) in reads.into_iter().rev() {
            argv.splice(k..k + 1, ops);
        }
        // The call takes them now.
        for p in pending {
            self.take_temp(&p);
        }
        self.own_lent_args(lent);
        if let (Some(r), Some(v)) = (recv, argv.first()) {
            self.proxy_recv_lowered(r, &v.clone());
        }
        self.finish_borrows(outer);
        self.keep_never(never);
        argv
    }

    /// The arguments of a call with the borrow ABI; `spawned` gets those of one that starts a task.
    /// Borrow-ABI arguments: every aggregate by pointer, the caller keeps ownership (a value
    /// moved into the call is dropped by the caller after it). `modes` (when the callee's param
    /// modes are known): Copy aggregates read out of a place are copied first when another
    /// argument (or the receiver: `receiver_mut`) is borrowed mutably, so no pointer argument
    /// aliases a `noalias` one. `transfer` (the call starts a spawned task): each argument is a
    /// copy for the task (transfer.rs).
    pub(super) fn borrow_args(
        &mut self,
        args: &[hir::Expr],
        modes: Option<&[PassMode]>,
        receiver_mut: bool,
        mut spawned: Option<&mut GivenArgs>,
    ) -> (Vec<Operand>, Vec<Ty>) {
        let transfer = spawned.is_some();
        let mut out = (vec![], vec![]);
        let mut tied = false;
        if transfer {
            self.start_given();
        }
        let spread = std::mem::take(&mut self.spread_last);
        let any_mut = receiver_mut || modes.is_some_and(|m| m.contains(&PassMode::BorrowMut));
        let later = self.later_each(args);
        let outer = self.start_borrows();
        let mut never = vec![];
        for (i, (a, later)) in args.iter().zip(later).enumerate() {
            if self.never_arg(a, &mut never) {
                continue;
            }
            let t = self.vty(a.ty);
            let owned = self.temps_owned();
            let mode = modes.and_then(|m| m.get(i).copied());
            // A table (a module constant of number literals, #1334) to a param that only reads it:
            // its read-only data, not a new array (sema rejects every use that could write or
            // keep a table, and an array with `cap == 0` owns no buffer to free).
            let table = match (mode, transfer) {
                (Some(PassMode::Borrow), false) if self.inline_table(a) => {
                    self.table_read(a).map(Operand::Copy)
                }
                _ if self.read_info.args_for_caller => self.made_arg(a),
                _ => self.passed_on(a),
            };
            self.view_widen = self.converted_early(a, &args[i + 1..]);
            let v = if let Some(v) = table {
                v
            } else if self.moved_arg(a) {
                self.own_moved_arg(a)
            } else {
                let sibling = args.len() > 1 && self.sibling_container(args, i);
                let reach = ArgReach::beside(sibling);
                let v = self.stable_borrow_in(a, &args[i + 1..], true, reach);
                match mode {
                    // A value the callee modifies stays where it is; a frozen one changes for
                    // nobody, and is not counted (frozen.rs).
                    Some(PassMode::BorrowMut) if !t.is_scalar() => v,
                    // Through a function value, a `Borrow` param may be one the callee changes
                    // (a closure's, or a named function's demoted by sema): the change must
                    // reach the caller's object.
                    None | Some(PassMode::Borrow) => match self.changed_hold(args, i, later) {
                        None => v,
                        Some(_) if self.frozen_root(a) && !super::place::number(t) => v,
                        Some(l) => self.hold(v, a.ty, l),
                    },
                    _ if self.frozen_root(a) && !super::place::number(t) => v,
                    _ => self.hold(v, a.ty, later),
                }
            };
            self.view_widen = false;
            if let Some(given) = &mut spawned {
                let apart = self.given_apart(&v, a.ty, owned);
                tied |= apart.is_none();
                given.push(((apart.unwrap_or(v), a.ty), i));
                continue;
            }
            // A closure the callee runs may also give the place another value.
            let copies = (mode != Some(PassMode::BorrowMut)).then_some(any_mut);
            self.push_borrow((args, i), v, spread, copies, &mut out);
        }
        let owned = self.temps_owned();
        self.finish_borrows(outer);
        if let Some(given) = spawned {
            // The values as they are, for the entry that is asked (async_fn/ask.rs).
            tied |= self.temps_owned() > owned;
            let vals: Vec<_> = given.iter().map(|(v, _)| v.clone()).collect();
            self.end_given(&vals, &never, tied);
            for ((v, _), i) in given.iter() {
                let mode = modes.and_then(|m| m.get(*i).copied());
                let copies = (mode != Some(PassMode::BorrowMut)).then_some(any_mut);
                self.push_borrow((args, *i), v.clone(), spread, copies, &mut out);
            }
        }
        self.keep_never(never);
        out
    }

    /// Argument `i` of `args`, lowered to `v`, as `borrow_args` passes it, and its parameter's
    /// type; `spread`: the last one's elements are arguments of their own; `copies`: the callee
    /// doesn't modify it, and whether it modifies another.
    pub(super) fn push_borrow(
        &mut self,
        (args, i): (&[hir::Expr], usize),
        v: Operand,
        spread: bool,
        copies: Option<bool>,
        out: &mut (Vec<Operand>, Vec<Ty>),
    ) {
        let a = &args[i];
        let (argv, params) = out;
        if spread && i + 1 == args.len() {
            return self.push_rest_tuple(v, a.ty, argv, params);
        }
        match self.vty(a.ty) {
            Ty::Unit => {}
            t @ Ty::Agg(_) => {
                let copy = copies.is_some_and(|any_mut| {
                    any_mut
                        || self.changes_during_call(a)
                        || args.len() > 1 && self.sibling_container(args, i)
                });
                let v = if copy && super::reg_args::is_copy_read(a) {
                    let tmp = self.copy_to_temp(v, t);
                    Operand::Copy(Place::local(tmp))
                } else {
                    v
                };
                argv.push(self.operand_addr(v, t));
                params.push(Ty::Ptr);
            }
            s => {
                argv.push(v);
                params.push(s);
            }
        }
    }

    /// Emit the call; aggregate/`Result` results go through an out-pointer temp. Owned results
    /// are registered as temporaries; throwing callees are checked (errors.rs).
    pub(super) fn finish_call(
        &mut self,
        callee: vir::Callee,
        mut argv: Vec<Operand>,
        ret: TyId,
        throws: impl Into<Gives>,
    ) -> Operand {
        let Gives { throws, ok } = throws.into();
        let never = self.cx.is_never(ret) && throws.is_none();
        let abi = match callee {
            vir::Callee::Extern(_) => self.cx.extern_ret_abi(ret),
            _ => self.cx.ret_abi(ret, throws),
        };
        if let Some(reg) = abi.reg {
            let d = self.temp(Ty::V128);
            self.call(callee, argv, Some(Place::local(d)), never);
            let v = self.reg_value(d, reg);
            return self.owned_result(Some(v), ret);
        }
        if let Some(out) = abi.out {
            let tmp = self.temp(out);
            argv.push(self.addr(Place::local(tmp)));
            self.tag_neither(tmp, throws);
            self.call(callee, argv, None, never);
            self.tag_written(tmp, throws);
            return match throws {
                Some(e) if ok && !self.cx.is_never(ret) => self.ok_result(tmp, ret, e),
                Some(e) => self.check_result(tmp, ret, e),
                None => self.owned_result(Some(tmp), ret),
            };
        }
        match abi.ret {
            Ty::Unit => {
                self.call(callee, argv, None, never);
                unit()
            }
            s => {
                let d = self.temp(s);
                self.call(callee, argv, Some(Place::local(d)), never);
                self.owned_result(Some(d), ret)
            }
        }
    }

    /// After a call to a throwing function: route an error to the handler, else yield the Ok
    /// payload as an owned temporary.
    pub(super) fn check_result(&mut self, res: vir::Local, ret: TyId, err: TyId) -> Operand {
        let rty = self.cx.intern(TyKind::Result(ret, err));
        let rp = Place::local(res);
        let tag = self.rvalue_temp(
            Ty::U8,
            Rvalue::Use(Operand::Copy(proj(&rp, Proj::Field(0)))),
        );
        let is_err = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(vir::BinOp::Ne, tag, super::cint(0, Ty::U8)),
        );
        let err_bb = self.new_block();
        let ok_bb = self.new_block();
        self.branch(is_err, err_bb, ok_bb);
        self.switch_to(err_bb);
        let ev = self.cx.view(rty, 1);
        let payload = Operand::Copy(proj(&proj(&rp, Proj::Cast(ev)), Proj::Field(1)));
        self.fill_throw_loc();
        self.route_error(payload, err);
        self.switch_to(ok_bb);
        if self.cx.is_never(ret) {
            // A `never` callee returns only its error (`Function::cold`): no Ok follows, and
            // nothing after the call runs on this path.
            self.terminate(vir::Terminator::Unreachable);
            return unit();
        }
        self.ok_result(res, ret, err)
    }

    /// The value of the `Result<ret, err>` in `res`, which has no error.
    pub(super) fn ok_result(&mut self, res: vir::Local, ret: TyId, err: TyId) -> Operand {
        if self.cx.is_unit(ret) {
            return unit();
        }
        let rty = self.cx.intern(TyKind::Result(ret, err));
        let ov = self.cx.view(rty, 0);
        let v = Operand::Copy(proj(
            &proj(&Place::local(res), Proj::Cast(ov)),
            Proj::Field(1),
        ));
        self.own_value(v, ret)
    }
}
