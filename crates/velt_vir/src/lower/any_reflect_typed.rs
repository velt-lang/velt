//! The entries reflection lists for a typed array held as `any` (#4202): its elements, as Node's
//! own keys `"0"`, `"1"`, … and their numbers, so `deepEqual`, `JSON.stringify` and velt/reflect
//! of an `any` see them. A typed array is a std class (`TypedArray extends BufferView`) whose
//! fields are the view's buffer, offset and length, std's own and listed by no one: its `length`
//! getter gives the count (the elements the view still reaches in its buffer), and its
//! `[TYPED_ARRAY_GET](i)` (std/lang/hooks/keys.velt, each kind's override) the element.

use velt_sema::hir::{self, DefId, TyId, TyKind};

use super::super::hook_calls::{self as hooks, ty, Construct, HookTy};
use super::super::FnLower;
use crate::vir::{self, BinOp, Callee, Operand, Place, Rvalue, Terminator, Ty};

impl FnLower<'_, '_> {
    /// Is `d` one of std's typed arrays, or a class extending one?
    pub(super) fn reflect_typed_array(&self, d: DefId) -> bool {
        self.class_builtin(d).is_some_and(|b| b.typed_len.is_some())
    }

    /// Answers `OP_COUNT` for the typed array class `d`: its `length`.
    pub(super) fn reflect_typed_count(&mut self, data: vir::Local, ty: TyId, d: DefId) {
        let n = self.reflect_typed_len(data, ty, d);
        self.terminate(Terminator::Return(n));
    }

    /// Answers `OP_NAME` (the index's text) or `OP_VALUE` (the element as a `number`) for
    /// element `index` of the typed array class `d`; past the end, no entry.
    pub(super) fn reflect_typed_entry(
        &mut self,
        (data, index): (vir::Local, vir::Local),
        ty: TyId,
        d: DefId,
        text: Option<&Place>,
        value: Option<&Place>,
    ) {
        let i = Operand::Copy(Place::local(index));
        let len = self.reflect_typed_len(data, ty, d);
        let inside = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Lt, i.clone(), len));
        let (yes, no) = (self.new_block(), self.new_block());
        self.branch(inside, yes, no);
        self.switch_to(yes);
        if let Some(tp) = text {
            hooks::uint_text(self, Construct::TextUint, ty::U64::arg(i.clone()))
                .emit_to(self, tp.clone());
        }
        if let Some(vp) = value {
            let obj = self.any_value_place(data, ty);
            let get = self.reflect_method(d, velt_common::std_key!(typed_array_get));
            let v = self.reflect_call(get, Operand::Copy(obj), vec![i], Ty::F64);
            let f64_ = self.cx.intern(TyKind::Float(hir::FloatTy::F64));
            self.reflect_box(v, f64_, vp, false);
        }
        self.ret_u64(0);
        self.switch_to(no);
        self.reflect_nothing(text, value);
    }

    /// The `length` of the typed array (class `d`) in the `any` slot `data`, as a `u64`.
    fn reflect_typed_len(&mut self, data: vir::Local, ty: TyId, d: DefId) -> Operand {
        let obj = self.any_value_place(data, ty);
        let length = self.reflect_method(d, "length");
        let n = self.reflect_call(length, Operand::Copy(obj), vec![], Ty::F64);
        self.rvalue_temp(Ty::U64, Rvalue::Cast(n, Ty::U64))
    }

    /// The method `name` of class `d`, or of its nearest base class that has one (a program's
    /// class extending a typed array inherits them).
    fn reflect_method(&self, d: DefId, name: &str) -> DefId {
        let mut cur = Some(d);
        while let Some(c) = cur {
            let a = self.cx.adt_def(c);
            let full = format!("{}.{name}", a.name);
            let found = self.cx.hir.defs.iter().position(|x| match x {
                hir::Def::Fn(f) => f.name == full && f.self_ty.is_some(),
                _ => false,
            });
            if let Some(i) = found {
                return DefId(i as u32);
            }
            cur = match a.base.map(|b| self.cx.kind(b)) {
                Some(TyKind::Adt(b, _)) => Some(b),
                _ => None,
            };
        }
        super::super::ice(format_args!("a typed array without `{name}`"))
    }

    /// The call of the (non-generic, non-throwing) method `m` on `this` with `args`, its
    /// result of VIR type `ret`.
    fn reflect_call(&mut self, m: DefId, this: Operand, args: Vec<Operand>, ret: Ty) -> Operand {
        let f = self.cx.func_for_direct(m, vec![], self.mode);
        let out = Place::local(self.temp(ret));
        let mut argv = vec![this];
        argv.extend(args);
        self.call(Callee::Func(f), argv, Some(out.clone()), false);
        Operand::Copy(out)
    }
}
