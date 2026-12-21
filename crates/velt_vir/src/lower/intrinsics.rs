//! Compiler intrinsics (`hir::Intrinsic`) mapped to inline code, glue or calls of std's hooks.

use velt_sema::hir::{self, Intrinsic, TyId};

use super::async_fn::BoxHold;
use super::operand::proj;
use super::rt::Rt;
use super::template::Fmt;
use super::{ice, unit, FnLower};
use crate::vir::{Operand, Place, Proj, Rvalue, Ty, STR_AGG};

const STR: Ty = Ty::Agg(STR_AGG);

impl FnLower<'_, '_> {
    pub(super) fn intrinsic(&mut self, i: Intrinsic, args: &[hir::Expr], ty: TyId) -> Operand {
        use Intrinsic as I;
        // A spread's source: its length, after the `undefined` box's stop (undefined_array.rs).
        if let (I::SpreadLen, [a, text @ ..]) = (i, args) {
            self.check_undefined_spread(a, text.first());
            // Of type `void`: the stop alone (`Array.from`'s source, sema consume.rs).
            if self.cx.is_unit(ty) {
                return super::unit();
            }
            return self.intrinsic(I::ArrayLen, &args[..1], ty);
        }
        // Whether an array is the `undefined` box (undefined_array.rs).
        if let (I::MayBeUndefined, [a]) = (i, args) {
            return self.maybe_undefined(a);
        }
        // A method of a field a constructor may leave unset (`x.a.push(1)`, unset_reads.rs).
        if let Some(a) = args.first() {
            self.note_intrinsic_use(i, a);
        }
        match (i, args) {
            (I::Yield, [a, rest @ ..]) => self.yield_value(a, rest.first(), ty),
            (I::GeneratorResume, [g]) => self.gen_resume(g),
            (
                I::AtomicLoad
                | I::AtomicStore
                | I::AtomicRmw
                | I::AtomicCas
                | I::AtomicCasWeak
                | I::AtomicFence
                | I::AtomicSpinHint
                | I::AddressAtomicLoad
                | I::AddressAtomicStore
                | I::AddressAtomicRmw
                | I::AddressAtomicCas
                | I::AddressAtomicCasWeak,
                _,
            ) => self.atomic_intrinsic(i, args, ty),
            (I::AtomicAddress, [a]) => self.atomic_address(a, ty),
            (I::AddressStore, [a, v]) => self.address_store(a, v),
            (I::AddressCopy, [d, s, n]) => self.address_copy(d, s, n),
            (I::AddressArray, [a, n]) => {
                // `{ data: address, len, cap: 0 }`: a buffer the array does not own, as a
                // constant table's (lower/array). Empty, its address has bit 0 cleared: an odd
                // one with length and capacity 0 would read as a view's tagged object
                // (array_view.rs `view_test`); nothing reads an empty array's bytes.
                let addr = self.expr(a);
                let addr = self.rvalue_temp(Ty::U64, Rvalue::Cast(addr, Ty::U64));
                let (len, lt) = (self.expr(n), self.vty(n.ty));
                let len = self.cast_to(len, lt, Ty::U64);
                let zero = super::cint(0, Ty::U64);
                let empty = self.rvalue_temp(
                    Ty::Bool,
                    Rvalue::Binary(crate::vir::BinOp::Eq, len.clone(), zero),
                );
                let low = self.rvalue_temp(Ty::U64, Rvalue::Cast(empty, Ty::U64));
                let keep = self.rvalue_temp(
                    Ty::U64,
                    Rvalue::Binary(crate::vir::BinOp::BitXor, low, super::cint(-1, Ty::U64)),
                );
                let addr = self.rvalue_temp(
                    Ty::U64,
                    Rvalue::Binary(crate::vir::BinOp::BitAnd, addr, keep),
                );
                let data = self.rvalue_temp(Ty::Ptr, Rvalue::Cast(addr, Ty::Ptr));
                let ty = self.sub(ty);
                self.array_value(ty, data, len, super::cint(0, Ty::U64))
            }
            (I::AddressArrayOwned, [a, n, o]) => {
                // `{ data: address, len, cap: owner | OWNER }`: a buffer the array does not own,
                // whose owner's function is called when the array is dropped (lower/array).
                self.cx.note_array_owner();
                let addr = self.expr(a);
                let data = self.rvalue_temp(Ty::Ptr, Rvalue::Cast(addr, Ty::Ptr));
                let (len, lt) = (self.expr(n), self.vty(n.ty));
                let len = self.cast_to(len, lt, Ty::U64);
                let (owner, ot) = (self.expr(o), self.vty(o.ty));
                let owner = self.cast_to(owner, ot, Ty::U64);
                let tag = super::cint(super::array::OWNER as i128, Ty::U64);
                let cap = self.rvalue_temp(
                    Ty::U64,
                    Rvalue::Binary(crate::vir::BinOp::BitOr, owner, tag),
                );
                let ty = self.sub(ty);
                self.array_value(ty, data, len, cap)
            }
            (I::PtrRead, [p, i]) => self.ptr_read(p, i, ty),
            (I::CFunctionOf, [f]) => self.c_function_of(f, ty),
            (I::CFunctionCall, all) => self.c_function_call(all, ty),
            (I::NativeCallbackTrampoline, [c, k]) => self.native_callback_entry(c, k, false),
            (I::NativeCallbackDrain, [c, k]) => self.native_callback_entry(c, k, true),
            (I::PtrWrite, [p, i, v]) => self.ptr_write(p, i, v),
            (I::CArrived, [v]) => self.c_arrived(v, ty),
            (I::FutPoll, [f, cx]) => self.fut_intrinsic(f, Some(cx)),
            (I::FutDrop, [f]) => self.fut_intrinsic(f, None),
            (I::StatePoll, [p, s, cx]) => self.state_poll(p, s, cx),
            (I::StateDrop, [d, s]) => self.state_drop(d, s),
            (I::AddressCall, [f, a]) => self.address_call(f, a, ty),
            (I::AddressCallWord, [f, a]) => self.address_call_void(f, &[(a, Ty::U64)]),
            (I::AddressCall3, [f, a, b, c]) => {
                self.address_call_void(f, &[(a, Ty::Ptr), (b, Ty::Ptr), (c, Ty::Ptr)])
            }
            (I::FnAddress, [f]) => self.fn_address(f, ty),
            (I::SlotSize, []) => self.slot_size(ty),
            (I::FrameAddress, []) => self.frame_address(ty),
            (I::SlotPut, [at, v]) => self.slot_put(at, v),
            (I::SlotTransfer, [v]) => self.slot_transfer(v),
            (I::SlotStore, [at, v]) => self.slot_store(at, v),
            (I::SlotForget, [v]) => self.slot_forget(v),
            (I::SlotTake, [at]) => self.slot_take(at, ty),
            (I::PromiseAt, [f]) => self.promise_at(f, ty),
            (I::RawAlloc, [n]) => self.raw_alloc(n, ty),
            (I::RawFree, [p, n]) => self.raw_free(p, n),
            (I::RawRealloc, [p, old, n]) => self.raw_realloc(p, old, n, ty),
            (I::ThreadLocalGet | I::ThreadLocalSet, _) => self.thread_local_intrinsic(i, args),
            (I::ContextFrame | I::ContextEnter | I::ContextLeave, _) => {
                self.context_intrinsic(i, args, ty)
            }
            (I::GeneratorResumeWith, [g, v]) => self.gen_resume_with(g, v),
            (I::GeneratorThrow, [g, e]) => self.gen_throw(g, e),
            (I::YieldDelegate, [g]) => self.yield_delegate(g),
            (I::GeneratorValue, [g]) => self.gen_value(g),
            (I::GeneratorReturn, [g]) => self.gen_return(g),
            (I::AsyncGeneratorValue, [g]) => self.gen_value(g),
            (I::AsyncGeneratorDispose, [g]) => self.gen_dispose(g),
            (I::AsyncGeneratorResume | I::AsyncGeneratorReturn, _) => {
                crate::lower::ice("async generator resume/return outside `await`")
            }
            (I::GeneratorEmbed, [_]) => {
                let e = hir::Expr {
                    kind: hir::ExprKind::Call {
                        callee: hir::Callee::Intrinsic(i),
                        args: args.to_vec(),
                    },
                    ty,
                    span: args[0].span,
                };
                self.gen_embed_value(&e)
            }
            (I::InitSlots(from, to), []) => {
                self.init_slots(from, to);
                unit()
            }
            (I::Print, _) => self.print(1, args),
            (I::SymbolStatic, [_, _, _]) => self.symbol_static(args),
            (I::SymbolRegistry, []) => self.symbol_registry(),
            // A symbol is its record's address: the same word either way.
            (I::SymbolAddress | I::SymbolAt, [v]) => {
                let v = self.expr(v);
                let t = self.vty(ty);
                self.rvalue_temp(t, Rvalue::Cast(v, t))
            }
            (I::SpreadObject, parts) => self.spread_object(parts, ty),
            (I::SpreadParam, [x]) => self.spread_param(x, ty),
            (I::KeyRead, [object, key]) => self.key_read(object, key, ty),
            (I::KeyWrite, [object, key, value]) => self.key_write(object, key, value),
            (I::FieldAbsent, []) => {
                // Outside a literal (which keeps the flag clear, adt.rs) it is just `null`; an
                // absent `a?: any` holds the dynamic `undefined`.
                let t = self.sub(ty);
                match self.cx.hir.any_impl.filter(|_| self.cx.is_dynamic(t)) {
                    Some(any) => self.dynamic_undefined(any, t),
                    None => self.none_value(t),
                }
            }
            (I::FieldPresent, [f]) => {
                if let hir::ExprKind::Field { base, index, .. } = &f.kind {
                    let bt = self.sub(base.ty);
                    if self.cx.proxiable(bt) {
                        return self.proxy_field_present(base, bt, *index);
                    }
                }
                // Only read: no write barrier.
                let outer = std::mem::replace(&mut self.read_target, true);
                let p = self.place_expr(f);
                self.read_target = outer;
                // A class's declared field: by its rank (class_order.rs).
                if let hir::ExprKind::Field { base, index, .. } = &f.kind {
                    let bt = self.sub(base.ty);
                    if let Some(present) = self.class_present(&p, bt, *index) {
                        return present;
                    }
                }
                match self.presence_place(f, &p) {
                    Some(fp) => Operand::Copy(fp),
                    None => ice("`FieldPresent` of a field without a presence flag"),
                }
            }
            (I::PrintErr, _) => self.print(2, args),
            (I::ToString, [a]) => self.stringify(a, ty, Fmt::Plain),
            (I::ConcatToString, [a]) => self.stringify(a, ty, Fmt::Concat),
            (I::ErrorText, [a]) => self.text_of(a, ty, Self::push_error_text),
            (I::Inspect, [a]) => self.text_of(a, ty, Self::format_top_inspect),
            (I::InspectNested, [buf, v, depth]) => {
                let bp = self.place_expr(buf);
                let ba = self.addr(bp);
                let t = self.sub(v.ty);
                let val = self.expr(v);
                let p = self.place_of(val, t);
                let d = self.expr(depth);
                self.format_nested(&ba, &p, t, &d);
                unit()
            }
            (I::ThrowLoc, []) => {
                let (_, buf) = self.new_strbuf(0);
                self.push_throw_loc(&buf);
                self.finish_text(buf, ty)
            }
            (I::TemplateToString, [a]) => self.stringify(a, ty, Fmt::Template),
            (I::StrConcat, [a, b]) => self.str_concat(a, b, ty),
            (I::StrLen, [a]) => {
                let v = self.projection_base(a, BoxHold::No);
                self.str_len(v)
            }
            (I::StrByteLen, [a]) => {
                let v = self.projection_base(a, BoxHold::No);
                let p = self.operand_place(v, Ty::Agg(STR_AGG));
                self.str_bytes(&p)
            }
            (I::StrWord0 | I::StrWord1 | I::StrWord2, [a]) => {
                let k = match i {
                    I::StrWord0 => 0,
                    I::StrWord1 => 1,
                    _ => 2,
                };
                let v = self.projection_base(a, BoxHold::No);
                let p = self.operand_place(v, Ty::Agg(STR_AGG));
                self.rvalue_temp(
                    Ty::U64,
                    Rvalue::Use(Operand::Copy(proj(&p, Proj::Field(k)))),
                )
            }
            (I::StrDataAddress, [a]) => {
                let v = self.projection_base(a, BoxHold::No);
                let p = self.operand_place(v, Ty::Agg(STR_AGG));
                let data = self.str_data(&p);
                self.cast_to(data, Ty::Ptr, Ty::U64)
            }
            (I::StrAt, [a]) => {
                // Another reference to the string at the address: its three words read in place
                // and shared (a count increment for a heap string), owned by the caller.
                let addr = self.expr(a);
                let at = self.rvalue_temp(Ty::Ptr, Rvalue::Cast(addr, Ty::Ptr));
                let Operand::Copy(at) = at else {
                    ice("rvalue_temp returns a place")
                };
                let src = Place {
                    local: at.local,
                    proj: vec![Proj::Deref(Ty::Agg(STR_AGG))],
                };
                let out = self.temp(Ty::Agg(STR_AGG));
                self.str_share(src, Place::local(out));
                let t = self.sub(ty);
                self.own_value(Operand::Copy(Place::local(out)), t)
            }
            (I::ExportedAddress, [a]) => {
                // `a` is the index of the `hir::CExport` (sema's `exported_address`).
                let hir::ExprKind::Lit(hir::Lit::Int(index)) = a.kind else {
                    ice("`exportedAddress` without its export's index")
                };
                let f = self.cx.c_export_address(index as u32);
                self.rvalue_temp(Ty::U64, Rvalue::Cast(f, Ty::U64))
            }
            // A C pointer and its address are the same word (#3094).
            (I::PtrFromAddress, [a]) => {
                let a = self.expr(a);
                if super::c_call::wasm32(&self.cx.target) {
                    self.stop_if_past_32_bits(a.clone());
                }
                self.rvalue_temp(Ty::Ptr, Rvalue::Cast(a, Ty::Ptr))
            }
            (I::PtrToAddress, [p]) => {
                let p = self.expr(p);
                self.rvalue_temp(Ty::U64, Rvalue::Cast(p, Ty::U64))
            }
            (I::AddressLoad, [a]) => {
                let addr = self.expr(a);
                let at = self.rvalue_temp(Ty::Ptr, Rvalue::Cast(addr, Ty::Ptr));
                let Operand::Copy(at) = at else {
                    ice("rvalue_temp returns a place")
                };
                let t = self.vty(ty);
                let place = Place {
                    local: at.local,
                    proj: vec![Proj::Deref(t)],
                };
                self.rvalue_temp(t, Rvalue::Use(Operand::Copy(place)))
            }
            (I::CatchUnwind, [f]) => self.catch_unwind(f),
            (I::CatchUnwindAt, [code, arg]) => self.catch_unwind_at(code, arg),
            (I::StrByteAt, [s, i]) => {
                if let Some(data) = self.known_str_data(s) {
                    let i = self.expr(i);
                    return self.text_byte_at(data, i);
                }
                let v = self.projection_base(s, BoxHold::No);
                let i = self.expr(i);
                self.str_byte_at(v, i)
            }
            (I::StrLoadU8x16, [s, at]) => {
                let v = self.projection_base(s, BoxHold::No);
                let at = self.expr(at);
                self.str_load_u8x16(v, at, None)
            }
            (I::StrLoadPartialU8x16, [s, at, count]) => {
                let v = self.projection_base(s, BoxHold::No);
                let at = self.expr(at);
                let count = self.expr(count);
                self.str_load_u8x16(v, at, Some(count))
            }
            (I::StrAsciiWords, [w0, w1, w2, len]) => {
                let words = [self.expr(w0), self.expr(w1), self.expr(w2)];
                let len = self.expr_as_u64(len);
                self.str_ascii_words(words, len, ty)
            }
            (I::StrBorrowedWords, [ptr, w1]) => {
                let (ptr, w1) = (self.expr(ptr), self.expr(w1));
                self.str_borrowed_words(ptr, w1, ty)
            }
            (I::StrFromWords, [w0, w1, w2]) => {
                let words = [self.expr(w0), self.expr(w1), self.expr(w2)];
                self.str_from_words(words, ty)
            }
            (I::StrStoreWords, [s, w0, w1, w2]) => {
                // The words first: `s`'s place is taken last, so nothing runs between taking it
                // and the stores.
                let words = [self.expr(w0), self.expr(w1), self.expr(w2)];
                let v = self.projection_base(s, BoxHold::No);
                let p = self.operand_place(v, Ty::Agg(STR_AGG));
                self.str_store_words(&p, words);
                unit()
            }
            (I::StrbufPushAsciiWord, [buf, w, len]) => {
                let w = self.expr(w);
                let len = self.expr_as_u64(len);
                let v = self.projection_base(buf, BoxHold::No);
                let p = self.operand_place(v, Ty::Agg(STR_AGG));
                let bp = self.addr(p);
                self.strbuf_push_ascii_word(bp, w, len);
                unit()
            }
            (I::StrbufPushAsciiWords, [buf, w0, w1, w2, len]) => {
                // The words first: `buf`'s place is taken last, so nothing runs between taking
                // its address and the stores.
                let words = [self.expr(w0), self.expr(w1), self.expr(w2)];
                let len = self.expr_as_u64(len);
                let v = self.projection_base(buf, BoxHold::No);
                let p = self.operand_place(v, Ty::Agg(STR_AGG));
                let bp = self.addr(p);
                self.strbuf_push_ascii_words(bp, words, len);
                unit()
            }
            (I::StrCharCodeAt, [s, i]) => {
                let hold = match self.may_write(i) {
                    true => BoxHold::Yes,
                    false => BoxHold::No,
                };
                let v = self.projection_base(s, hold);
                let i = self.expr(i);
                self.str_char_code_at(v, i)
            }
            (I::Exit, [a]) => {
                let v = self.expr(a);
                let from = self.vty(a.ty);
                let v = self.cast_to(v, from, Ty::I32);
                self.exit_process(v);
                unit()
            }
            (I::Panic, [a]) => {
                // A literal message shows a symbol key as Node does (`panic_lit`).
                let v = match &a.kind {
                    hir::ExprKind::Lit(hir::Lit::Str(s)) => self.panic_lit(s),
                    _ => self.expr(a),
                };
                let mut p = self.operand_addr(v, STR);
                let tracked = self.panic_loc() == Some(super::srcloc::ARG_LOC);
                if tracked || !self.panic_suffix().is_empty() {
                    // The process ends right after: the concatenation is never freed.
                    let at = self.panic_at();
                    let str_ty = self.cx.str_ty();
                    let msg = self.concat(p, at, str_ty);
                    p = self.operand_addr(msg, STR);
                }
                self.panic_call(p);
                unit()
            }
            (
                I::ArrayWithCapacity
                | I::ArrayZeroed
                | I::ArrayLen
                | I::ArrayPush
                | I::ArrayPop
                | I::ArraySwap
                | I::ArrayRemove
                | I::ArrayTruncate
                | I::ArrayMove
                | I::ArrayCopyBytes
                | I::ArrayDataAddress
                | I::ArrayReadAddress
                | I::ArrayBytesWritten
                | I::ArrayByteLength
                | I::ArraySetLen
                | I::ArrayReserve
                | I::ArrayPrefetch
                | I::ArrayRotateRight
                | I::ArrayRotateLeft
                | I::ArraySwapNested,
                [_, ..],
            ) => self.array_intrinsic(i, args, ty),
            // An ordering's `compareTo` call (`float_param_ordering` takes floats first).
            (I::ParamOrdering, [a]) => self.expr(a),
            (I::Clone, [a]) => {
                let v = self.expr(a);
                let t = self.sub(a.ty);
                // A value that may hold a cycle is copied as a transfer copies it: an object
                // reached twice once, a cycle as a cycle (#508).
                let c = match self.cx.may_cycle(t) {
                    true => self.clone_keeping_identity(v, t),
                    false => self.clone_value(v, t),
                };
                self.own_value(c, t)
            }
            (I::KeyOf, [a]) => {
                let v = self.consume(a);
                let t = self.sub(a.ty);
                self.key_of(v, t)
            }
            (I::Transfer, [a]) => {
                let v = self.consume(a);
                let t = self.sub(a.ty);
                // Sema transfers a transfer when a store crosses two locks (one for each
                // callback around it): the inner one already made the value its destination's,
                // into the same frame (leave_levels.rs). A second would take what the first moved
                // out of a `read` callback (no longer `LOCAL`) for the store's, copy it and never
                // release the first copy.
                let v = match super::call::transferred(a) {
                    true => v,
                    false => self.transfer_stored(v, t, args),
                };
                self.own_value(v, t)
            }
            (I::NeedsTransfer, [a]) => {
                // `transfers`, as `Transfer` decides: a promise has work to do (a holder of a
                // shared one is handed over) though it reaches no counted object (#3389).
                let t = self.sub(a.ty);
                Operand::Const(crate::vir::Const::Bool(self.cx.transfers(t)), Ty::Bool)
            }
            (I::ModuleStateUsed, []) => {
                let used = self.cx.module_state_used();
                Operand::Const(crate::vir::Const::Bool(used), Ty::Bool)
            }
            (I::NeedsDrop, [a]) => {
                Operand::Const(crate::vir::Const::Bool(self.needs_drop(a.ty)), Ty::Bool)
            }
            (I::IsUnique, [a]) => self.is_unique(a),
            (I::DropDisposed, [a]) => {
                let p = self.place_expr(a);
                if !self.dead() {
                    let t = self.sub(a.ty);
                    self.drop_disposed(&p, t);
                    // Left null, so the local's own drop at the end of its scope finds nothing.
                    self.assign(p, Rvalue::Use(super::cint(0, crate::vir::Ty::Ptr)));
                }
                super::unit()
            }
            (I::Freeze, [a]) => self.freeze_object(a),
            (I::IsFrozen, [a]) => self.is_frozen(a),
            (I::IsRestWrapper, [a]) => self.is_rest_wrapper(a),
            (I::RestOf, [a]) => self.rest_of(a, ty),
            (I::MayAlias, [a]) => {
                let t = self.sub(a.ty);
                Operand::Const(crate::vir::Const::Bool(!self.cx.unique_refs(t)), Ty::Bool)
            }
            (I::IsExactClass, [a]) => self.exact_class_test(a),
            (I::HoldsNull, [a]) => {
                let t = self.sub(a.ty);
                let holds = matches!(self.cx.kind(t), hir::TyKind::Option(..));
                Operand::Const(crate::vir::Const::Bool(holds), Ty::Bool)
            }
            (I::NullAs, []) => {
                let t = self.sub(ty);
                if matches!(self.cx.kind(t), hir::TyKind::Option(..)) {
                    return self.none_value(t);
                }
                // Behind a `HoldsNull` test that is false here: never runs.
                self.panic_msg("ICE: null as a type without null");
                let vt = self.cx.ty(t);
                self.zero_value(vt)
            }
            (I::FnCapturesNothing, [f]) => self.fn_captures_nothing(f),
            (I::FieldUnset, [f]) => self.field_unset(f),
            (I::FieldLeftUnset, [f]) => self.field_left_unset(f),
            (I::FnLength, [f]) => self.fn_length(f),
            (I::FnName, [f]) => self.fn_name(f),
            (I::SimdShuffle(simd, mask), [a, b]) => self.simd_shuffle(simd, &mask, a, b),
            (I::ClosureSibling(def), []) => self.closure_sibling(def, ty),
            (I::Truthy, [a]) => self.truthy_intrinsic(a),
            (I::IsNull, [a]) => self.null_intrinsic(a, false),
            (I::IsNullish, [a]) => self.null_intrinsic(a, true),
            (I::LooseEq, [a, b]) => self.loose_eq_intrinsic(a, b),
            (I::MayHoldPrimitive, [a]) => {
                let t = self.sub(a.ty);
                Operand::Const(crate::vir::Const::Bool(!self.cx.object_only(t)), Ty::Bool)
            }
            (I::AnyMethodCalled | I::StdUsed, [name]) => {
                let fact = self.cx.std_fact(i, name);
                Operand::Const(crate::vir::Const::Bool(fact), Ty::Bool)
            }
            (I::AnyIsList, [a]) => self.any_is_list(a),
            (I::AnyProxyTarget, [a]) => self.any_proxy_target(a),
            (I::AnyZeroSign, [a]) => self.any_zero_sign(a),
            (I::NativeThreads, [library]) => self.native_threads(library, ty),
            (I::NoteStdUse, [name]) => {
                if let hir::ExprKind::Lit(hir::Lit::Str(n)) = &name.kind {
                    self.cx.note_std_use(n);
                }
                Operand::Const(crate::vir::Const::Unit, Ty::Unit)
            }
            (I::HoldsDynamic, [a]) => {
                let t = self.sub(a.ty);
                Operand::Const(crate::vir::Const::Bool(self.cx.holds_dynamic(t)), Ty::Bool)
            }
            (I::HoldsDynamicOrClass, [a]) => {
                let t = self.sub(a.ty);
                let b = self.cx.holds_dynamic_or_class(t);
                Operand::Const(crate::vir::Const::Bool(b), Ty::Bool)
            }
            (I::AnyTo, [a]) => self.any_to(a, ty),
            // A number converted to an integer type is kept or stops, as an argument passed
            // through `any` (#5420).
            (I::AnyTo, [a, kept])
                if matches!(kept.kind, hir::ExprKind::Lit(hir::Lit::Bool(true))) =>
            {
                let outer = (self.any_write, self.any_exact_args);
                let t = self.sub(ty);
                self.any_write = self.integer_number(t);
                self.any_exact_args = true;
                let v = self.any_to(a, ty);
                (self.any_write, self.any_exact_args) = outer;
                v
            }
            (I::AnyTo, [a, text]) => {
                let text = match &text.kind {
                    hir::ExprKind::Lit(hir::Lit::Str(s)) => s.clone(),
                    _ => super::ice("AnyTo text is not a string literal"),
                };
                let outer = self.any_context.replace(text);
                let v = self.any_to(a, ty);
                self.any_context = outer;
                v
            }
            (I::AnyTypeof, [a]) => self.any_typeof(a),
            (I::AnyGet, [o, k]) => self.any_get(o, k, ty),
            (I::AnyIndex, [o, i]) => self.any_index(o, i, ty),
            (I::AnyCall, [o, k, text, rest @ ..]) => {
                self.any_call(o, Some(k), None, text, rest, ty)
            }
            (I::AnyApply, [f, text, rest @ ..]) => self.any_call(f, None, None, text, rest, ty),
            (I::AnyApplyThis, [f, this, text, rest @ ..]) => {
                self.any_call(f, None, Some(this), text, rest, ty)
            }
            (I::AnySet, [o, k, v]) => self.any_set(o, k, v, false),
            (I::AnySetIndex, [o, i, v]) => self.any_set(o, i, v, true),
            (I::AnyHas, [o, k]) => self.any_has(o, k),
            (I::AnyDelete, [o, k]) => self.any_delete(o, k),
            (I::AnyPromise, [x]) => self.any_promise(x, ty),
            (I::AnyIsPromise, [x]) => self.any_is_promise(x),
            (I::Identity, [x]) => self.identity_of(x),
            (I::ToAny, [x]) => self.boxed_any(x),
            (I::AnyReflectInfo, [a]) => self.any_reflect(a, super::any_reflect::OP_INFO, None, ty),
            (I::AnyReflectCount, [a]) => {
                self.any_reflect(a, super::any_reflect::OP_COUNT, None, ty)
            }
            (I::AnyReflectName, [a, i]) => {
                self.any_reflect(a, super::any_reflect::OP_NAME, Some(i), ty)
            }
            (I::AnyReflectOptional, [a, i]) => {
                self.any_reflect(a, super::any_reflect::OP_OPTIONAL, Some(i), ty)
            }
            (I::AnyReflectValue, [a, i]) => {
                self.any_reflect(a, super::any_reflect::OP_VALUE, Some(i), ty)
            }
            (I::AnyReflectHook, [a, k]) => {
                self.any_reflect(a, super::any_reflect::OP_HOOK, Some(k), ty)
            }
            (I::IsTypedProxy, [x]) => {
                let t = self.sub(x.ty);
                if !self.cx.proxiable(t) || self.cx.ty(t) != Ty::Ptr {
                    return crate::vir::Operand::Const(crate::vir::Const::Bool(false), Ty::Bool);
                }
                let v = self.expr(x);
                self.proxy_tagged(v)
            }
            (I::AnyIsArray, [a]) => self.any_is_array(a),
            (I::AnyKeys, [o]) => self.any_keys(o, ty),
            (I::KeysInOrder(d), [x, names]) => self.keys_in_order(d, x, names),
            (I::KeyOrderWord, [x]) => self.key_order_word(x),
            (I::KeyOrderWord, [x, k]) => self.key_order_at(x, k),
            (I::KeyOrderSet, [x, w]) => self.key_order_set(x, w),
            (I::AnyTruthy, [a]) => self.any_truthy(a),
            (I::AnyTag, [a]) => self.any_tag_value(a),
            (I::AnyUnboundMethod, [a]) => self.any_unbound_method(a),
            (I::AnyToExact, [a]) => self.any_to_exact(a, ty),
            (I::AnyToNumber, [a]) => self.any_to_number(a),
            (I::AnyStrictEq, [a, b]) => self.any_eq(a, b, false),
            (I::AnyLooseEq, [a, b]) => self.any_eq(a, b, true),
            (I::WeakRead, [a]) => self.weak_local_read(a, ty),
            // A weak field's read is a reference of its own already (weak_fields.rs).
            (I::Share, [a]) if self.weak_read_expr(a) => self.expr(a),
            (I::Share, [a]) => {
                let v = self.expr(a);
                let t = self.sub(a.ty);
                // Another reference to a frozen value would count it: a copy (frozen.rs).
                let c = match self.frozen_root(a) {
                    true => {
                        self.note_frozen_copy(a);
                        self.clone_value(v, t)
                    }
                    false => self.share_value(v, t),
                };
                self.own_value(c, t)
            }
            (I::Same, [a, b]) => {
                self.check_set_identity(a.ty, a.span.to(b.span));
                let t = self.sub(a.ty);
                let (pa, pb) = self.two_places(a, b);
                self.same_values(&pa, &pb, t)
            }
            (I::IncludesEq, [a, b]) => {
                self.check_set_identity(a.ty, a.span.to(b.span));
                let t = self.sub(a.ty);
                let (pa, pb) = self.two_places(a, b);
                self.includes_values(&pa, &pb, t)
            }
            (I::KeyEq, [a, b]) => {
                self.check_set_identity(a.ty, a.span.to(b.span));
                let t = self.sub(a.ty);
                let (pa, pb) = self.two_places(a, b);
                self.key_same_values(&pa, &pb, t)
            }
            (I::SameValue, [a, b]) => {
                self.check_set_identity(a.ty, a.span.to(b.span));
                let t = self.sub(a.ty);
                let (pa, pb) = self.two_places(a, b);
                self.same_value_values(&pa, &pb, t)
            }
            (I::Hash, [a]) => {
                let t = self.sub(a.ty);
                let v = self.expr(a);
                let p = self.place_of(v, t);
                self.hash_value(&p, t)
            }
            (I::Sqrt | I::Floor | I::Ceil | I::Round | I::Trunc | I::FAbs, [a]) => self.math(i, a),
            (I::SharedNew, [a]) => self.shared_new(a, ty),
            (
                I::Spawn
                | I::SpawnHandled
                | I::PromiseLazy
                | I::Sleep
                | I::YieldNow
                | I::PromiseAll
                | I::PromiseRace
                | I::PromiseAny
                | I::PerfNow
                | I::DateNow
                | I::SharedAdd
                | I::SharedGet
                | I::SharedRead
                | I::SharedSet
                | I::MutexNew
                | I::MutexWith
                | I::RwLockNew
                | I::LockRead
                | I::PromiseWiden
                | I::PromiseSame,
                _,
            ) => self.async_intrinsic(i, args, ty),
            (I::Attempt, [f]) => self.attempt(f, ty),
            (
                I::RecordViewSync
                | I::RecordViewIs
                | I::RecordViewGet
                | I::RecordViewHas
                | I::RecordViewIn
                | I::RecordViewSet
                | I::RecordViewDelete
                | I::RecordViewKeys
                | I::RecordViewProxy,
                _,
            ) => self.record_view_intrinsic(i, args, ty),
            (
                I::WeakMapSet
                | I::WeakMapGet
                | I::WeakMapHas
                | I::WeakMapDelete
                | I::WeakMapValue
                | I::WeakRefNew
                | I::WeakRefDeref
                | I::WeakMapDrop
                | I::WeakRefDrop,
                _,
            ) => self.weak_intrinsic(i, args, ty),
            (I::ArrayDataPtr, [xs]) => {
                let v = self.expr(xs);
                let aty = self.sub(xs.ty);
                let avt = self.cx.ty(aty);
                let p = self.operand_place(v, avt);
                let p = self.content(&p, aty);
                let data = Operand::Copy(proj(&p, Proj::Field(0)));
                self.cast_to(data, Ty::Ptr, Ty::U64)
            }
            _ => ice(format_args!(
                "intrinsic {i:?} called with {} arguments",
                args.len()
            )),
        }
    }

    /// Evaluate two operands to places (the first held if the second may change it).
    /// `Intrinsic::ErrorText` or `Intrinsic::Inspect` of `a`: what `push` appends for it to a
    /// new builder, as an owned string (of type `ty`).
    fn text_of(
        &mut self,
        a: &hir::Expr,
        ty: TyId,
        push: fn(&mut Self, &Operand, &Place, TyId),
    ) -> Operand {
        let t = self.sub(a.ty);
        let v = match self.formatted_input(a) {
            Some(copy) => copy,
            None => self.expr(a),
        };
        let p = self.place_of(v, t);
        let (_, buf) = self.new_strbuf(0);
        push(self, &buf, &p, t);
        self.finish_text(buf, ty)
    }

    /// The string (of type `ty`) the builder `buf` holds; the builder is consumed. The scope
    /// owns it, as it owns `stringify`'s: whoever keeps the string takes it from there, and a
    /// user that only reads it (or copies it) leaves it to be dropped.
    fn finish_text(&mut self, buf: Operand, ty: TyId) -> Operand {
        let text = self.temp(Ty::Agg(STR_AGG));
        let tp = self.addr(Place::local(text));
        self.strbuf_finish_at(buf, tp);
        self.own_temp(text, ty);
        Operand::Copy(Place::local(text))
    }

    /// The operands of a comparison (`===`, `includes`, a key's, `Object.is`) as places, `a`
    /// held against `b` (`expr_held_compared`: an object held keeps its identity).
    pub(super) fn two_places(&mut self, a: &hir::Expr, b: &hir::Expr) -> (Place, Place) {
        let (ta, tb) = (self.sub(a.ty), self.sub(b.ty));
        let later = self.later_of(b);
        let va = self.expr_held_compared(a, later);
        let vb = self.expr(b);
        (self.place_of(va, ta), self.place_of(vb, tb))
    }

    fn math(&mut self, i: Intrinsic, a: &hir::Expr) -> Operand {
        let r = match i {
            Intrinsic::Sqrt => Rt::Sqrt,
            Intrinsic::Floor => Rt::Floor,
            Intrinsic::Ceil => Rt::Ceil,
            Intrinsic::Round => Rt::Round,
            Intrinsic::Trunc => Rt::Trunc,
            _ => Rt::FAbs,
        };
        let v = self.expr(a);
        let from = self.vty(a.ty);
        let v = self.cast_to(v, from, Ty::F64);
        let d = self.temp(Ty::F64);
        self.call_rt(r, vec![v], Some(Place::local(d)));
        self.cast_to(Operand::Copy(Place::local(d)), Ty::F64, from)
    }

    /// The dynamic `undefined` as a value of the `any` type `t`: a `boolean | undefined`
    /// holding nothing, boxed by implementation `any` (as sema boxes `undefined`).
    pub(super) fn dynamic_undefined(&mut self, any: u32, t: TyId) -> Operand {
        let b = self.cx.intern(hir::TyKind::Bool);
        let opt = self
            .cx
            .intern(hir::TyKind::Option(b, hir::Nothing::Undefined));
        let e = hir::Expr {
            kind: hir::ExprKind::Lit(hir::Lit::Null),
            ty: opt,
            span: velt_common::Span::default(),
        };
        self.make_dyn(&e, any, t)
    }

    /// [`dynamic_undefined`](Self::dynamic_undefined) for a caller that moves it into a place
    /// of its own, usually on one path of a branch: the scope around must not drop it, as it
    /// would on every path (where the temporary was never written) and again through that place.
    pub(super) fn dynamic_undefined_moved(&mut self, any: u32, t: TyId) -> Operand {
        let u = self.dynamic_undefined(any, t);
        self.take_owned(u)
    }
}
