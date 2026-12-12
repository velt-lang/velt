//! Calls to user functions and `declare function` externs: argument passing per `PassMode`,
//! aggregate results through a caller-provided out-pointer, and `Result` checks after calls to
//! throwing functions (convention in lib.rs). Calls through function values, vtables and
//! interface values use the borrow ABI (callee.rs).

use velt_sema::hir::{self, DefId, PassMode, TyId, TyKind};

use super::arg_moves::PartArg;
use super::foreign::ForeignBuf;
use super::operand::proj;
use super::stabilize::ArgReach;
use super::view_unswitch_plain::FLOAT_INDEX;
use super::{ice, unit, FnLower, LkMode, Work};
use crate::vir::{self, Operand, Place, Proj, Rvalue, Ty};

impl FnLower<'_, '_> {
    pub(super) fn call_expr(
        &mut self,
        callee: &hir::Callee,
        args: &[hir::Expr],
        ty: TyId,
    ) -> Operand {
        let transfer = std::mem::take(&mut self.transfer_call);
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
                    // A frozen write's error or `ToString`'s, outside typed throw sets
                    // (frozen_mark.rs).
                    if self.fault_call(&f.name) {
                        let def = *def;
                        return self.frozen_fault(|lw| lw.call_def(def, targs, vec![], args));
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
            hir::Callee::Indirect(f) => self.call_indirect(f, args, ty, transfer),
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
                if let Some(slot) = self.dyn_slot_for(*iface, *slot, recv_ty) {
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
                let iargs: Vec<TyId> = iface_args.iter().map(|&t| self.sub(t)).collect();
                let (def, mut targs) = self.resolve_param_method(*iface, &iargs, *slot, recv_ty);
                // A generic method's own type args follow its owner's.
                targs.extend(method_type_args.iter().map(|&t| self.sub(t)));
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
        let (ret, throws) = self.cx.call_sig(f);
        // Frozen counted arguments and counted tables go to an instance that never counts them.
        let tables = self.table_mask(f, &modes, args, pre.len());
        let frozen = self.frozen_mask(&modes, args, pre.len()) | tables;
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
            (0, None) => Work::Fn(def, targs.clone()),
            (mask, at) => {
                let fns = self.known_fns_of(&modes, args, pre.len());
                Work::Frozen(def, targs.clone(), mask, at, fns)
            }
        };
        // A method of what a `read` callback captured (the caller's `push`, `set`, `add`), or a
        // function changing it, runs by the counts outside read mode, freeing after the reads
        // (`LkMode::Deferred`): what it is given to keep is counted the same way, or a copy of
        // what may be the store's (caller_stores.rs `keep_for_caller`), and its result is handed
        // to the reader (`hand_to_reader`). A result read mode could not take over (an object
        // outside the lock set holding lock-set objects, as an iterator) leaves the call in
        // read mode.
        let changes_captured = pre.is_empty()
            && args.iter().zip(&modes).enumerate().any(|(i, (a, m))| {
                (i == 0 && f.self_ty.is_some() || *m == PassMode::BorrowMut)
                    && self.captured_root(a)
            });
        let rty = self.cx.subst(ret, &targs);
        let plain = changes_captured && self.hand_result_ok(rty, args, &modes);
        let mode = match plain {
            true => LkMode::Deferred,
            false => self.mode,
        };
        let fid = self.cx.func_direct(work, mode);
        // Not `super.m()`: JavaScript calls the base method without reading it from `this`.
        let sup = std::mem::take(&mut self.super_call);
        if f.self_ty.is_some() && !args.is_empty() && pre.is_empty() && !sup {
            let rty = self.sub(args[0].ty);
            if self.cx.is_class(rty) && self.cx.proxiable(rty) {
                self.proxy_recv = Some((def, targs.clone()));
            }
        }
        let mut argv = pre;
        // A quiet callee (quiet.rs) cannot reach what a borrow goes through: no shares. Nor can
        // one quiet for borrows, except that it may move the buffer of an array it pushes onto:
        // an argument in an array's buffer is shared then.
        let quiet = self.cx.quiet(def);
        let how = match quiet
            || self.cx.quiet_for_borrows(def) && !args.iter().any(|a| self.in_array_buffer(a))
        {
            true => Stabilize::Facts,
            false => Stabilize::Direct(self.cx.callee_id(def, &targs)),
        };
        // An index's conversion (`xs[i]` with a number `i`) reads only the number it is given.
        if quiet || f.name == FLOAT_INDEX {
            self.note_quiet_call(fid, def, by_arg);
        }
        let outer = std::mem::replace(&mut self.frozen_args, frozen != 0);
        let to_caller = std::mem::replace(&mut self.args_to_caller, plain);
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
        argv.extend(self.lower_args(args, &modes, how, Some(def), tables >> argv.len()));
        self.changed_args = changed;
        argv.extend(loc_arg);
        let handed = std::mem::replace(&mut self.kept_handed, handed);
        let drops = std::mem::replace(&mut self.kept_drops, drops);
        self.kept_args = kept;
        self.args_to_caller = to_caller;
        self.frozen_args = outer;
        let ret = self.cx.subst(ret, &targs);
        let throws = throws.map(|e| self.cx.subst(e, &targs));
        let throws = self.cx.error_ty(throws);
        let view_sort = self.view_sort_branch(def, &targs, &argv);
        let r = self.finish_call(vir::Callee::Func(fid), argv, ret, throws);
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
        r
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
        if super::sched::EXTERNS.contains(&x.symbol.as_str()) && x.c.is_none() && self.std_sched() {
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
            self.cx.foreign_differs(slot)
        };
        match adopt {
            // The result slot is foreign: every use of the promise sees it adopted.
            true => self.adopt_foreign_promise(fut, rt),
            false => fut,
        }
    }

    /// A synchronous extern whose signature mentions boxed values: arguments as foreign views,
    /// the result converted from the foreign layout.
    fn foreign_extern_call(&mut self, x: &hir::ExternFnDef, args: &[hir::Expr]) -> Operand {
        let mut params: Vec<Ty> = x
            .params
            .iter()
            .filter_map(|&p| match self.cx.foreign_ty(p) {
                Ty::Unit => None,
                Ty::Agg(_) => Some(Ty::Ptr),
                s => Some(s),
            })
            .collect();
        let mut bufs = vec![];
        let mut argv = self.foreign_args(&x.params, args, true, &mut bufs);
        let fret = self.cx.foreign_ty(x.ret);
        let ret = match fret {
            Ty::Agg(_) => Ty::Unit,
            t => t,
        };
        let out = (fret != Ty::Unit).then(|| self.temp(fret));
        if let (Some(o), Ty::Agg(_)) = (out, fret) {
            params.push(Ty::Ptr);
            argv.push(self.addr(Place::local(o)));
        }
        let never = self.cx.is_never(x.ret);
        let id = self.cx.extern_sym(&x.symbol, params, ret, never);
        let dest = out.filter(|_| ret != Ty::Unit).map(Place::local);
        self.call(vir::Callee::Extern(id), argv, dest, never);
        self.free_foreign_bufs(bufs);
        let Some(o) = out else { return unit() };
        let rt = self.sub(x.ret);
        let vt = self.cx.ty(rt);
        let native = self.temp(vt);
        self.adopt_foreign(&Place::local(o), rt, &Place::local(native));
        self.owned_result(Some(native), rt)
    }

    /// Arguments of an extern as foreign views (borrowed: the caller keeps ownership); the
    /// buffers of array views go to `bufs`, to free once the extern returned.
    ///
    /// `in_place` (a synchronous extern): an array whose elements need no converting is passed
    /// as its own header (the box's, when its type is boxed), not a copy, so an extern that
    /// writes it (an out parameter; a C function's buffer) changes the array itself (#1831). A
    /// view (array_view.rs) passes its mirror, written back to the original after the call. It
    /// also keeps the inlined SIMD helpers from reading a copy (which LLVM would redo after every
    /// element store, tbaa.rs in velt_codegen_llvm).
    fn foreign_args(
        &mut self,
        params: &[TyId],
        args: &[hir::Expr],
        in_place: bool,
        bufs: &mut Vec<ForeignBuf>,
    ) -> Vec<Operand> {
        let mut argv = vec![];
        for (&p, a) in params.iter().zip(args) {
            let v = self.expr(a);
            match self.cx.foreign_ty(p) {
                Ty::Unit => {}
                Ty::Agg(_) => {
                    let vt = self.cx.ty(p);
                    let place = self.operand_place(v, vt);
                    let view = match self.cx.kind(p) {
                        TyKind::Array(e) if in_place && !self.cx.foreign_differs(e) => {
                            if self.cx.array_view(p) {
                                bufs.push(ForeignBuf::flush(Operand::Copy(place.clone()), p));
                            }
                            self.content(&place, p)
                        }
                        _ => self.foreign_view(&place, p, bufs),
                    };
                    argv.push(self.addr(view));
                }
                _ => argv.push(v),
            }
        }
        argv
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
        let later = self.later_each(args);
        let outer = self.start_borrows();
        let mut recv = self.proxy_recv.take();
        let kept = std::mem::take(&mut self.kept_args);
        let changed = std::mem::take(&mut self.changed_args);
        // Owned arguments evaluated before a later one that may throw: dropped on that path
        // until the call takes them (`pending_owned`).
        let mut pending: Vec<Place> = vec![];
        // Where each argument's operands start, and which went in a register already.
        let (mut starts, mut in_reg) = (vec![], vec![]);
        // Owned arguments moving a part of a local a later one reads (#4779, arg_moves.rs), and
        // those lowered after the others, by their operand's index.
        let parts = self.part_moves_read_later(args);
        let mut deferred: Vec<(usize, usize)> = vec![];
        for (i, ((a, mode), later)) in args.iter().zip(modes).zip(later).enumerate() {
            starts.push(argv.len());
            if let (PassMode::Owned, Some(l)) = (mode, parts[i]) {
                match self.part_arg(args, i, l, later, recv.is_some()) {
                    PartArg::Shared => {
                        let v = self.consume_shared(a);
                        argv.push(self.owned_part_operand(v, a.ty, later, &mut pending));
                        continue;
                    }
                    PartArg::Deferred => {
                        deferred.push((i, argv.len()));
                        argv.push(unit());
                        continue;
                    }
                    PartArg::Here => {}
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
                        Stabilize::Facts => self.stable_borrow_as(a, &args[i + 1..], false),
                        Stabilize::No => self.borrowed_arg(a),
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
                    let v = self.consume_read(a);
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
                        _ => self.consume_read(a),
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
                    let v = match m {
                        PassMode::Borrow | PassMode::BorrowMut if how != Stabilize::No => {
                            let share = how != Stabilize::Facts;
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
        if let (Some(r), Some(v)) = (recv, argv.first()) {
            self.proxy_recv_lowered(r, &v.clone());
        }
        self.finish_borrows(outer);
        argv
    }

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
        transfer: bool,
    ) -> (Vec<Operand>, Vec<Ty>) {
        let (mut argv, mut params) = (vec![], vec![]);
        let any_mut = receiver_mut || modes.is_some_and(|m| m.contains(&PassMode::BorrowMut));
        let later = self.later_each(args);
        let outer = self.start_borrows();
        for (i, (a, later)) in args.iter().zip(later).enumerate() {
            let t = self.vty(a.ty);
            let mode = modes.and_then(|m| m.get(i).copied());
            // A table (a module constant of number literals, #1334) to a param that only reads it:
            // its read-only data, not a new array (sema rejects every use that could write or
            // keep a table, and an array with `cap == 0` owns no buffer to free).
            let table = match (mode, transfer) {
                (Some(PassMode::Borrow), false) if self.inline_table(a) => self.table_read(a),
                _ => None,
            };
            self.view_widen = self.converted_early(a, &args[i + 1..]);
            let v = if let Some(p) = table {
                Operand::Copy(p)
            } else if self.moved_arg(a) {
                self.own_moved_arg(a)
            } else {
                // A spawned call's borrows are settled right away, before the later arguments.
                let rest = if transfer { &[][..] } else { &args[i + 1..] };
                let sibling = args.len() > 1 && self.sibling_container(args, i);
                let reach = ArgReach {
                    sibling,
                    ..ArgReach::default()
                };
                let v = self.stable_borrow_in(a, rest, true, reach);
                if transfer {
                    // The copy for the task reads the argument now.
                    self.finish_borrows(Vec::new());
                }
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
            let v = match transfer {
                true => self.transfer_copy(v, a.ty),
                false => v,
            };
            match t {
                Ty::Unit => {}
                Ty::Agg(_) => {
                    // A closure the callee runs may also give the place another value.
                    let copy = any_mut
                        || self.changes_during_call(a)
                        || args.len() > 1 && self.sibling_container(args, i);
                    let v = if copy
                        && mode != Some(PassMode::BorrowMut)
                        && super::reg_args::is_copy_read(a)
                    {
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
        self.finish_borrows(outer);
        (argv, params)
    }

    /// Emit the call; aggregate/`Result` results go through an out-pointer temp. Owned results
    /// are registered as temporaries; throwing callees are checked (errors.rs).
    pub(super) fn finish_call(
        &mut self,
        callee: vir::Callee,
        mut argv: Vec<Operand>,
        ret: TyId,
        throws: Option<TyId>,
    ) -> Operand {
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
            self.call(callee, argv, None, never);
            return match throws {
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
        if self.cx.is_unit(ret) {
            return unit();
        }
        let ov = self.cx.view(rty, 0);
        let v = Operand::Copy(proj(&proj(&rp, Proj::Cast(ov)), Proj::Field(1)));
        self.own_value(v, ret)
    }
}

/// How a direct call's borrowed arguments are kept alive (stabilize.rs).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Stabilize {
    /// A function value or a method chosen at run time, which may run any user code: borrows
    /// through counted objects are shared or retained.
    Share,
    /// A direct call of a function: `Share`, with what the function can write known
    /// (replaceable.rs).
    Direct(super::replaceable::CalleeId),
    /// A quiet callee (quiet.rs): the same facts recorded, no shares.
    Facts,
    /// A runtime extern: plain borrows.
    No,
}

/// Is `e` a copy sema made (`Intrinsic::Transfer`)?
pub(super) fn transferred(e: &hir::Expr) -> bool {
    matches!(
        &e.kind,
        hir::ExprKind::Call {
            callee: hir::Callee::Intrinsic(hir::Intrinsic::Transfer),
            ..
        }
    )
}

impl FnLower<'_, '_> {
    /// A copy sema made of what a `read` callback lends a call changing the caller's
    /// containers (`holder.fill(x.items.slice())`, caller_stores.rs): the call may keep it,
    /// counted by the counts outside read mode, so the call's own reference goes by those counts
    /// after it too. Read mode's would leave it counted: the reader no longer made it.
    fn lent_copy(&mut self, a: &hir::Expr) -> Operand {
        let ty = self.sub(a.ty);
        let vt = self.cx.ty(ty);
        let v = self.consume(a);
        let p = match &v {
            Operand::Copy(p) if self.take_temp(&p.clone()) => p.clone(),
            _ => Place::local(self.copy_to_temp(v, vt)),
        };
        self.kept_drops.push((p.clone(), ty, LkMode::Deferred));
        match vt {
            Ty::Agg(_) => self.addr(p),
            _ => Operand::Copy(p),
        }
    }
}
