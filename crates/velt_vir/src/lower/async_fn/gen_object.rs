//! Generator objects (generator.rs module docs): the prelude class `Generator<T, E>` whose one
//! field (`state: u64`) is the table pointer, followed by the generator's state. A generator
//! instance `def<targs>` has
//! - a static table `[resume, close, free]` (`f$poll`, `f$drop`, [`Work::GenFree`]), and for an
//!   async generator (class `AsyncGenerator<T, E>`) `close-start` ([`Work::AsyncCloseStart`]);
//! - [`Work::GenNew`]: its constructor with the ordinary calling convention, returning the
//!   object (one allocation, counted when `Generator<T, E>` is);
//! - [`Work::Fn`]: what a call returns — the object, or an interface value of it when the
//!   generator is declared to return `Iterator<T, E>` / `Iterable<T, E>`;
//! - [`Work::GenFree`] `(obj)`: frees the object's block (its state was closed by the class's
//!   `[Symbol.dispose]`, which the object's drop runs first).

use velt_sema::hir::{self, DefId, PassMode, TyId, TyKind};

use super::generator::GenRef;
use super::AsyncInfo;
use crate::lower::glue::VtableKey;
use crate::lower::operand::proj;
use crate::lower::record::{self, Say as _};
use crate::lower::{ice, Cx, FnLower, Work};
use crate::vir::BinOp;
use crate::vir::{
    self, AggId, Const, Function, Local, Operand, Place, Proj, Rvalue, StaticData, StaticId,
    Terminator, Ty,
};

/// Qualified names of the prelude's generator classes (std/prelude/iter.velt).
const PRELUDE_GENERATOR: &str = velt_common::std_item!(prelude_iter, "Generator");
const PRELUDE_ASYNC_GENERATOR: &str =
    velt_common::std_item!(prelude_async_generator, "AsyncGenerator");

impl Cx<'_> {
    /// Is `t` the prelude's `Generator<T, E>` or `AsyncGenerator<T, E>` class?
    pub(in crate::lower) fn is_generator_obj(&self, t: TyId) -> bool {
        self.generator_obj_kind(t).is_some()
    }

    /// For a generator class type: whether it is the async one.
    pub(in crate::lower) fn generator_obj_kind(&self, t: TyId) -> Option<bool> {
        let TyKind::Adt(d, _) = self.raw_kind(t) else {
            return None;
        };
        match self.hir.def(*d) {
            hir::Def::Adt(a) if a.name == PRELUDE_GENERATOR => Some(false),
            hir::Def::Adt(a) if a.name == PRELUDE_ASYNC_GENERATOR => Some(true),
            _ => None,
        }
    }

    /// `Generator<T, E>` (or `AsyncGenerator<T, E>`: the class type) of generator instance
    /// `def<targs>`.
    pub(in crate::lower) fn gen_class_ty(&mut self, def: DefId, targs: &[TyId]) -> TyId {
        let f = self.fn_def(def);
        let (t, e) = self.gen_args(f, targs);
        let name = match f.is_async {
            true => PRELUDE_ASYNC_GENERATOR,
            false => PRELUDE_GENERATOR,
        };
        let d =
            (self.class_named(name)).unwrap_or_else(|| ice("the prelude has no generator class"));
        let args = match f.is_async {
            true => vec![t, e],
            false => vec![t, e, self.gen_next_arg(f, targs)],
        };
        self.intern(TyKind::Adt(d, args))
    }

    /// The object layout of instance `def<targs>`: the class's fields (the table pointer first),
    /// then the state at [`gen_state_off`](Self::gen_state_off).
    fn gen_box(&mut self, def: DefId, targs: &[TyId], info: &AsyncInfo) -> AggId {
        let gty = self.gen_class_ty(def, targs);
        let oa = self.obj_agg(gty);
        let mut fields = self.aggs[oa.0 as usize].fields.clone();
        fields[0].0 = Ty::Ptr; // the class's `state: u64` word holds the table pointer
        let off = self.gen_state_off(gty);
        // A state aligned beyond 8 is placed by the object's block instead ([`gen_lead`]).
        let (size, _) = self.size_align(Ty::Agg(info.state));
        fields.push((Ty::Agg(info.state), off as u32));
        let name = &self.fn_def(def).name;
        let size = (off as u64 + u64::from(size)).next_multiple_of(8);
        let fields = (fields.into_iter())
            .map(|(t, at)| (t, u64::from(at)))
            .collect();
        let l = self.checked_layout(format!("{name} generator"), size, 8, fields);
        self.push_agg(l)
    }

    /// For instance `def<targs>` whose state is aligned beyond the object's 8 bytes (an
    /// `@align(32)` struct held across a `yield`): how far into its heap block the object starts
    /// (for a `counted` object, the header holding its count word), and the block's alignment,
    /// so that the state at [`gen_state_off`](Self::gen_state_off) is aligned. The offset is the
    /// class's, the same for every instance, so the object moves rather than the state. `None`
    /// for an 8-aligned state: the object is allocated as any other.
    pub(in crate::lower) fn gen_lead(
        &mut self,
        def: DefId,
        targs: &[TyId],
        info: &AsyncInfo,
    ) -> Option<(i128, i128)> {
        let (_, align) = self.size_align(Ty::Agg(info.state));
        let align = i128::from(align);
        if align <= 8 {
            return None;
        }
        let gty = self.gen_class_ty(def, targs);
        let off = self.gen_state_off(gty);
        let lead = match self.counted(gty) {
            // At least the count word before the object.
            true => round_up(off + 8, align) - off,
            false => round_up(off, align) - off,
        };
        Some((lead, align))
    }

    /// Byte offset of the state in an object of generator class `gty`: after the class's
    /// fields (the table pointer; an async generator's call queue, std/prelude/iter.velt).
    pub(in crate::lower) fn gen_state_off(&mut self, gty: TyId) -> i128 {
        let oa = self.obj_agg(gty);
        i128::from(self.aggs[oa.0 as usize].size.next_multiple_of(8))
    }

    /// The table of instance `def<targs>` (built once per lowering pass).
    pub(in crate::lower) fn gen_table(
        &mut self,
        def: DefId,
        targs: &[TyId],
        info: &AsyncInfo,
    ) -> StaticId {
        record::named("generator", || (def, targs).say());
        if let Some(&s) = self.lay.gen_tables.get(&(def, targs.to_vec())) {
            return s;
        }
        let _apart = record::apart();
        let close = self.func(Work::AsyncDrop(def, targs.to_vec()));
        let free = self.func(Work::GenFree(def, targs.to_vec()));
        let mut relocs = vec![
            (0, Const::Func(info.poll)),
            (super::generator::TABLE_CLOSE as u32, Const::Func(close)),
            (16, Const::Func(free)),
        ];
        if self.fn_def(def).is_async {
            let start = self.func(Work::AsyncCloseStart(def, targs.to_vec()));
            relocs.push((24, Const::Func(start)));
        } else {
            let ret = self.func(Work::GenReturn(def, targs.to_vec()));
            relocs.push((super::generator::TABLE_RETURN as u32, Const::Func(ret)));
            if self.throws_in() {
                let throw = self.func(Work::GenThrow(def, targs.to_vec()));
                relocs.push((super::gen_send::TABLE_THROW as u32, Const::Func(throw)));
            }
        }
        if self.gen_traced() {
            let trace = self.func(Work::GenTrace(def, targs.to_vec()));
            relocs.push((super::TABLE_TRACE as u32, Const::Func(trace)));
        }
        let (_, e) = self.gen_args(self.fn_def(def), targs);
        if self.error_ty(Some(e)).is_some() && self.hir.any_generator_casts() {
            let error = self.func(Work::GenError(def, targs.to_vec()));
            relocs.push((super::gen_error::TABLE_ERROR as u32, Const::Func(error)));
        }
        let len = relocs.iter().map(|r| r.0 as usize + 8).max().unwrap_or(0);
        let bytes = vec![0; len];
        self.statics.push(StaticData {
            bytes,
            align: 8,
            relocs,
            mutable: None,
            ..Default::default()
        });
        let id = StaticId(self.statics.len() as u32 - 1);
        self.lay.gen_tables.insert((def, targs.to_vec()), id);
        id
    }
}

impl<'c, 'h> FnLower<'c, 'h> {
    /// [`Work::GenNew`] (module docs).
    pub(in crate::lower) fn build_gen_new(
        cx: &'c mut Cx<'h>,
        def: DefId,
        targs: &[TyId],
    ) -> Function {
        let (mut lw, params, info, s, _) = Self::ctor_state(cx, def, targs, false);
        let obj = lw.gen_object(def, targs, &info, s);
        lw.terminate(Terminator::Return(obj));
        let sym = format!(
            "{}$new",
            lw.cx.instance_symbol(&lw.cx.fn_def(def).name, targs)
        );
        lw.finish(sym, params, Ty::Ptr)
    }

    /// [`Work::Fn`] of a generator (module docs).
    pub(in crate::lower) fn build_gen_fn(
        cx: &'c mut Cx<'h>,
        def: DefId,
        targs: &[TyId],
    ) -> Function {
        let f = cx.fn_def(def);
        let ret = cx.subst(f.ret, targs);
        let dyn_ret = matches!(cx.kind(ret), TyKind::Dyn(..));
        let (mut lw, mut params, info, s, out) = Self::ctor_state(cx, def, targs, dyn_ret);
        let obj = lw.gen_object(def, targs, &info, s);
        let sym = lw.cx.instance_symbol(&f.name, targs);
        let Some(out) = out else {
            lw.terminate(Terminator::Return(obj));
            return lw.finish(sym, params, Ty::Ptr);
        };
        let TyKind::Dyn(iface, iargs) = lw.cx.kind(ret) else {
            ice("generator interface result")
        };
        let gty = lw.cx.gen_class_ty(def, targs);
        let index = lw.cx.find_impl(iface, &iargs, gty);
        let vtable = lw.vtable_addr(VtableKey::Impl(index, gty));
        let Ty::Agg(a) = lw.cx.ty(ret) else {
            ice("interface value is not an aggregate")
        };
        let dst = proj(&Place::local(out), Proj::Deref(Ty::Agg(a)));
        lw.assign(dst, Rvalue::Aggregate(a, vec![obj, vtable]));
        lw.terminate(Terminator::Return(crate::lower::unit()));
        params.push(Ty::Ptr);
        lw.finish(sym, params, Ty::Unit)
    }

    /// A new generator object holding the initial state in local `s`.
    fn gen_object(&mut self, def: DefId, targs: &[TyId], info: &AsyncInfo, s: Local) -> Operand {
        let bx = self.cx.gen_box(def, targs, info);
        let gty = self.cx.gen_class_ty(def, targs);
        self.cx.note_gen_frame(gty, def, targs);
        self.note_generator(def, false);
        let size = self.cx.aggs[bx.0 as usize].size;
        let obj = match (self.cx.gen_lead(def, targs, info), self.cx.counted(gty)) {
            (None, true) => self.counted_alloc(Ty::Agg(bx)),
            (None, false) => self.alloc(Ty::Agg(bx)),
            (Some((header, align)), true) => self.counted_alloc_with(size, header, align),
            (Some((lead, align)), false) => {
                let block = self.temp(Ty::Ptr);
                let args = vec![
                    crate::lower::cint(i128::from(size) + lead, Ty::U64),
                    crate::lower::cint(align, Ty::U64),
                ];
                self.call_rt(crate::lower::rt::Rt::Alloc, args, Some(Place::local(block)));
                let at = Rvalue::Binary(
                    BinOp::PtrAdd,
                    Operand::Copy(Place::local(block)),
                    crate::lower::cint(lead, Ty::I64),
                );
                self.rvalue_temp(Ty::Ptr, at)
            }
        };
        let obj = self.copy_to_temp(obj, Ty::Ptr);
        let base = proj(&Place::local(obj), Proj::Deref(Ty::Agg(bx)));
        let table = self.cx.gen_table(def, targs, info);
        self.assign(
            proj(&base, Proj::Field(0)),
            Rvalue::Use(Operand::Const(Const::Static(table), Ty::Ptr)),
        );
        // The class's other fields (an async generator's call queue) start at zero.
        let fields = self.cx.aggs[bx.0 as usize].fields.clone();
        let last = fields.len() - 1;
        for (i, &(t, _)) in fields.iter().enumerate().take(last).skip(1) {
            if t.scalar_size().is_none() {
                ice("a generator class field is not a scalar");
            }
            self.assign(
                proj(&base, Proj::Field(i as u32)),
                Rvalue::Use(crate::lower::cint(0, t)),
            );
        }
        self.assign(
            proj(&base, Proj::Field(last as u32)),
            Rvalue::Use(Operand::Copy(Place::local(s))),
        );
        Operand::Copy(Place::local(obj))
    }

    /// [`Work::GenFree`] (module docs).
    pub(in crate::lower) fn build_gen_free(
        cx: &'c mut Cx<'h>,
        def: DefId,
        targs: &[TyId],
    ) -> Function {
        let info = cx
            .async_info(def, targs)
            .unwrap_or_else(|| ice("generator state layout unavailable"));
        let name = cx.fn_def(def).name.clone();
        let bx = cx.gen_box(def, targs, &info);
        let gty = cx.gen_class_ty(def, targs);
        let mut lw = FnLower::bare(cx, targs.to_vec());
        let obj = lw.new_local(Ty::Ptr, Some("obj".into()));
        let o = Operand::Copy(Place::local(obj));
        let size = lw.cx.aggs[bx.0 as usize].size;
        match (lw.cx.gen_lead(def, targs, &info), lw.cx.counted(gty)) {
            (None, true) => lw.counted_free(o, Ty::Agg(bx)),
            (None, false) => lw.free(o, Ty::Agg(bx)),
            (Some((header, align)), true) => lw.counted_free_with(o, size, header, align),
            (Some((lead, align)), false) => {
                let at = Rvalue::Binary(BinOp::PtrAdd, o, crate::lower::cint(-lead, Ty::I64));
                let block = lw.rvalue_temp(Ty::Ptr, at);
                let args = vec![
                    block,
                    crate::lower::cint(i128::from(size) + lead, Ty::U64),
                    crate::lower::cint(align, Ty::U64),
                ];
                lw.call_rt(crate::lower::rt::Rt::Free, args, None);
            }
        }
        lw.terminate(Terminator::Return(crate::lower::unit()));
        let sym = format!("{}$free", lw.cx.instance_symbol(&name, targs));
        lw.finish(sym, vec![Ty::Ptr], Ty::Unit)
    }

    /// Free generator object `ptr` (its state already closed): through its table, which knows
    /// the instance's size.
    pub(in crate::lower) fn gen_object_free(&mut self, ptr: Operand) {
        let f = self.gen_table_entry(ptr.clone(), super::generator::TABLE_FREE);
        self.call_entry(f, vec![ptr], vec![Ty::Ptr], Ty::Unit);
    }

    /// `gen_return`'s call of the return function of `gr`, told `how`.
    pub(super) fn gen_leave(&mut self, gr: &GenRef, how: Operand) -> Operand {
        let state = self.gen_state(gr);
        match gr {
            GenRef::Inline { gen, .. } => {
                let f = self.cx.func(Work::GenReturn(gen.def, gen.targs.clone()));
                let r = self.temp(Ty::U32);
                let callee = vir::Callee::Func(f);
                self.call(callee, vec![state, how], Some(Place::local(r)), false);
                Operand::Copy(Place::local(r))
            }
            GenRef::Boxed { obj, .. } => {
                let f = self.gen_table_entry(obj.clone(), super::generator::TABLE_RETURN);
                self.call_entry(f, vec![state, how], vec![Ty::Ptr; 2], Ty::U32)
            }
        }
    }

    /// A call of generator `def<targs>(args)` creating its object (not the declared interface
    /// value): [`Work::GenNew`].
    pub(in crate::lower) fn gen_new_call(
        &mut self,
        def: DefId,
        targs: Vec<TyId>,
        args: &[hir::Expr],
    ) -> Operand {
        let f = self.cx.fn_def(def);
        let modes: Vec<PassMode> = f.params.iter().map(|p| p.mode).collect();
        self.note_unknown(def, args, (0, f.ret));
        let fid = self.cx.func(Work::GenNew(def, targs.clone()));
        let argv = self.lower_args(
            args,
            &modes,
            crate::lower::call::Stabilize::Share,
            Some(def),
            0,
        );
        let gty = self.cx.gen_class_ty(def, &targs);
        self.finish_call(vir::Callee::Func(fid), argv, gty, None)
    }
}

/// `x` rounded up to a multiple of `align`, a power of two.
fn round_up(x: i128, align: i128) -> i128 {
    (x + align - 1) & !(align - 1)
}
