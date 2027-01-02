//! Value construction: struct/anon/class literals, `new C(args)`, enum variants,
//! tuples, `Some` wrapping, interface values (`ToDyn`) and `shared(x)` boxes. Every constructed
//! value that owns resources is registered as an owned temporary.

use velt_sema::hir::{self, TyId, TyKind};

use super::field_absent::is_field_absent;
use super::operand::proj;
use super::{cint, ice, unit, FnLower, VtableKey};
use crate::vir::{Const, Operand, Place, Proj, Rvalue, Stmt, Ty};

/// From how many absent fields on a literal is made of zeros (`sparse_literal`), in a debug build
/// and in one that is optimized: there each absent field written by itself is one the optimizer
/// knows to hold nothing, so that it leaves the field's drop out, and a small object altogether.
const SPARSE_FIELDS: usize = 16;
const SPARSE_FIELDS_OPT: usize = 100;

/// Where a literal is and what it says of the objects it is made from (`AdtLit::spread`).
pub(super) type LitAt<'e> = (velt_common::Span, Option<&'e hir::spread_lit::SpreadLit>);

impl FnLower<'_, '_> {
    /// `at`: the literal's span, which `hir::Program::literal_orders` gives the order it writes
    /// its keys in by (key_order_word.rs), and its `SpreadLit`, whose sources a spread's plan reads.
    pub(super) fn adt_lit(
        &mut self,
        ty: TyId,
        fields: &[hir::Expr],
        (at, spread): LitAt,
    ) -> Operand {
        let framed = std::mem::take(&mut self.framed);
        let ty = self.sub(ty);
        if self.cx.is_class(ty) {
            let obj = self.alloc_object(ty);
            for (i, f) in fields.iter().enumerate() {
                let v = self.consume(f);
                let p = self.field_place(&obj, ty, i as u32);
                match self.cx.weak_field(ty, i as u32) {
                    // Its slot (weak_fields.rs); the new object's field holds 0.
                    Some(read) => self.weak_store(p, v, read),
                    None => self.store(p, v),
                }
            }
            // An object literal whose methods use `this`: no key its type lacks yet.
            if let Some(slot) = self.extras_place(&obj, ty) {
                self.store(slot, cint(0, Ty::Ptr));
            }
            return Operand::Copy(obj);
        }
        if !framed {
            self.cycle_safepoint_literal(ty);
        }
        // `new Atomic<string>(s)`: the box holding `s` (atomic_str.rs).
        if let TyKind::Adt(d, args) = self.cx.kind(ty) {
            if args.len() == 1
                && matches!(self.cx.kind(args[0]), TyKind::Str)
                && super::atomic::is_atomic(self.cx, d)
            {
                let v = self.consume(&fields[0]);
                let b = self.box_str(v);
                return self.build_agg(ty, vec![b]);
            }
        }
        // A spread literal of a type whose objects each carry their own key order, or an object
        // made of another one: its word, from its sources', read before the fields move them
        // (spread_word.rs).
        let copied = spread.is_some_and(|s| s.copied.is_some());
        let word = match self.cx.order_slot(ty) {
            Some(_) => self.made_word(at, spread, fields, ty),
            None => None,
        };
        // The keys the objects spread here have and the new one's type lacks (extra_spread.rs).
        let kept = spread.filter(|s| !s.kept.is_empty());
        let late = kept.is_some_and(|s| s.quiet);
        let (extras, kept_word) = match kept {
            Some(s) if late => (None, self.spread_kept_word(s, ty)),
            _ => (self.spread_extras(kept, ty), None),
        };
        // The new object's from here on: a throw in a field's value drops them.
        let owned = match (&extras, self.cx.extras_ty()) {
            (Some(Operand::Copy(p)), Some(t)) => {
                self.own_place(p.clone(), t);
                Some(p.clone())
            }
            _ => None,
        };
        // A `presence` field given `FieldAbsent` is `null` with its flag clear; any other value
        // sets the flag (the flags are stored after the fields, `Cx::presence_slot`).
        let sparse = self.sparse_literal(ty, fields);
        let mut ops = match self.unread_set_fn(ty) {
            true => {
                let mut ops = self.consume_each(&fields[..fields.len() - 1]);
                ops.push(unit());
                ops
            }
            false => self.consume_parts(fields, sparse),
        };
        if let Some(p) = owned {
            self.take_temp(&p);
        }
        for (i, f) in fields.iter().enumerate() {
            if self.cx.presence_slot(ty, i as u32).is_some() {
                let absent = matches!(
                    f.kind,
                    hir::ExprKind::Call {
                        callee: hir::Callee::Intrinsic(hir::Intrinsic::FieldAbsent),
                        ..
                    }
                );
                ops.push(Operand::Const(Const::Bool(!absent), Ty::Bool));
            }
        }
        // The order this literal writes its keys in, when each object of its type has its own.
        let written = self.cx.literal_order(at).filter(|_| !copied);
        if let Some(w) = word.or_else(|| self.order_operand(ty, written.as_deref())) {
            ops.push(w);
        }
        // A literal has no other keys its type lacks (extra_keys.rs).
        let made = extras.is_some();
        ops.extend(extras.or_else(|| self.no_extras(ty)));
        self.framed = framed;
        let v = self.build_agg(ty, ops);
        match kept {
            Some(s) if late && s.finished_later => {
                self.spreads_late.push((at, s.clone(), kept_word))
            }
            Some(s) if s.finished_later => {}
            Some(s) if late => self.spread_finish(&v, (s, kept_word), fields.len(), ty),
            Some(s) if made => self.spread_claims(&v, s, fields.len(), ty),
            _ => {}
        }
        v
    }

    /// Does a literal of object type `ty` leave so many of its fields absent that it is made of
    /// zeros, all its absent fields and their flags are, and only the others written? The
    /// elements of an array of objects of `n` shapes have the fields of all of them, so written
    /// one by one the array was `n * n` statements.
    fn sparse_literal(&mut self, ty: TyId, fields: &[hir::Expr]) -> bool {
        let from = match self.cx.calls_for_size() {
            true => SPARSE_FIELDS,
            false => SPARSE_FIELDS_OPT,
        };
        if fields.iter().filter(|f| is_field_absent(f)).count() < from {
            return false;
        }
        // An absent `a?: any` holds the dynamic `undefined`, which is no zero.
        let tys = self.cx.adt_field_tys(ty);
        let mut absent = (fields.iter().zip(tys)).filter(|(f, _)| is_field_absent(f));
        absent.all(|(_, t)| !self.cx.is_dynamic(t)) && !self.unread_set_fn(ty)
    }

    /// The new aggregate `a` at `p` with the fields `ops`, a unit one being zero.
    fn sparse_agg(&mut self, p: &Place, a: crate::vir::AggId, ops: Vec<Operand>) {
        self.zero_slot(p, Ty::Agg(a));
        for (i, op) in ops.into_iter().enumerate() {
            let zero = match &op {
                Operand::Const(Const::Int(n), _) => *n == 0,
                op => matches!(op, Operand::Const(Const::Unit | Const::Bool(false), _)),
            };
            if !zero {
                self.assign(proj(p, Proj::Field(i as u32)), Rvalue::Use(op));
            }
        }
    }

    pub(super) fn tuple(&mut self, es: &[hir::Expr], ty: TyId) -> Operand {
        let ty = self.sub(ty);
        let ops = self.consume_each(es);
        self.build_agg(ty, ops)
    }

    /// Aggregate value of concrete type `ty` from owned field operands (registered as a temp).
    pub(super) fn build_agg(&mut self, ty: TyId, ops: Vec<Operand>) -> Operand {
        let Ty::Agg(a) = (match self.cx.boxed(ty) {
            true => self.cx.payload_ty(ty),
            false => self.cx.ty(ty),
        }) else {
            ice("aggregate literal of a non-aggregate type")
        };
        let framed = std::mem::take(&mut self.framed);
        if self.dead() {
            return unit();
        }
        // An object of a type whose objects each carry their own key order, built without one
        // (a spread): its keys in declaration order (key_order_word.rs). The fills from an
        // `any` build theirs with [`Self::filled_object`].
        let mut ops = ops;
        let parts = self.cx.part_types(ty).len();
        let extras = self.cx.extras_slot(ty).is_some();
        let before_extras = parts - usize::from(extras);
        if self.cx.order_slot(ty).is_some() && ops.len() + 1 == before_extras {
            let w = self.order_operand(ty, None).unwrap_or_else(unit);
            ops.push(w);
        }
        // Nor the keys its type lacks (extra_keys.rs).
        if extras && ops.len() == before_extras {
            ops.extend(self.no_extras(ty));
        }
        let ops = self.stored_fields(ty, ops);
        let sparse = (ops.iter()).any(|o| matches!(o, Operand::Const(Const::Unit, _)));
        if framed && self.cx.boxed(ty) {
            self.cx.note_made(ty);
            return self.frame_box(ty, a, |lw, at| match sparse {
                true => lw.sparse_agg(at, a, ops),
                false => lw.assign(at.clone(), Rvalue::Aggregate(a, ops)),
            });
        }
        // A debug build makes it where it stays: one of each literal on the stack is a frame of
        // megabytes for an array of a thousand shapes. The optimizer takes one on the stack apart,
        // and writes only what is read of it.
        if sparse && self.cx.boxed(ty) && self.cx.calls_for_size() {
            self.cx.note_made(ty);
            let p = self.counted_alloc_of(Ty::Agg(a), ty);
            let at = self.operand_place(p.clone(), Ty::Ptr);
            self.sparse_agg(&proj(&at, Proj::Deref(Ty::Agg(a))), a, ops);
            return self.own_value(p, ty);
        }
        let t = self.temp(Ty::Agg(a));
        match sparse {
            true => self.sparse_agg(&Place::local(t), a, ops),
            false => self.assign(Place::local(t), Rvalue::Aggregate(a, ops)),
        }
        if self.cx.boxed(ty) {
            let v = self.box_value(Operand::Copy(Place::local(t)), ty);
            return self.own_value(v, ty);
        }
        self.own_temp(t, ty);
        Operand::Copy(Place::local(t))
    }

    /// The value (boxed when `ty`'s objects are) of an object of `ty` filled from an `any`
    /// (any_object_fill.rs, any_record.rs), from its stored operands in its aggregate's order:
    /// the stored fields', the presence flags and, when `ty`'s objects each carry their own key
    /// order, the order word; not registered as a temporary.
    pub(super) fn filled_object(&mut self, ty: TyId, ops: Vec<Operand>) -> Operand {
        let Ty::Agg(a) = (match self.cx.boxed(ty) {
            true => self.cx.payload_ty(ty),
            false => self.cx.ty(ty),
        }) else {
            ice("an object type that is no aggregate")
        };
        if let Some(slot) = self.cx.order_slot(ty) {
            if ops.len() < slot as usize + 1 {
                ice("an object of a type with per-object key order filled without its word")
            }
        }
        if let Some(slot) = self.cx.extras_slot(ty) {
            if ops.len() != slot as usize + 1 {
                ice("an object of a type that keeps extra keys filled without them")
            }
        }
        let t = self.temp(Ty::Agg(a));
        self.assign(Place::local(t), Rvalue::Aggregate(a, ops));
        match self.cx.boxed(ty) {
            true => self.box_value(Operand::Copy(Place::local(t)), ty),
            false => Operand::Copy(Place::local(t)),
        }
    }

    /// The field operands of a struct/tuple literal that have storage (`void` fields have none).
    fn stored_fields(&mut self, ty: TyId, ops: Vec<Operand>) -> Vec<Operand> {
        if !matches!(self.cx.kind(ty), TyKind::Adt(..) | TyKind::Tuple(_)) {
            return ops;
        }
        let tys = self.cx.part_types(ty);
        // A tuple view type's literal is a plain tuple: a zero word before the elements
        // (tuple_view.rs).
        let word = self.cx.tuple_view(ty).then(|| cint(0, Ty::Ptr));
        word.into_iter()
            .chain(
                ops.into_iter()
                    .zip(tys)
                    .filter(|&(_, t)| !self.cx.is_unit(t))
                    .map(|(o, _)| o),
            )
            .collect()
    }

    /// Heap-allocate a zeroed object of class `ty` with its vtable pointer set; the object is
    /// registered as an owned temporary (so an error thrown by the constructor frees it).
    fn alloc_object(&mut self, ty: TyId) -> Place {
        let obj = self.alloc_object_raw(ty);
        self.own_temp(obj.local, ty);
        obj
    }

    /// A zeroed object of class `ty` with its vtable pointer set, owned by the caller.
    pub(super) fn alloc_object_raw(&mut self, ty: TyId) -> Place {
        if !self.dead() {
            self.cx.note_made(ty);
        }
        let oa = self.cx.obj_agg(ty);
        let size = self.cx.size_align(Ty::Agg(oa)).0;
        let ptr = self.object_alloc(ty);
        self.mem_set(ptr.clone(), cint(0, Ty::U8), cint(size as i128, Ty::U64));
        let obj = self.temp(Ty::Ptr);
        self.assign(Place::local(obj), Rvalue::Use(ptr));
        let TyKind::Adt(d, _) = self.cx.kind(ty) else {
            ice("object of a non-class type")
        };
        if self.cx.has_header(d) {
            let vt = self.vtable_addr(VtableKey::Class(ty));
            let hdr = proj(
                &proj(&Place::local(obj), Proj::Deref(Ty::Agg(oa))),
                Proj::Field(0),
            );
            self.assign(hdr, Rvalue::Use(vt));
        }
        self.unset_dynamic_fields(&Place::local(obj), ty, d);
        Place::local(obj)
    }

    /// An `any` or `unknown` field a constructor may leave unset (`Program::unset_fields`, #4285)
    /// starts as `undefined`, as in JavaScript: its zero isn't a value (the descriptor is null).
    /// The immortal `undefined` (`Cx::undefined_box`) costs two stores. An array and a union
    /// have a start of their own. Nothing is emitted for any other field, or where no
    /// constructor lets `this` escape.
    fn unset_dynamic_fields(&mut self, obj: &Place, ty: TyId, d: hir::DefId) {
        if self.cx.hir.unset_fields().is_empty() {
            return;
        }
        let n = self.cx.adt_def(d).fields.len() as u32;
        for i in 0..n {
            if !self.cx.hir.unset_fields().contains(&(d, i)) {
                continue;
            }
            let fty = self.cx.member_ty(ty, i);
            // A boxed array: the immortal `undefined` box (undefined_array.rs, #4320).
            if self.cx.may_be_undefined_array(fty) {
                let fp = self.field_place(obj, ty, i);
                let u = self.undefined_array();
                self.assign(fp, Rvalue::Use(u));
                continue;
            }
            // A union: the tag of `undefined` (undefined_union.rs, #4191).
            if let Some(tag) = self.undefined_tag(fty) {
                let fp = self.field_place(obj, ty, i);
                self.assign(proj(&fp, Proj::Field(0)), Rvalue::Use(tag));
                continue;
            }
            if !self.cx.is_dynamic(fty) || self.cx.is_narrow_dynamic(fty) {
                continue;
            }
            let fp = self.field_place(obj, ty, i);
            self.any_nothing_into(hir::Nothing::Undefined, &fp);
        }
    }

    /// `new C<T>(args)`: allocate (half-built until the end: a throw frees the object without
    /// disposing it, drops.rs), call the constructor (with the type args of the class
    /// declaring it) with the object as `this`, then run the field initializers that
    /// constructor does not run (ctor_init.rs): those of the classes below the one declaring it,
    /// or every one when no class in the chain has a constructor.
    pub(super) fn new_object(&mut self, ty: TyId, args: &[hir::Expr]) -> Operand {
        let ty = self.sub(ty);
        let TyKind::Adt(d, _) = self.cx.kind(ty) else {
            ice("new of a non-class type")
        };
        self.note_proxied(ty, args);
        self.cycle_safepoint(ty);
        let obj = self.alloc_object_raw(ty);
        self.own_half_built(obj.clone(), ty);
        let ctor = self.cx.adt_def(d).ctor;
        if let Some(ctor) = ctor {
            self.note_made(d, args);
            let cargs = self.cx.ctor_type_args(ctor, ty);
            self.call_def(ctor, cargs, vec![Operand::Copy(obj.clone())], args);
        }
        if !self.dead() {
            self.new_inits(&obj, ty, ctor);
        }
        self.own_built(&obj);
        Operand::Copy(obj)
    }

    pub(super) fn variant(&mut self, hir_ty: TyId, variant: u32, args: &[hir::Expr]) -> Operand {
        let ty = self.sub(hir_ty);
        let variant = match self.variant_at(hir_ty, variant, ty) {
            super::instance_unions::VariantAt::Index(v) => v,
            // The union collapsed to this member (`A | B` at `A = B`): the value itself.
            // Owned by a temporary, as a built union is: consumed, the consumer takes it; read
            // in place, it is dropped after the statement.
            super::instance_unions::VariantAt::Whole => {
                let v = self.consume(&args[0]);
                if self.dead() || !self.cx.tracked(ty) {
                    return v;
                }
                let vt = self.cx.ty(ty);
                let t = self.copy_to_temp(v, vt);
                self.own_temp(t, ty);
                return Operand::Copy(Place::local(t));
            }
            // A union with a `void` member is an option: the `void`, run for what it does.
            super::instance_unions::VariantAt::Nothing => {
                self.consume(&args[0]);
                return match self.dead() {
                    true => unit(),
                    false => self.none_value(ty),
                };
            }
            // Of a value that never is: its expression, run for what it does.
            super::instance_unions::VariantAt::Never => {
                self.consume(&args[0]);
                let vt = self.cx.ty(ty);
                return match self.dead() {
                    true => unit(),
                    false => self.zero_value(vt),
                };
            }
            super::instance_unions::VariantAt::Present(i) => {
                let TyKind::Option(inner, _) = self.cx.kind(ty) else {
                    ice("a present variant of a non-option type")
                };
                let v = match i {
                    Some(v) => self.build_variant(inner, v, args),
                    None => self.consume(&args[0]),
                };
                if self.dead() {
                    return unit();
                }
                // The option takes over what the union's temporary owns.
                if let Operand::Copy(p) = &v {
                    self.take_temp(p);
                }
                return self.wrap_some_value(v, inner, ty);
            }
        };
        self.build_variant(ty, variant, args)
    }

    /// Variant `variant` of the enum or union `ty` holding `args`, in an owned temporary.
    fn build_variant(&mut self, ty: TyId, variant: u32, args: &[hir::Expr]) -> Operand {
        let kept = match args {
            [a] if self.cx.is_union(ty) => {
                self.undefined_kept(a, ty, |lw| lw.build_member(ty, variant, args))
            }
            _ => None,
        };
        match kept {
            Some(v) => v,
            None => self.build_member(ty, variant, args),
        }
    }

    fn build_member(&mut self, ty: TyId, variant: u32, args: &[hir::Expr]) -> Operand {
        let tag_ty = match self.cx.kind(ty) {
            TyKind::Adt(d, _) if self.cx.is_c_like_enum(d) => {
                let disc = self.cx.enum_def(d).variants[variant as usize].discriminant;
                return cint(disc as i128, Ty::I64);
            }
            TyKind::Adt(..) => Ty::U32,
            k => ice(format_args!("variant of {k:?}")),
        };
        // An object type whose fields are assigned, read out of a place that keeps it, is the
        // same object in the union: counted from the next pass, as a share of it would be.
        // Uncounted, it has nothing to drop, so `consume` copies it bit by bit, and `g(a)` for
        // an `A | string` parameter that returns it gave the caller a second `A` (#5039).
        for a in args {
            let at = self.sub(a.ty);
            if self.copies_place(a)
                && !self.cx.counted(at)
                && self.cx.share_kind(at) == super::boxing::ShareKind::Object
            {
                self.cx.note_share(at);
            }
        }
        let vals: Vec<Operand> = args.iter().map(|a| self.consume(a)).collect();
        if self.dead() {
            return unit();
        }
        let base = self.cx.ty(ty);
        let view = self.cx.view(ty, variant);
        let t = self.temp(base);
        let vp = proj(&Place::local(t), Proj::Cast(view));
        self.assign(
            proj(&vp, Proj::Field(0)),
            Rvalue::Use(cint(variant as i128, tag_ty)),
        );
        let mut k = 1;
        for v in vals {
            if !matches!(v, Operand::Const(Const::Unit, _)) {
                self.assign(proj(&vp, Proj::Field(k)), Rvalue::Use(v));
                k += 1;
            }
        }
        self.own_temp(t, ty);
        Operand::Copy(Place::local(t))
    }

    pub(super) fn wrap_some(&mut self, inner: &hir::Expr, ty: TyId) -> Operand {
        let ty = self.sub(ty);
        // A union as the payload keeps it. An object's option can't: the variable it is assigned
        // to is read as the object, without a test.
        let kept = match self.cx.kind(ty) {
            TyKind::Option(u, _) if self.cx.is_union(u) => {
                self.undefined_kept(inner, ty, |lw| lw.wrap_present(inner, ty))
            }
            _ => None,
        };
        match kept {
            Some(v) => v,
            None => self.wrap_present(inner, ty),
        }
    }

    fn wrap_present(&mut self, inner: &hir::Expr, ty: TyId) -> Operand {
        let v = self.consume(inner);
        // A generic `U` into `U | null` at a nullable `U`: the value already is the option. It
        // is owned here (consumed above), so it goes into an owned temporary, which a consumer
        // takes over; returned as the inner place, a consumer would share it and the moved
        // value would never be released (#1228).
        if self.sub(inner.ty) == ty {
            if self.dead() {
                return v;
            }
            return self.own_value(v, ty);
        }
        let it = self.sub(inner.ty);
        self.wrap_some_value(v, it, ty)
    }

    /// The owned value `v` of type `it` as the option `ty` holding it (`it` not itself `ty`).
    pub(super) fn wrap_some_value(&mut self, v: Operand, it: TyId, ty: TyId) -> Operand {
        match self.cx.ty(ty) {
            Ty::Ptr => match self.wrap_some_view(v.clone(), it, ty) {
                Some(o) => o,
                None => self.own_value(v, ty),
            },
            Ty::Bool => Operand::Const(Const::Bool(true), Ty::Bool),
            _ => match self.wrap_some_nothing(v.clone(), it, ty) {
                Some(o) => o,
                None => self.build_agg(ty, vec![Operand::Const(Const::Bool(true), Ty::Bool), v]),
            },
        }
    }

    /// Concrete value → interface value `{ data, vtable }`. Class objects and boxed values are
    /// their own data pointer; other values are moved into a heap box.
    pub(super) fn make_dyn(&mut self, e: &hir::Expr, impl_index: u32, ty: TyId) -> Operand {
        let ty = self.sub(ty);
        match self.undefined_to_dyn(e, impl_index, ty) {
            Some(v) => v,
            None => self.member_to_dyn(e, impl_index, ty),
        }
    }

    /// [`Self::make_dyn`] of a value that isn't `undefined` (undefined_union.rs).
    pub(super) fn member_to_dyn(&mut self, e: &hir::Expr, impl_index: u32, ty: TyId) -> Operand {
        let cty = self.sub(e.ty);
        if self.cx.mentions_ph(cty) {
            return self.shape_to_dyn(e, impl_index, cty, ty);
        }
        if self.cx.is_narrow_dynamic(ty) {
            // `object` / `Function` key collections by identity (issue #926).
            self.cx.note_identity(ty);
        }
        if self.is_object_ty(ty) {
            // What may be a weak `object` key (boxing/weak.rs): unpacked options and unions
            // note their members (`object_leaf`).
            match self.cx.kind(cty) {
                TyKind::Dyn(..) => self.cx.note_to_object(None),
                // A typed proxy or a view (#823) holds an object of any type.
                _ if self.cx.proxiable(cty) => self.cx.note_to_object(None),
                _ if !self.object_unpacks(cty) => self.cx.note_to_object(Some(cty)),
                _ => {}
            }
        }
        self.cx.note_dyn_identity(ty, cty);
        // A tuple put into an `any` may be viewed later from wherever the `any` goes: in a
        // program with tuple views its type is boxed, so the `any` holds the tuple itself and a
        // view's writes reach it (tuple_view.rs; nothing changes in a program without one).
        if matches!(self.cx.kind(cty), TyKind::Tuple(_)) && self.cx.is_any_impl(impl_index) {
            self.cx.note_tuple_view_source(cty);
        }
        // A type parameter (or a deferred `T[K]`, or a `[X, ...A]` whose `A` is a union of
        // tuples) converted to `any` / `unknown` (issue #1241) instantiated with a type sema
        // would have unpacked (an option, a union, a literal type).
        let unpack = self.cx.is_any_impl(impl_index)
            && !self.is_object_ty(ty)
            && (self.cx.is_json_value(cty)
                || matches!(
                    self.cx.kind(e.ty),
                    hir::TyKind::Param(_)
                        | hir::TyKind::Op(
                            hir::TyOp::Inline(_) | hir::TyOp::Alias(_) | hir::TyOp::TupleRest(_),
                            _
                        )
                ))
            && self.any_unpacks(cty);
        if let Some(r) = self.unset_soft_to_dyn(e, cty, (ty, impl_index)) {
            return r;
        }
        if let Some(r) = self.str_lit_to_dyn(e, impl_index, ty) {
            return r;
        }
        let v = self.consume(e);
        if self.dead() {
            return unit();
        }
        if unpack {
            return self.any_unpack(v, cty, ty);
        }
        // A program running no async code holds no promise, and can't build the table of one
        // (its glue is the executor's): a union's promise member, which sema boxes in its own arm
        // (`(r as any)` of a `Later | Promise<number>`), never comes (any_member.rs).
        if matches!(self.cx.kind(cty), TyKind::Promise(..)) && !self.cx.executor_loaded() {
            self.panic_msg("TypeError: a promise held as `any` without async code");
            self.terminate(crate::vir::Terminator::Unreachable);
            let next = self.new_block();
            self.switch_to(next);
            let vt = self.cx.ty(ty);
            return self.zero_value(vt);
        }
        if self.cx.is_any_impl(impl_index)
            && self.cx.is_dynamic(ty)
            && self.cx.may_be_undefined_array(cty)
        {
            return self.undefined_array_to_dyn(v, cty, (ty, impl_index));
        }
        if self.cx.is_any_impl(impl_index) && self.cx.is_overload_set(cty) {
            return self.set_as_any(v, cty);
        }
        if self.cx.unwraps_to_any(cty) && self.wraps_nothing(e) {
            return self.value_to_dyn_boxed(v, cty, ty, impl_index);
        }
        self.value_to_dyn(v, cty, ty, impl_index)
    }

    /// The owned value `v` of type `cty` as interface value `ty` through implementation
    /// `impl_index` ([`make_dyn`](Self::make_dyn) after the operand is evaluated).
    pub(super) fn value_to_dyn(
        &mut self,
        v: Operand,
        cty: TyId,
        ty: TyId,
        impl_index: u32,
    ) -> Operand {
        // A type parameter bound by `object` / `Function` (issue #926) instantiated with a
        // dynamic type: the same value, never a box in a box. It is returned as an owned
        // temporary: a moved parameter's place would read as borrowed to `consume`, which
        // would share it and leave the parameter undropped.
        // `x as object` of an unbounded `T` (issue #926): an option or a union is unpacked, a
        // primitive is a `TypeError`.
        // A weak key's `any` (sema's `weak_key_coerce`, written `any`) enters unchecked.
        if self.cx.is_any_impl(impl_index)
            && self.is_object_ty(ty)
            && !self.cx.is_dynamic(cty)
            && self.object_unpacks(cty)
        {
            return self.object_unpack(v, cty, ty);
        }
        if self.cx.is_any_impl(impl_index) && self.cx.is_dynamic(cty) {
            return self.own_value(v, ty);
        }
        if self.cx.is_any_impl(impl_index)
            && matches!(self.cx.kind(cty), TyKind::Dyn(..))
            && !self.cx.is_dynamic(cty)
        {
            return self.make_dyn_any(v, cty, ty);
        }
        if self.cx.is_any_impl(impl_index) && self.cx.unwraps_to_any(cty) {
            return self.fn_to_any(v, cty, (ty, impl_index));
        }
        self.value_to_dyn_boxed(v, cty, ty, impl_index)
    }

    /// `value_to_dyn` of a value held as it is.
    pub(super) fn value_to_dyn_boxed(
        &mut self,
        v: Operand,
        cty: TyId,
        ty: TyId,
        impl_index: u32,
    ) -> Operand {
        let data = if self.cx.is_class(cty) || self.cx.boxed(cty) {
            v
        } else {
            let b = self.dyn_box_new(v, cty);
            if self.cx.is_any_impl(impl_index) && self.fn_props(cty) {
                // A declared function held as `any` is one function (any_fn_props.rs).
                let vt = self.cx.ty(cty);
                let bp = self.operand_place(b.clone(), Ty::Ptr);
                self.fn_identity_into(&proj(&bp, Proj::Deref(vt)));
            }
            b
        };
        if self.cx.is_any_impl(impl_index) && self.is_proxy(cty) {
            self.cx.note_proxy_new();
        }
        let key = match self.cx.kind(cty) {
            // A generic closure (glue/generic_slots.rs): its table is per instance.
            TyKind::Closure(_) => {
                let targs = self.cx.intern(TyKind::Tuple(self.targs.clone()));
                VtableKey::Closure(impl_index, targs)
            }
            _ => VtableKey::Impl(impl_index, cty),
        };
        let proxiable = self.cx.is_any_impl(impl_index) && self.cx.proxiable(cty);
        let vtable = match proxiable && self.known_proxy {
            // Its table is the proxy's: no value is held with the type's own.
            true => self.table_mark_addr(cty),
            false => self.vtable_addr(key),
        };
        let own = vtable.clone();
        let (data, vtable) = match proxiable {
            true => self.proxy_any_parts(data, vtable),
            false => (data, vtable),
        };
        let (data, vtable) = match self.cx.is_any_impl(impl_index) && self.cx.array_view(cty) {
            true => self.view_any_parts(data, vtable, cty),
            false => (data, vtable),
        };
        let (data, vtable) = match self.cx.is_any_impl(impl_index) && self.cx.tuple_view(cty) {
            true => self.tuple_view_any_parts(data, vtable, cty),
            false => (data, vtable),
        };
        let (data, vtable) = match self.cx.is_any_impl(impl_index) && self.cx.record_view(cty) {
            true => self.record_view_any_parts(data, vtable, own, cty),
            false => (data, vtable),
        };
        self.build_agg(ty, vec![data, vtable])
    }

    /// `shared(x)`: `{ count: 1, value: x }` on the heap.
    pub(super) fn shared_new(&mut self, arg: &hir::Expr, ty: TyId) -> Operand {
        let inner = self.sub(arg.ty);
        let v = self.consume(arg);
        // The value becomes reachable from every thread holding the `shared` (a thread
        // boundary): transferred like a `spawn` argument, then checked for function values
        // that could not be called from several threads at once (glue/many.rs).
        let v = match self.cx.reaches_fn(inner) {
            true => self.transfer_as_copy(v, inner),
            false => self.transfer_value(v, inner),
        };
        let v = match self.cx.reaches_fn(inner) {
            true => {
                let vt = self.cx.ty(inner);
                let t = Place::local(self.copy_to_temp(v, vt));
                let strict = matches!(self.cx.kind(inner), TyKind::FnPtr { .. });
                self.many_walk(strict, t.clone(), inner);
                Operand::Copy(t)
            }
            false => v,
        };
        let bx = self.cx.shared_box(inner);
        let p = self.alloc(Ty::Agg(bx));
        let bp = proj(
            &self.operand_place(p.clone(), Ty::Ptr),
            Proj::Deref(Ty::Agg(bx)),
        );
        self.assign(proj(&bp, Proj::Field(0)), Rvalue::Use(cint(1, Ty::U64)));
        self.store(proj(&bp, Proj::Field(1)), v);
        let ty = self.sub(ty);
        self.own_value(p, ty)
    }

    /// Copy `len` (u64) bytes between pointers (`overlapping`: memmove).
    pub(super) fn mem_copy_dyn(
        &mut self,
        dst: Operand,
        src: Operand,
        len: Operand,
        overlapping: bool,
    ) {
        self.push_stmt(Stmt::MemCopyDyn {
            dst,
            src,
            len,
            overlapping,
        });
    }

    /// Fill `len` (u64) bytes at pointer `dst` with `byte` (u8).
    pub(super) fn mem_set(&mut self, dst: Operand, byte: Operand, len: Operand) {
        self.push_stmt(Stmt::MemSet { dst, byte, len });
    }
}
