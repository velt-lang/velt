//! Generated functions shared by all arrays: buffer growth (`ArrayGrow`) and the bounds-check
//! panic (`Oob`), which formats `index out of bounds: the len is L but the index is I`.

use crate::lower::hook_calls::{self as hooks, ty, Construct, HookTy};
use crate::lower::operand::proj;
use crate::lower::panic_parts::Said;
use crate::lower::rt::Rt;
use crate::lower::{cint, unit, Cx, FnLower, ScopeKind};
use crate::vir::{self, BinOp, Function, Operand, Place, Proj, Rvalue, Ty};
use velt_sema::hir::TyId;

impl<'c, 'h> FnLower<'c, 'h> {
    /// `(arr: ptr, stride: u64, align: u64)`: double the capacity (4 when empty). One call of the
    /// reallocator whether the buffer is empty or not (`velt_heap_realloc` of an old size of 0
    /// allocates), so a loop that pushes has one call on its rare path, not two (and, in a
    /// release build, std's allocator hooks inlined there: LLVM then peeled such loops and kept
    /// more induction variables in their hot path).
    pub(in crate::lower) fn build_array_grow(cx: &'c mut Cx<'h>) -> Function {
        let mut lw = FnLower::bare(cx, vec![]);
        let a = lw.cx.array_agg();
        let arr_p = lw.new_local(Ty::Ptr, Some("arr".into()));
        let stride = Operand::Copy(Place::local(lw.new_local(Ty::U64, Some("stride".into()))));
        let align = Operand::Copy(Place::local(lw.new_local(Ty::U64, Some("align".into()))));
        let arr = proj(&Place::local(arr_p), Proj::Deref(Ty::Agg(a)));
        let cap = lw.rvalue_temp(Ty::U64, Rvalue::Use(Self::arr_field(&arr, 2)));
        let empty = lw.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Eq, cap.clone(), cint(0, Ty::U64)),
        );
        let (new_bb, grow_bb, join) = (lw.new_block(), lw.new_block(), lw.new_block());
        let newcap = lw.temp(Ty::U64);
        let data = lw.temp(Ty::Ptr);
        lw.branch(empty, new_bb, grow_bb);
        lw.switch_to(new_bb);
        lw.assign(Place::local(newcap), Rvalue::Use(cint(4, Ty::U64)));
        lw.goto(join);
        lw.switch_to(grow_bb);
        let dbl = Rvalue::Binary(BinOp::Mul, cap.clone(), cint(2, Ty::U64));
        lw.assign(Place::local(newcap), dbl);
        lw.goto(join);
        lw.switch_to(join);
        let old = lw.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::Mul, cap, stride.clone()));
        let new = lw.rvalue_temp(
            Ty::U64,
            Rvalue::Binary(BinOp::Mul, Operand::Copy(Place::local(newcap)), stride),
        );
        let args = vec![Self::arr_field(&arr, 0), old, align, new];
        lw.call_rt(Rt::Realloc, args, Some(Place::local(data)));
        lw.assign(
            proj(&arr, Proj::Field(0)),
            Rvalue::Use(Operand::Copy(Place::local(data))),
        );
        lw.assign(
            proj(&arr, Proj::Field(2)),
            Rvalue::Use(Operand::Copy(Place::local(newcap))),
        );
        lw.terminate(vir::Terminator::Return(unit()));
        lw.finish(
            "_Garray_grow".into(),
            vec![Ty::Ptr, Ty::U64, Ty::U64],
            Ty::Unit,
        )
    }

    /// `(arr: ptr, v: elem)`: `v` pushed onto the array of type `arr_ty` at `arr`, the write
    /// at an array's length (`Work::ArrayAppend`). `rare`, so backends lay its calls out of the
    /// hot code, and `@noInline` to the inliner: the store that may append keeps one call on
    /// that path, which velt_opt's `append_versions` finds, then inlines itself.
    pub(in crate::lower) fn build_array_append(cx: &'c mut Cx<'h>, arr_ty: TyId) -> Function {
        let mut lw = FnLower::bare(cx, vec![]);
        let elem = lw.elem_ty(arr_ty);
        let vt = lw.cx.ty(elem);
        let a = lw.cx.array_agg();
        let arr_p = lw.new_local(Ty::Ptr, Some("arr".into()));
        // A scalar element by value, an aggregate through a pointer to it (VIR params are
        // scalars), moved from there.
        let by_ptr = matches!(vt, Ty::Agg(_));
        let pt = if by_ptr { Ty::Ptr } else { vt };
        let v = lw.new_local(pt, Some("v".into()));
        let value = match by_ptr {
            true => proj(&Place::local(v), Proj::Deref(vt)),
            false => Place::local(v),
        };
        let arr = proj(&Place::local(arr_p), Proj::Deref(Ty::Agg(a)));
        // A write at the `undefined` box's length, 0 (undefined_array.rs, #4320).
        if lw.cx.may_be_undefined_array(arr_ty) {
            let msg = "TypeError: Cannot set properties of undefined (setting '0')";
            lw.stop_if_undefined_array(Operand::Copy(Place::local(arr_p)), msg);
        }
        lw.push_value(&arr, elem, Operand::Copy(value));
        lw.terminate(vir::Terminator::Return(unit()));
        let sym = format!(
            "{}{}",
            crate::ARRAY_APPEND_PREFIX,
            lw.cx.type_symbol(arr_ty)
        );
        let mut f = lw.finish(sym, vec![Ty::Ptr, pt], Ty::Unit);
        f.rare = true;
        f.inline = vir::Inline::Never;
        f
    }

    /// `()`: `panic(ARRAY_LEN_MESSAGE)`, for an array past `MAX_ARRAY_LEN` (elements, or bytes
    /// of them). It never returns, so the inliner leaves it out of line and each check is a
    /// compare, a branch and a cold call.
    pub(in crate::lower) fn build_array_too_long(cx: &'c mut Cx<'h>) -> Function {
        let mut lw = FnLower::bare(cx, vec![]);
        lw.panic_msg(crate::ARRAY_LEN_MESSAGE);
        lw.terminate(vir::Terminator::Unreachable);
        lw.finish("_Garray_too_long".into(), vec![], Ty::Unit)
    }

    /// `(block: ptr)`: `block->drop(block)`, the owner of an array's buffer told of the array's
    /// drop (`addressArrayOwned`). Never inlined, so the callback stays out of every array drop.
    pub(in crate::lower) fn build_array_owner_drop(cx: &'c mut Cx<'h>) -> Function {
        let mut lw = FnLower::bare(cx, vec![]);
        let block = lw.new_local(Ty::Ptr, Some("block".into()));
        lw.owner_drop_call(Operand::Copy(Place::local(block)));
        lw.terminate(vir::Terminator::Return(unit()));
        let mut f = lw.finish("_Garray_owner_drop".into(), vec![Ty::Ptr], Ty::Unit);
        f.inline = vir::Inline::Never;
        f
    }

    /// `(len: u64, index, at: ptr)`: `panic("index out of bounds: the len is {len} but the index
    /// is {i}{*at}")` (`*at` is the ` at <location>` suffix, possibly empty).
    pub(in crate::lower) fn build_oob(cx: &'c mut Cx<'h>, signed: bool) -> Function {
        let mut lw = FnLower::bare(cx, vec![]);
        let ity = if signed { Ty::I64 } else { Ty::U64 };
        let len = lw.new_local(Ty::U64, Some("len".into()));
        let idx = lw.new_local(ity, Some("index".into()));
        let at = lw.new_local(Ty::Ptr, Some("at".into()));
        let sym = if signed { "_Goob_i64" } else { "_Goob_u64" };
        if lw.panics_in_parts() {
            let index = lw.cast_to(Operand::Copy(Place::local(idx)), ity, Ty::U64);
            let mut text = |t: &str| {
                let lit = lw.str_lit(t);
                Said::Text(lw.operand_addr(lit, Ty::Agg(vir::STR_AGG)))
            };
            let parts = vec![
                text("index out of bounds: the len is "),
                Said::Whole(Operand::Copy(Place::local(len)), false),
                text(" but the index is "),
                Said::Whole(index, signed),
            ];
            lw.panic_call_parts(parts, Operand::Copy(Place::local(at)));
            return lw.finish(sym.into(), vec![Ty::U64, ity, Ty::Ptr], Ty::Unit);
        }
        lw.push_scope(ScopeKind::Block);
        let str_ty = lw.cx.str_ty();
        let mut parts = vec![];
        for (text, num, signed) in [
            ("index out of bounds: the len is ", len, false),
            (" but the index is ", idx, signed),
        ] {
            parts.push(lw.str_lit(text));
            let s = lw.temp(Ty::Agg(crate::vir::STR_AGG));
            let n = Operand::Copy(Place::local(num));
            let call = match signed {
                true => hooks::int_text(&mut lw, Construct::IndexCheck, ty::I64::arg(n)),
                false => hooks::uint_text(&mut lw, Construct::IndexCheck, ty::U64::arg(n)),
            };
            call.emit_to(&mut lw, Place::local(s));
            parts.push(Operand::Copy(Place::local(s)));
        }
        let str_vt = Ty::Agg(crate::vir::STR_AGG);
        parts.push(Operand::Copy(proj(&Place::local(at), Proj::Deref(str_vt))));
        let mut acc = parts[0].clone();
        for p in parts.into_iter().skip(1) {
            let a = lw.operand_addr(acc, str_vt);
            let b = lw.operand_addr(p, str_vt);
            acc = lw.concat(a, b, str_ty);
        }
        let msg = lw.operand_addr(acc, str_vt);
        lw.panic_call(msg);
        lw.scopes.clear();
        lw.finish(sym.into(), vec![Ty::U64, ity, Ty::Ptr], Ty::Unit)
    }
}
