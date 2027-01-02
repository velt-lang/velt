//! `any` and `unknown` (issue #924; hir_encodings.md "any and unknown"): interface values of
//! the prelude's `any` / `unknown`, built by `ToDyn` with `Program::any_impl`. Their table is
//! the type descriptor of the value they hold: besides the hidden slots of every interface
//! table (drop, clone, format, share, transfer, class id) it has
//!
//! | slot | entry |
//! |---|---|
//! | 0 | the `typeof` tag (`TAG_*`, an integer, not an address), with [`TAG_ARRAY_BIT`] in an array's table (any_length.rs) |
//! | 1 | `AnyTruthy`: `(data: ptr) -> bool` |
//! | 2 | `AnySame`: `(a: ptr, b: ptr, mode: u8) -> bool`, `===` of two data pointers of this type; `mode` (`ANY_SAME_*`, any_eq.rs) asks for SameValueZero or SameValue, which only a C struct's content needs here |
//! | 3 | `AnyNumber`: `(data: ptr) -> f64`, JavaScript's `ToNumber` (booleans, numbers and strings; every type in a program with operators on `any`, any_number.rs) |
//! | 4 | `AnyHash`: `(data: ptr, secret: u64) -> u64`, a hash agreeing with SameValueZero (`Set` / `Map` keys: any_eq.rs); by a map's secret, where it is not 0, if the value has one of its own by it (glue/by_secret.rs) |
//! | 5..8 | member reads and calls (any_member.rs), when the program has them |
//! | 9..11 | member writes and `in` (any_set.rs, any_has.rs), when the program has them |
//! | 12 | the weak word (weak_object.rs), when `object` is a weak key |
//! | 13 | `AnyKeys` (any_keys.rs), when the program lists the keys of an `any` |
//! | 14 | the await slot of a promise's table (any_await.rs), with the executor loaded |
//! | 15 | `AnyDelete` (any_delete.rs), when the prelude deletes a property through `any` |
//! | 21 | `AnyGetNamed` (any_named_get.rs), of records alone |
//! | 18 | `AnyReflect` (any_reflect.rs), when the program reflects on `any` values (velt/reflect) |
//! | 20 | `AnyMember` (extra_members.rs), when converted objects keep extra keys |
//! | 21 | `AnyAccessor` (any_receiver.rs), when `Reflect` passes a receiver |
//! | 22 | the lengths of the names slot 21 has, an integer (any_receiver.rs) |
//!
//! Tables are built per concrete type and memoized, so two values of one type have the same
//! table: a checked conversion compares one pointer.

use velt_sema::hir::{self, TyId, TyKind};

use super::glue::{Glue, VtableKey};
use super::hook_calls::{self as hooks, ty, Construct, HookTy};
use super::operand::proj;
use super::{cint, Cx, FnLower, Work};
use crate::vir::{
    self, BinOp, Callee, Const, Operand, Place, Proj, Rvalue, Terminator, Ty, STR_AGG,
};

pub(super) const SLOT_TAG: i128 = 0;
pub(super) const SLOT_TRUTHY: i128 = 1;
pub(super) const SLOT_SAME: i128 = 2;
pub(super) const SLOT_NUMBER: i128 = 3;
pub(super) const SLOT_HASH: i128 = 4;

pub(super) const TAG_UNDEFINED: u64 = 0;
pub(super) const TAG_NULL: u64 = 1;
pub(super) const TAG_BOOLEAN: u64 = 2;
pub(super) const TAG_NUMBER: u64 = 3;
pub(super) const TAG_STRING: u64 = 4;
pub(super) const TAG_SYMBOL: u64 = 5;
pub(super) const TAG_FUNCTION: u64 = 6;
pub(super) const TAG_OBJECT: u64 = 7;

/// Set in the tag word of a `T[]`'s table besides `TAG_OBJECT` (any_length.rs); [`TAG_MASK`]
/// keeps the `typeof` tag.
pub(super) const TAG_ARRAY_BIT: u64 = 8;
/// A byte array (Buffer). Its table also has [`TAG_ARRAY_BIT`].
pub(super) const TAG_BUFFER_BIT: u64 = 16;
/// A function whose box a cycle collection looks into (weak_object.rs `traces_fn_box`).
pub(super) const TAG_FN_BOX_BIT: u64 = 32;
pub(super) const TAG_MASK: u64 = 7;

/// `typeof` text of each tag.
pub(super) const TYPEOF: [&str; 8] = [
    "undefined",
    "object",
    "boolean",
    "number",
    "string",
    "symbol",
    "function",
    "object",
];

/// What a value of each tag is called in a `TypeError`.
pub(super) const FOUND: [&str; 8] = [
    "undefined",
    "null",
    "a boolean",
    "a number",
    "a string",
    "a symbol",
    "a function",
    "an object",
];

impl Cx<'_> {
    /// Is `t` `any`, `unknown`, `object` or `Function`?
    pub(super) fn is_dynamic(&self, t: TyId) -> bool {
        let Some(i) = self.hir.any_impl() else {
            return false;
        };
        let any = self.hir.imp(i).iface;
        match self.raw_kind(t) {
            TyKind::Dyn(d, args) if args.is_empty() => {
                *d == any
                    || [self.hir.unknown(), self.hir.object(), self.hir.function()]
                        .contains(&Some(*d))
            }
            _ => false,
        }
    }

    /// Is `t` `any`, `unknown` or `object`, or an array, tuple, union or nullable type holding
    /// one (`Intrinsic::HoldsDynamic`): a type whose JavaScript text is the value's, not its
    /// static `ToString` (a `Function` is not written as a dynamic value's text)?
    pub(super) fn holds_dynamic(&mut self, t: TyId) -> bool {
        match self.raw_kind(t).clone() {
            TyKind::Dyn(d, _) if self.hir.function() == Some(d) => false,
            TyKind::Array(e) | TyKind::Option(e, _) => self.holds_dynamic(e),
            TyKind::Tuple(es) => es.iter().any(|e| self.holds_dynamic(*e)),
            TyKind::Adt(d, _) if matches!(self.hir.def(d), hir::Def::Enum(e) if e.is_union) => {
                let n = self.enum_def(d).variants.len() as u32;
                (0..n).any(|v| {
                    let member = self.variant_tys(t, v);
                    member.iter().any(|m| self.holds_dynamic(*m))
                })
            }
            _ => self.is_dynamic(t),
        }
    }

    /// [`Self::holds_dynamic`], or a class instance (`Intrinsic::HoldsDynamicOrClass`). A union
    /// (`"x" | "y"`, an `Adt` of an enum definition) is neither. A class instance inside `null` /
    /// `undefined` (`C | null`) is one too: as an `any`, the nothing is written as such (#5385).
    pub(super) fn holds_dynamic_or_class(&mut self, t: TyId) -> bool {
        let class = |d: &hir::Def| matches!(d, hir::Def::Adt(a) if a.kind == hir::AdtKind::Class);
        let mut core = t;
        while let TyKind::Option(e, _) = self.raw_kind(core) {
            core = *e;
        }
        self.holds_dynamic(t)
            || matches!(self.raw_kind(core), TyKind::Adt(d, _) if class(self.hir.def(*d)))
    }

    /// Is `t` `object` or `Function` (issue #926)?
    pub(super) fn is_narrow_dynamic(&self, t: TyId) -> bool {
        match self.raw_kind(t) {
            TyKind::Dyn(d, args) if args.is_empty() => {
                self.hir.any_impl().is_some()
                    && [self.hir.object(), self.hir.function()].contains(&Some(*d))
            }
            _ => false,
        }
    }

    /// Is `index` the implementation of `any` for every type?
    pub(super) fn is_any_impl(&self, index: u32) -> bool {
        self.hir.any_impl() == Some(index)
    }

    /// The `typeof` tag of a value of the concrete type `t` held by an `any`.
    pub(super) fn any_tag(&self, t: TyId) -> u64 {
        match self.raw_kind(t) {
            // Options are unpacked when boxed: an option is the dynamic `null` / `undefined`.
            TyKind::Option(_, n) if n.has_null() => TAG_NULL,
            TyKind::Option(..) | TyKind::Unit => TAG_UNDEFINED,
            TyKind::Bool => TAG_BOOLEAN,
            TyKind::Int(_) | TyKind::Float(_) => TAG_NUMBER,
            TyKind::Str => TAG_STRING,
            TyKind::Symbol => TAG_SYMBOL,
            TyKind::FnPtr { .. } | TyKind::Closure(_) => TAG_FUNCTION,
            TyKind::Adt(..) if self.is_function_object(t) => TAG_FUNCTION,
            TyKind::Literal(hir::LitValue::Str(_)) => TAG_STRING,
            TyKind::Literal(hir::LitValue::Bool(_)) => TAG_BOOLEAN,
            TyKind::Literal(_) => TAG_NUMBER,
            _ => TAG_OBJECT,
        }
    }

    /// The entry for the name slot of the table of implementation `index` for `ty` when values
    /// of its interface are converted to `any`: the `any` table of `ty`, so the conversion
    /// keeps the data pointer and swaps the table (`make_dyn_any`).
    pub(super) fn any_table_entry(&mut self, index: u32, ty: TyId) -> Option<Const> {
        let any = self.hir.any_impl()?;
        let iface = self.hir.imp(index).iface;
        if !self.boxing.dyn_to_any.contains(&iface) || self.is_dynamic(ty) {
            return None;
        }
        Some(Const::Static(self.vtable(VtableKey::Impl(any, ty))))
    }

    /// The descriptor entries of the `any` table of `ty` (module docs).
    pub(super) fn any_entries(&mut self, ty: TyId) -> Vec<(i128, Const)> {
        let mut e = vec![
            (
                SLOT_TRUTHY,
                Const::Func(self.func(Work::Glue(Glue::AnyTruthy, ty))),
            ),
            (
                SLOT_SAME,
                Const::Func(self.func(Work::Glue(Glue::AnySame, ty))),
            ),
            (
                SLOT_HASH,
                Const::Func(self.func(Work::Glue(Glue::AnyHash, ty))),
            ),
        ];
        // A string's entry is std's `Number(s)` (about 9,000 lines of IR with the number
        // parsing it reaches), so it is made, like other types' entries, only in a program that
        // may convert a string held as `any` to a number (`Boxing::any_number`, noted by
        // `any_to_number` and by loose `==` of primitives, any_eq.rs). The other readers of
        // `SLOT_NUMBER` (any_exact.rs, `any_numeric_body`, `any_key_number`, `===` of two
        // numbers) call it only on a value tagged as a number. Booleans' and numbers' entries
        // are a few instructions.
        if self.boxing.any_number.get()
            || matches!(
                self.raw_kind(ty),
                TyKind::Bool | TyKind::Int(_) | TyKind::Float(_)
            )
        {
            e.push((
                SLOT_NUMBER,
                Const::Func(self.func(Work::Glue(Glue::AnyNumber, ty))),
            ));
        }
        e.extend(self.any_member_entries(ty));
        if self.boxing.any_keys.get() {
            let f = Const::Func(self.func(Work::Glue(Glue::AnyKeys, ty)));
            e.push((super::any_keys::SLOT_KEYS, f));
        }
        if self.boxing.any_try_writes.get() {
            let f = Const::Func(self.func(Work::Glue(Glue::AnyTrySet, ty)));
            e.push((super::any_try_set::SLOT_TRY_SET, f));
        }
        if self.boxing.any_reflect.get() {
            let f = Const::Func(self.func(Work::Glue(Glue::AnyReflect, ty)));
            e.push((super::any_reflect::SLOT_REFLECT, f));
        }
        e.extend(self.any_await_entry(ty));
        e.extend(self.accessor_entry(ty));
        e
    }
}

impl FnLower<'_, '_> {
    /// The value of concrete type `ty` an `any`'s data pointer `data` stands for.
    pub(super) fn any_value_place(&mut self, data: vir::Local, ty: TyId) -> Place {
        if self.cx.is_class(ty) || self.cx.boxed(ty) {
            Place::local(data)
        } else {
            self.deref_param(data, ty)
        }
    }

    pub(super) fn any_truthy_body(&mut self, data: vir::Local, ty: TyId) {
        let p = self.any_value_place(data, ty);
        let out = Place::local(self.temp(Ty::Bool));
        self.truthy_into(&out, &p, ty);
        self.terminate(Terminator::Return(Operand::Copy(out)));
    }

    pub(super) fn any_same_body(
        &mut self,
        a: vir::Local,
        b: vir::Local,
        mode: vir::Local,
        ty: TyId,
    ) {
        let r = if self.cx.c_struct(ty) {
            self.any_c_struct_same(a, b, mode, ty)
        } else if self.cx.value_struct(ty) {
            // A `struct` value has no identity (#641): each conversion boxes a copy, compared
            // by content.
            self.data_bits_eq(a, b, ty)
        } else if let Some(v) = self.any_bigint_same(a, b, ty) {
            v
        } else if let Some(v) = self.any_prototype_same(a, b, ty) {
            v
        } else if let Some(v) = self.this_fn_same(a, b, ty) {
            // Two reads of one literal's method (literal_method.rs).
            v
        } else if self.cx.is_class(ty) || self.cx.boxed(ty) {
            let (x, y) = (
                Operand::Copy(Place::local(a)),
                Operand::Copy(Place::local(b)),
            );
            self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, x, y))
        } else if matches!(self.cx.kind(ty), TyKind::Option(..) | TyKind::Unit) {
            Operand::Const(Const::Bool(true), Ty::Bool)
        } else if let Some(h) = self.half_of(ty) {
            // An `f16`/`bf16` by value (#2049): `-0` is `0`, NaN is not itself.
            let (pa, pb) = (self.deref_param(a, ty), self.deref_param(b, ty));
            let x = self.widen_half(Operand::Copy(pa), h);
            let y = self.widen_half(Operand::Copy(pb), h);
            self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, x, y))
        } else if matches!(
            self.cx.kind(ty),
            TyKind::Bool | TyKind::Int(_) | TyKind::Float(_) | TyKind::Symbol
        ) {
            let (pa, pb) = (self.deref_param(a, ty), self.deref_param(b, ty));
            let (x, y) = (Operand::Copy(pa), Operand::Copy(pb));
            self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, x, y))
        } else if matches!(self.cx.kind(ty), TyKind::Str) {
            self.str_eq(
                Operand::Copy(Place::local(a)),
                Operand::Copy(Place::local(b)),
            )
        } else if self.cx.is_fn_or_dyn(ty) {
            // A function value boxed twice is the same function: its code and environment.
            let (pa, pb) = (self.deref_param(a, ty), self.deref_param(b, ty));
            self.ref_identity(&pa, &pb, ty)
        } else if self.cx.is_object(ty) {
            // An object stored in the box itself: the same box.
            let (x, y) = (
                Operand::Copy(Place::local(a)),
                Operand::Copy(Place::local(b)),
            );
            self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, x, y))
        } else {
            let f = self.cx.func(Work::Glue(Glue::Same, ty));
            let out = Place::local(self.temp(Ty::Bool));
            let args = vec![
                Operand::Copy(Place::local(a)),
                Operand::Copy(Place::local(b)),
            ];
            self.call(Callee::Func(f), args, Some(out.clone()), false);
            Operand::Copy(out)
        };
        self.terminate(Terminator::Return(r));
    }

    pub(super) fn any_number_body(&mut self, data: vir::Local, ty: TyId) {
        let p = self.any_value_place(data, ty);
        let v = Operand::Copy(p.clone());
        let r = match self.cx.kind(ty) {
            TyKind::Str => {
                let a = self.addr(p);
                hooks::str_to_number(self, Construct::DynamicNumber, ty::Str::arg(a))
                    .emit(self)
                    .op()
            }
            TyKind::Bool => {
                let n = self.rvalue_temp(Ty::U8, Rvalue::Cast(v, Ty::U8));
                self.rvalue_temp(Ty::F64, Rvalue::Cast(n, Ty::F64))
            }
            // The other types have the slot only in a program with operators on `any`
            // (`Boxing::any_number`, any_number.rs).
            k if !matches!(k, TyKind::Int(_) | TyKind::Float(_)) => {
                return self.any_number_other(ty)
            }
            // A float (an `f16`/`bf16` widened from its bits) or an integer.
            TyKind::Float(_) => self.float_as_f64(v, ty),
            _ => {
                let from = self.cx.ty(ty);
                self.cast_to(v, from, Ty::F64)
            }
        };
        self.terminate(Terminator::Return(r));
    }

    /// `ToDyn` of the interface value `v` (type `cty`, not dynamic) to `any` (`ty`): the value
    /// it holds with the `any` table of its concrete type, which the interface table keeps in
    /// its name slot (`Cx::any_table_entry`), so identity, `instanceof` and checked
    /// conversions see the object itself. A table built before the conversion was known has
    /// none: the interface value is boxed as it is.
    pub(super) fn make_dyn_any(&mut self, v: Operand, cty: TyId, ty: TyId) -> Operand {
        let TyKind::Dyn(iface, _) = self.cx.kind(cty) else {
            super::ice("interface conversion of a non-interface value")
        };
        self.cx.note_dyn_to_any(iface);
        let p = self.place_of(v, cty);
        // The object an adapter wraps, not the adapter (adapters.rs): Node has only the one.
        let p = self.owned_unwrapped(p, cty);
        let data = Operand::Copy(proj(&p, Proj::Field(0)));
        let table = Operand::Copy(proj(&p, Proj::Field(1)));
        let at = self.dispatch(table, super::glue::SLOT_NAME);
        let (d_out, t_out) = (self.temp(Ty::Ptr), self.temp(Ty::Ptr));
        let has = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Ne, at.clone(), cint(0, Ty::Ptr)),
        );
        let (yes, no, done) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(has, yes, no);
        self.switch_to(yes);
        // A tagged proxy (proxy_typed.rs) is the `Proxy` object with its own table, as a class
        // value's is (#5062): one object to `===` however it was typed.
        let (data, at) = match self.cx.has_proxies() {
            true => self.proxy_any_parts(data, at),
            false => (data, at),
        };
        self.assign(Place::local(d_out), Rvalue::Use(data));
        self.assign(Place::local(t_out), Rvalue::Use(at));
        self.goto(done);
        self.switch_to(no);
        let vt = self.cx.ty(cty);
        let b = self.alloc(vt);
        let bp = self.operand_place(b.clone(), Ty::Ptr);
        self.store(proj(&bp, Proj::Deref(vt)), Operand::Copy(p));
        let imp = self.cx.hir.any_impl().unwrap_or(0);
        let own = self.vtable_addr(VtableKey::Impl(imp, cty));
        self.assign(Place::local(d_out), Rvalue::Use(b));
        self.assign(Place::local(t_out), Rvalue::Use(own));
        self.goto(done);
        self.switch_to(done);
        let ops = vec![
            Operand::Copy(Place::local(d_out)),
            Operand::Copy(Place::local(t_out)),
        ];
        self.build_agg(ty, ops)
    }

    /// The `(data, descriptor)` of the `any` operand `v`.
    pub(super) fn any_parts(&mut self, v: Operand, ty: TyId) -> (Operand, Operand) {
        let p = self.place_of(v, ty);
        let part = |i| Operand::Copy(proj(&p, Proj::Field(i)));
        (part(0), part(1))
    }

    /// The `typeof` tag of descriptor `desc` (its tag word without the bits above it).
    pub(super) fn any_tag_of(&mut self, desc: Operand) -> Operand {
        let word = self.any_tag_word(desc);
        let mask = cint(TAG_MASK as i128, Ty::U64);
        self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::BitAnd, word, mask))
    }

    /// The tag word of descriptor `desc`, as its table holds it.
    pub(super) fn any_tag_word(&mut self, desc: Operand) -> Operand {
        let off = cint(8 * (SLOT_TAG + super::glue::vtable::HIDDEN), Ty::U64);
        let p = self.rvalue_temp(Ty::Ptr, Rvalue::Binary(BinOp::PtrAdd, desc, off));
        let pp = self.operand_place(p, Ty::Ptr);
        self.rvalue_temp(
            Ty::U64,
            Rvalue::Use(Operand::Copy(proj(&pp, Proj::Deref(Ty::U64)))),
        )
    }

    /// Call descriptor slot `slot` of `desc` with `args`.
    pub(super) fn any_slot_call(
        &mut self,
        desc: Operand,
        slot: i128,
        args: Vec<Operand>,
        ret: Ty,
    ) -> Operand {
        let f = self.dispatch(desc, slot);
        let params = vec![Ty::Ptr; args.len()];
        let out = Place::local(self.temp(ret));
        let callee = Callee::ptr(f, params, ret);
        self.call(callee, args, Some(out.clone()), false);
        Operand::Copy(out)
    }

    /// Does the `any` at `p` hold anything but `undefined`?
    pub(super) fn any_defined(&mut self, p: &Place) -> Operand {
        let desc = Operand::Copy(proj(p, Proj::Field(1)));
        let tag = self.any_tag_of(desc);
        let undef = cint(TAG_UNDEFINED as i128, Ty::U64);
        self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Ne, tag, undef))
    }

    /// Does the `any` at `p` hold a string?
    pub(super) fn any_holds_str(&mut self, p: &Place) -> Operand {
        let desc = Operand::Copy(proj(p, Proj::Field(1)));
        let imp = self.cx.hir.any_impl().unwrap_or(0);
        let str_ty = self.cx.str_ty();
        let want = self.vtable_addr(VtableKey::Impl(imp, str_ty));
        self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, desc, want))
    }

    /// `typeof x`.
    pub(super) fn any_typeof(&mut self, a: &hir::Expr) -> Operand {
        if let Some(tag) = self.typeof_folded(a) {
            return tag;
        }
        let t = self.sub(a.ty);
        let v = self.expr(a);
        let (data, desc) = self.any_parts(v, t);
        let tag = self.any_tag_of(desc.clone());
        let out = Place::local(self.temp(Ty::Agg(STR_AGG)));
        let done = self.new_block();
        let blocks: Vec<_> = (0..TYPEOF.len()).map(|_| self.new_block()).collect();
        let cases = blocks
            .iter()
            .enumerate()
            .map(|(k, b)| (k as i128, *b))
            .collect();
        self.terminate(Terminator::Switch {
            value: tag,
            cases,
            default: blocks[TAG_OBJECT as usize],
        });
        for (k, b) in blocks.into_iter().enumerate() {
            self.switch_to(b);
            if k == TAG_OBJECT as usize {
                // A proxy of a function is one (proxy_apply.rs).
                self.proxy_typeof((data.clone(), desc.clone()), &out, done);
                self.bigint_typeof(desc.clone(), &out, done);
            }
            let s = self.str_lit(TYPEOF[k]);
            self.assign(out.clone(), Rvalue::Use(s));
            self.goto(done);
        }
        self.switch_to(done);
        Operand::Copy(out)
    }

    /// Truthiness of an `any`.
    pub(super) fn any_truthy(&mut self, a: &hir::Expr) -> Operand {
        let t = self.sub(a.ty);
        let v = self.expr(a);
        let (data, desc) = self.any_parts(v, t);
        self.any_slot_call(desc, SLOT_TRUTHY, vec![data], Ty::Bool)
    }

    /// `AnyTo`: the value of type `ty` the owned `any` `a` holds, or a `TypeError`.
    pub(super) fn any_to(&mut self, a: &hir::Expr, ty: TyId) -> Operand {
        let from = self.sub(a.ty);
        let written = ty;
        let ty = self.sub(ty);
        if self.cx.mentions_ph(ty) {
            return self.shape_any_to(a, ty);
        }
        if let super::any_cast_lacks::CastLack::Fill(src, getters) = self.cast_lack(a, written, ty)
        {
            return self.any_to_filled(a, (src, &getters), ty);
        }
        // A tuple converted to a tuple type through `any` (sema's `dynamic_tuple_view`): its
        // type is boxed, so the `any` holds the tuple itself, which the view writes back to.
        if let (TyKind::Tuple(_), hir::ExprKind::ToDyn { expr, .. }) = (self.cx.kind(ty), &a.kind) {
            let src = self.sub(expr.ty);
            self.cx.note_tuple_view_source(src);
        }
        self.note_proxy_as(a, ty);
        self.note_array_view_of_tuple(a, ty);
        self.note_nothing_iface(a, ty);
        if let Some(v) = self.any_length_read(a, ty) {
            return v;
        }
        if let Some(v) = self.unboxed_own(a, ty) {
            return v;
        }
        if let Some(v) = self.any_to_borrowed(a, ty) {
            return v;
        }
        let v = match self.take_element(a, ty) {
            Some(v) => v,
            None => self.consume(a),
        };
        if self.dead() {
            let vt = self.cx.ty(ty);
            return self.zero_value(vt);
        }
        if matches!(self.cx.kind(ty), TyKind::Never) {
            return self.any_to_never(v, from, ty, written);
        }
        if matches!(self.cx.kind(ty), TyKind::Unit) {
            return self.any_to_void(v, from);
        }
        if self.cx.is_dynamic(ty) {
            if self.is_object_ty(ty) && !self.cx.is_narrow_dynamic(from) {
                // `any` / `unknown` to `object` (issue #926): a primitive is a `TypeError`;
                // `null` and `undefined` are what `object | null` holds.
                self.cx.note_to_object(None);
                let fvt = self.cx.ty(from);
                let p = Place::local(self.copy_to_temp(v, fvt));
                self.check_not_primitive(&p, ty);
                return self.own_value(Operand::Copy(p), ty);
            }
            return self.own_value(v, ty);
        }
        let fvt = self.cx.ty(from);
        let p = Place::local(self.copy_to_temp(v, fvt));
        // `args[k] as T` of `push` and its like (std/lang/hooks/any_array_methods.velt).
        if !self.user_body && matches!(self.cx.raw_kind(written), TyKind::Param(_)) {
            self.stop_unless_nothing(&p, from, ty);
        }
        let r = self.any_unbox_at(&p, from, ty, a.span);
        let r = self.argument_kept(r, from, ty);
        self.own_value(r, ty)
    }

    /// Does a value of the concrete type `t` need unpacking or checking on its way into
    /// `object` (issue #926: `x as object` of an unbounded `T`)? Options, unions, primitives,
    /// literal and enum types, `void`, and `any` / `unknown`, which may hold a primitive.
    pub(super) fn object_unpacks(&self, t: TyId) -> bool {
        match self.cx.kind(t) {
            TyKind::Option(..)
            | TyKind::Unit
            | TyKind::Bool
            | TyKind::Int(_)
            | TyKind::Float(_)
            | TyKind::Str
            | TyKind::Symbol
            | TyKind::Literal(_) => true,
            TyKind::Dyn(..) => self.cx.is_dynamic(t) && !self.cx.is_narrow_dynamic(t),
            _ => self.is_enum(t),
        }
    }

    /// The owned value `v` of the concrete type `t` as the `object` `ty`: an option holds its
    /// payload or the dynamic `null` / `undefined`, a union the member it holds; a primitive
    /// (in an `any`, or a member) stops with a `TypeError`, as `x as object` of an `unknown`.
    pub(super) fn object_unpack(&mut self, v: Operand, t: TyId, ty: TyId) -> Operand {
        let vt = self.cx.ty(ty);
        let out = Place::local(self.temp(vt));
        // Assigned on every path: a union's switch has a default edge.
        let zero = self.zero_value(vt);
        self.assign(out.clone(), Rvalue::Use(zero));
        self.object_into(v, t, ty, &out);
        self.own_value(Operand::Copy(out), ty)
    }

    fn object_into(&mut self, v: Operand, t: TyId, ty: TyId, out: &Place) {
        if self.dead() {
            return;
        }
        if matches!(self.cx.kind(t), TyKind::Dyn(..)) {
            self.cx.note_to_object(None);
        }
        match self.cx.kind(t) {
            TyKind::Dyn(..) if self.cx.is_dynamic(t) => {
                self.assign(out.clone(), Rvalue::Use(v));
                if !self.cx.is_narrow_dynamic(t) {
                    self.check_not_primitive(out, ty);
                }
            }
            TyKind::Dyn(..) => {
                let o = self.make_dyn_any(v, t, ty);
                self.move_into(o, out);
            }
            TyKind::Unit => self.any_nothing_into(hir::Nothing::Undefined, out),
            TyKind::Never => self.terminate(Terminator::Unreachable),
            TyKind::Option(inner, n) => {
                let vt = self.cx.ty(t);
                let p = Place::local(self.copy_to_temp(v, vt));
                let some = self.option_is_some(&p, t);
                let (yes, no, done) = (self.new_block(), self.new_block(), self.new_block());
                self.branch(some, yes, no);
                self.switch_to(yes);
                let pp = self.some_payload(&p, t);
                self.object_into(Operand::Copy(pp), inner, ty, out);
                self.goto(done);
                self.switch_to(no);
                self.any_nothing_into(n, out);
                self.goto(done);
                self.switch_to(done);
            }
            _ if self.is_enum(t) && self.union_payloads(t) => {
                let vt = self.cx.ty(t);
                let p = Place::local(self.copy_to_temp(v, vt));
                let after = self.when_undefined(&p, t, |lw| {
                    lw.any_nothing_into(hir::Nothing::Undefined, out)
                });
                self.for_each_variant_total(&p, t, |lw, k, parts| match parts.as_slice() {
                    [(pp, pt)] => lw.object_into(Operand::Copy(pp.clone()), *pt, ty, out),
                    _ => match lw.variant_literal(t, k) {
                        Some(l) => {
                            let lt = lw.cx.intern(TyKind::Literal(l));
                            lw.not_object_error(lt, ty);
                        }
                        None => lw.any_nothing_into(hir::Nothing::Undefined, out),
                    },
                });
                self.unset_join(after);
            }
            _ if self.object_unpacks(t) => self.not_object_error(t, ty),
            _ => {
                let o = self.object_leaf(v, t, ty);
                self.move_into(o, out);
            }
        }
    }

    /// Store the owned temporary `o` into `out`, which takes over its ownership.
    pub(super) fn move_into(&mut self, o: Operand, out: &Place) {
        if let Operand::Copy(p) = &o {
            self.take_temp(p);
        }
        self.assign(out.clone(), Rvalue::Use(o));
    }

    /// Does the enum type `t` hold payloads (a union, not a C-like or string enum)?
    fn union_payloads(&mut self, t: TyId) -> bool {
        let TyKind::Adt(d, _) = self.cx.kind(t) else {
            return false;
        };
        let n = self.cx.enum_def(d).variants.len() as u32;
        (0..n).any(|k| !self.cx.variant_tys(t, k).is_empty())
    }

    /// Stop with the `TypeError` of a value of the primitive type `t` converted to `object`.
    fn not_object_error(&mut self, t: TyId, ty: TyId) {
        let tag = match self.enum_strings(t) {
            Some(_) => TAG_STRING,
            None if self.is_enum(t) => TAG_NUMBER,
            None => self.cx.any_tag(t),
        };
        let msg = format!(
            "{}the value is not an {} (it is {})",
            self.any_context_words(),
            self.any_target_name(ty),
            FOUND[tag as usize]
        );
        self.cast_failed(&msg);
        let next = self.new_block();
        self.switch_to(next);
    }

    /// An object value of the concrete type `t` as the `object` `ty`, as `make_dyn` boxes it.
    fn object_leaf(&mut self, v: Operand, t: TyId, ty: TyId) -> Operand {
        self.cx.note_dyn_identity(ty, t);
        self.cx.note_to_object(Some(t));
        let data = if self.cx.is_class(t) || self.cx.boxed(t) {
            v
        } else {
            self.dyn_box_new(v, t)
        };
        let imp = self.cx.hir.any_impl().unwrap_or(0);
        let table = self.vtable_addr(VtableKey::Impl(imp, t));
        self.build_agg(ty, vec![data, table])
    }

    pub(super) fn any_unbox(&mut self, p: &Place, from: TyId, ty: TyId) -> Operand {
        if self.cx.is_dynamic(ty) {
            // The payload of an `any | null`: the value itself.
            return Operand::Copy(p.clone());
        }
        if self.cx.is_union(ty) {
            return self.any_unbox_union(p, from, ty);
        }
        if let TyKind::Literal(l) = self.cx.kind(ty) {
            return self.any_unbox_literal(p, from, ty, &l);
        }
        // A C-like or string enum is boxed as its member's number or string (any_enum.rs).
        if let Some(d) = self.any_unboxes_enum(ty) {
            return self.any_unbox_enum(p, from, ty, d);
        }
        let vt = self.cx.ty(ty);
        if vt == Ty::Unit {
            // A `void` (a field of `{ value: T }` at `T = void`): nothing to keep.
            self.drop_glue(p.clone(), from);
            return super::unit();
        }
        let out = Place::local(self.temp(vt));
        let desc = Operand::Copy(proj(p, Proj::Field(1)));
        if let TyKind::Option(inner, n) = self.cx.kind(ty) {
            // `null` / `undefined` give the nothing (their box is dropped), anything else is
            // checked as the payload. On `T | null | undefined` (an option of a `T | null`),
            // only the outer option's own nothing gives its nothing: the other one is the
            // payload's (`null` is `Some(None)`).
            let done = self.new_block();
            let tag = self.any_tag_of(desc.clone());
            // A two-state option takes only its own nothing too: the other one is checked as
            // the payload, which rejects it with a `TypeError` (`undefined` is not a
            // `number | null`), as Node keeps it.
            let nil = if n != hir::Nothing::Both {
                let own = if n.has_null() {
                    TAG_NULL
                } else {
                    TAG_UNDEFINED
                };
                let own = cint(own as i128, Ty::U64);
                self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, tag, own))
            } else {
                let one = cint(TAG_NULL as i128, Ty::U64);
                self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Le, tag, one))
            };
            let (nil_bb, some_bb) = (self.new_block(), self.new_block());
            self.branch(nil, nil_bb, some_bb);
            self.switch_to(nil_bb);
            self.drop_glue(p.clone(), from);
            let none = self.none_value(ty);
            self.assign(out.clone(), Rvalue::Use(none));
            self.goto(done);
            self.switch_to(some_bb);
            let v = self.any_unbox(p, from, inner);
            // Moved straight into `out`: a temporary registered for a drop here would be
            // dropped on the `null` path too (where it was never written) and drop the value
            // a second time on this one.
            let some = match vt {
                Ty::Ptr => self.unboxed_some(v, inner, ty),
                Ty::Bool => Operand::Const(Const::Bool(true), Ty::Bool),
                Ty::Agg(a) => self.rvalue_temp(
                    vt,
                    Rvalue::Aggregate(a, vec![Operand::Const(Const::Bool(true), Ty::Bool), v]),
                ),
                t => super::ice(format_args!("option of type {t:?}")),
            };
            self.assign(out.clone(), Rvalue::Use(some));
            self.goto(done);
            self.switch_to(done);
            return Operand::Copy(out);
        }
        let (ok_bb, bad_bb, done) = (self.new_block(), self.new_block(), self.new_block());
        let ok = self.any_holds_own(p, from, ty);
        self.branch(ok, ok_bb, bad_bb);
        self.switch_to(ok_bb);
        let v = self.any_take_own(p, ty);
        self.assign(out.clone(), Rvalue::Use(v));
        self.goto(done);
        self.switch_to(bad_bb);
        // A generator of another error type (any_generator.rs).
        self.any_to_generator(p, ty, &out, done);
        self.any_string_fill(p, from, ty, &out, done);
        // Every other way the value converts, or the `TypeError` (any_unbox_slow.rs).
        self.any_unbox_rest(p, from, ty, &out, done);
        self.switch_to(done);
        Operand::Copy(out)
    }
}
