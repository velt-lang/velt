//! The entries reflection lists for a typed array held as `any` (#4202), as Node's own keys: its
//! elements, `"0"`, `"1"`, … with their numbers, then the own fields a program's subclass adds,
//! so `deepEqual`, `JSON.stringify` and velt/reflect of an `any` see them. A typed array is a std
//! class (`TypedArray extends BufferView`) whose fields are the view's buffer, offset and length,
//! std's own and listed by no one. The std class it is or extends gives the count, its `length`
//! getter (the elements the view still reaches in its buffer), and each element, its
//! `[TYPED_ARRAY_GET](i)` (std/lang/hooks/keys.velt): a subclass's own `length` getter doesn't
//! change what the array holds, as in Node.

use velt_sema::hir::{self, DefId, TyId, TyKind};

use super::super::hook_calls::{self as hooks, ty, Construct, HookTy};
use super::super::FnLower;
use super::Entries;
use crate::vir::{self, BinOp, Callee, Operand, Place, Rvalue, Terminator, Ty};

/// The std classes whose state is no own properties, which JSON writes as `{}`
/// (std/encoding/json/generate/facts.velt `writesEmpty`).
const WRITTEN_EMPTY: [&str; 6] = [
    "std/prelude/map::Map",
    "std/collections/set::Set",
    "std/prelude/weak::WeakMap",
    "std/prelude/weak_set::WeakSet",
    "std/lang/typed_array/core::ArrayBuffer",
    "std/lang/typed_array/data_view::DataView",
];

impl FnLower<'_, '_> {
    /// The std class JSON writes as `{}` ([`WRITTEN_EMPTY`]) that `d` is or extends with classes
    /// of the program only: its fields are that class's state, which Node lists no key of, then
    /// the program's own fields.
    pub(super) fn reflect_empty_base(&self, d: DefId) -> Option<DefId> {
        let mut cur = d;
        let mut std_below = false;
        loop {
            let a = self.cx.adt_def(cur);
            if WRITTEN_EMPTY.contains(&a.name.as_str()) {
                return (!std_below).then_some(cur);
            }
            std_below |= a
                .name
                .starts_with(velt_common::std_modules::CANONICAL_PREFIX);
            cur = match a.base.map(|b| self.cx.kind(b)) {
                Some(TyKind::Adt(b, _)) if b != cur => b,
                _ => return None,
            };
        }
    }

    /// Is `d` one of std's typed arrays, or a class extending one? Not std's abstract
    /// `TypedArray` base itself, which declares no `length` (its subclasses each do) and has no
    /// instance: a `BufferView`'s glue (an `ArrayBufferView` held as `any`) dispatches to it as to
    /// every subclass, and it keeps the plain class glue.
    pub(in crate::lower) fn reflect_typed_array(&self, d: DefId) -> bool {
        self.class_builtin(d).is_some_and(|b| b.typed_len.is_some())
            && self
                .find_method(self.reflect_typed_std(d), "length")
                .is_some()
    }

    /// Is `d` a std class that a typed array extends but is none itself (`BufferView`, which
    /// `ArrayBufferView` names, and the abstract `TypedArray`)? `x[i]` of one held as `any` is
    /// read by the glue of the object's own class.
    pub(in crate::lower) fn typed_array_base(&self, d: DefId) -> bool {
        let std = velt_common::std_modules::CANONICAL_PREFIX;
        if !self.cx.adt_def(d).name.starts_with(std) || self.reflect_typed_array(d) {
            return false;
        }
        (0..self.cx.hir.all_defs().len()).any(|i| {
            let s = DefId(i as u32);
            matches!(self.cx.hir.def(s), hir::Def::Adt(a) if a.kind == hir::AdtKind::Class)
                && s != d
                && self.extends(s, d)
                && self.reflect_typed_array(s)
        })
    }

    /// Does the class `s` extend `d` (through any number of bases)?
    fn extends(&self, s: DefId, d: DefId) -> bool {
        let mut cur = self.cx.adt_def(s).base;
        while let Some(b) = cur {
            match self.cx.kind(b) {
                TyKind::Adt(c, _) if c == d => return true,
                TyKind::Adt(c, _) => cur = self.cx.adt_def(c).base,
                _ => return false,
            }
        }
        false
    }

    /// The entries of the typed array class `d` (the type `ty`): the std class's elements, then
    /// `d`'s own fields past the std class's, in JavaScript's key order (hidden keys, functions
    /// and `never` members left out, as for any class); unlisted when one of them can't be boxed.
    pub(super) fn reflect_typed_entries(&mut self, ty: TyId, d: DefId) -> Entries {
        let std = self.reflect_typed_std(d);
        let first = self.cx.adt_def(std).fields.len();
        let names: Vec<String> = (self.cx.adt_def(d).fields[first..].iter())
            .map(|f| f.name.clone())
            .collect();
        let order = velt_sema::property_order::js_key_order(
            &names.iter().map(|n| n.as_str()).collect::<Vec<_>>(),
        );
        let mut own = vec![];
        for k in order {
            let i = first + k;
            if velt_sema::property_order::is_hidden_key(&names[k]) {
                continue;
            }
            let fty = self.cx.member_ty(ty, i as u32);
            let optional = self.cx.adt_def(d).fields[i].optional;
            if self.reflect_function(fty) || self.reflect_never(fty, optional) {
                continue;
            }
            if !self.reflect_boxable(fty) {
                return Entries::Unlisted;
            }
            own.push(i as u32);
        }
        Entries::Elements(d, std, own)
    }

    /// Answers `OP_COUNT`: the std class's `length`, plus the `fields` own fields.
    pub(super) fn reflect_typed_count(
        &mut self,
        data: vir::Local,
        ty: TyId,
        std: DefId,
        fields: usize,
    ) {
        let n = self.reflect_typed_len(data, ty, std);
        let more = cint_u64(fields);
        let n = self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::Add, n, more));
        self.terminate(Terminator::Return(n));
    }

    /// Answers `OP_NAME` (into `text`) or `OP_VALUE` (into `value`) for entry `index` of the
    /// typed array class `d` (std class `std`): an element (its index's text, its `number`)
    /// below the length, then one of the own `fields`; past those, no entry.
    pub(super) fn reflect_typed_entry(
        &mut self,
        (data, index): (vir::Local, vir::Local),
        ty: TyId,
        (d, std, fields): (DefId, DefId, &[u32]),
        text: Option<&Place>,
        value: Option<&Place>,
    ) {
        let i = Operand::Copy(Place::local(index));
        let len = self.reflect_typed_len(data, ty, std);
        let inside = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Lt, i.clone(), len.clone()));
        let (elem, rest) = (self.new_block(), self.new_block());
        self.branch(inside, elem, rest);
        self.switch_to(elem);
        if let Some(tp) = text {
            hooks::uint_text(self, Construct::TextUint, ty::U64::arg(i.clone()))
                .emit_to(self, tp.clone());
        }
        if let Some(vp) = value {
            let obj = self.any_value_place(data, ty);
            let get = self.reflect_method(std, velt_common::std_key!(typed_array_get));
            let v = self.reflect_call(get, Operand::Copy(obj), vec![i.clone()], Ty::F64);
            let f64_ = self.cx.intern(TyKind::Float(hir::FloatTy::F64));
            self.reflect_box(v, f64_, vp, false);
        }
        self.ret_u64(0);
        // An own field: entry `index - length`.
        self.switch_to(rest);
        let k = self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::Sub, i, len));
        let blocks: Vec<vir::BlockId> = fields.iter().map(|_| self.new_block()).collect();
        let none = self.new_block();
        let cases = (blocks.iter().enumerate())
            .map(|(n, b)| (n as i128, *b))
            .collect();
        self.terminate(Terminator::Switch {
            value: k,
            cases,
            default: none,
        });
        for (&f, b) in fields.iter().zip(blocks) {
            self.switch_to(b);
            let name = self.cx.adt_def(d).fields[f as usize].name.clone();
            if let Some(tp) = text {
                let s = self.str_lit(&name);
                self.assign(tp.clone(), Rvalue::Use(s));
            }
            if let Some(vp) = value {
                self.reflect_field_value(data, ty, f, &name, vp);
            }
            self.ret_field(d, f, text, value);
        }
        self.switch_to(none);
        self.reflect_nothing(text, value);
    }

    /// `x[i]` through `any` of the typed array class `d` held in `data` (`AnyIndex`, `i` an
    /// `f64`): element `i` for a whole `i` below its length, else `undefined`, as in JavaScript.
    pub(in crate::lower) fn any_index_typed(
        &mut self,
        (data, i): (vir::Local, vir::Local),
        out: &Place,
        ty: TyId,
        d: DefId,
    ) {
        let iv = Operand::Copy(Place::local(i));
        let idx = self.rvalue_temp(Ty::U64, Rvalue::Cast(iv.clone(), Ty::U64));
        let back = self.rvalue_temp(Ty::F64, Rvalue::Cast(idx.clone(), Ty::F64));
        let whole = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, back, iv));
        let (yes, undef) = (self.new_block(), self.new_block());
        self.branch(whole, yes, undef);
        self.switch_to(yes);
        self.typed_element_into((data, ty, d), idx, out, undef);
        self.switch_to(undef);
        self.any_nothing_into(hir::Nothing::Undefined, out);
        self.ret_status(super::super::any_member::ST_OK);
    }

    /// Element `idx` (a `u64`) of the typed array class `d` held in `data`, boxed into `out`
    /// (`ST_OK`) when below its std class's length; else to `undef`.
    pub(in crate::lower) fn typed_element_into(
        &mut self,
        (data, ty, d): (vir::Local, TyId, DefId),
        idx: Operand,
        out: &Place,
        undef: vir::BlockId,
    ) {
        let std = self.reflect_typed_std(d);
        let len = self.reflect_typed_len(data, ty, std);
        let inside = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Lt, idx.clone(), len));
        let read = self.new_block();
        self.branch(inside, read, undef);
        self.switch_to(read);
        let obj = self.any_value_place(data, ty);
        let get = self.reflect_method(std, velt_common::std_key!(typed_array_get));
        let v = self.reflect_call(get, Operand::Copy(obj), vec![idx], Ty::F64);
        let f64_ = self.cx.intern(TyKind::Float(hir::FloatTy::F64));
        self.reflect_box(v, f64_, out, false);
        self.ret_status(super::super::any_member::ST_OK);
    }

    /// The std typed array class `d` is or extends (`Uint8Array`, …): the nearest class of std
    /// in its chain.
    pub(in crate::lower) fn reflect_typed_std(&self, d: DefId) -> DefId {
        let mut cur = Some(d);
        while let Some(c) = cur {
            let a = self.cx.adt_def(c);
            if a.name
                .starts_with(velt_common::std_modules::CANONICAL_PREFIX)
            {
                return c;
            }
            cur = match a.base.map(|b| self.cx.kind(b)) {
                Some(TyKind::Adt(b, _)) => Some(b),
                _ => None,
            };
        }
        super::super::ice("a typed array class with no std class")
    }

    /// The `length` of the typed array in the `any` slot `data`, by the std class `std`'s getter,
    /// as a `u64`.
    pub(in crate::lower) fn reflect_typed_len(
        &mut self,
        data: vir::Local,
        ty: TyId,
        std: DefId,
    ) -> Operand {
        let obj = self.any_value_place(data, ty);
        let length = self.reflect_method(std, "length");
        let n = self.reflect_call(length, Operand::Copy(obj), vec![], Ty::F64);
        self.rvalue_temp(Ty::U64, Rvalue::Cast(n, Ty::U64))
    }

    /// The method `name` of the std class `d`, or of its nearest base class that has one.
    fn reflect_method(&self, d: DefId, name: &str) -> DefId {
        self.find_method(d, name)
            .unwrap_or_else(|| super::super::ice(format_args!("a typed array without `{name}`")))
    }

    /// The method `name` of the class `d`, or of its nearest base class that has one.
    fn find_method(&self, d: DefId, name: &str) -> Option<DefId> {
        let mut cur = Some(d);
        while let Some(c) = cur {
            let a = self.cx.adt_def(c);
            let full = format!("{}.{name}", a.name);
            let found = self.cx.hir.all_defs().iter().position(|x| match x {
                hir::Def::Fn(f) => f.name == full && f.self_ty.is_some(),
                _ => false,
            });
            if let Some(i) = found {
                return Some(DefId(i as u32));
            }
            cur = match a.base.map(|b| self.cx.kind(b)) {
                Some(TyKind::Adt(b, _)) => Some(b),
                _ => None,
            };
        }
        None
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

/// `n` as a `u64` constant.
fn cint_u64(n: usize) -> Operand {
    super::super::cint(n as i128, Ty::U64)
}
