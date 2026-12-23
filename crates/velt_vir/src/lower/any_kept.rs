//! The numbers inside an array, a tuple or a record a write or an argument passes through `any`
//! (#5849): `o.xs = [2.5]` on an `i32[]` field stops with the `TypeError` of `o.n = 2.5`
//! (any_number.rs). An `any` holding an array of another element type becomes a view of it, whose
//! elements convert when a read reaches them (array_view.rs, tuple_view.rs, record_view.rs), and
//! that conversion is a cast's: it truncates, so the program read `2`. So a write looks at the
//! numbers before it converts the value ([`FnLower::numbers_kept`]).
//!
//! Looked at: each element of an array or entry of an object, where the target is an array, a
//! tuple or a `Record<string, V>` with integers for elements (or-null, or a union with an integer
//! member and no float), and what is nested in it the same way. A target with integers nowhere in
//! it, and a value of the target's own type (an `i32[]`), need no look. What isn't a number is
//! left to the conversion: it stops where a read reaches it, as before. Not looked at: a proxy
//! (its traps run when a read reaches an element, not before), the members of an object type, and
//! a union of two array types, where the value says nothing about which one it becomes.
//!
//! One glue per target type (`Glue::AnyNumbersKept`), built last, when the array types `any`
//! values hold are known: the elements of an `any[]` and a `number[]` and the fields of an object
//! literal's type are tested in place, those of another array each as an `any`, and what another
//! object holds is listed first (std's `recordViewItems`).

use rustc_hash::FxHashSet;
use velt_sema::hir::{self, FloatTy, IntTy, TyId, TyKind};

use super::any::{TAG_ARRAY_BIT, TAG_NUMBER, TAG_OBJECT};
use super::glue::{Glue, VtableKey};
use super::hook_calls::{self as hooks, ty, HookTy};
use super::operand::proj;
use super::{cint, FnLower};
use crate::vir::{
    self, BinOp, BlockId, Callee, Intrinsic, Operand, Place, Proj, Rvalue, Terminator, Ty,
};

/// How many object types a record's look at its numbers tests in place.
const FIELDS_IN_PLACE: usize = 8;

/// How many numbers of an `any[]` one turn of the loop over them tests.
const AT_ONCE: i128 = 4;

impl FnLower<'_, '_> {
    /// `any_unbox` of the value a write or an argument passes for a `t` (the `any` at `p`, owned,
    /// consumed here): its numbers are kept, or stop with the `TypeError`.
    pub(super) fn any_unbox_written(&mut self, p: &Place, t: TyId) -> Operand {
        self.numbers_kept(p, t);
        let any = self.cx.any_ty();
        self.any_write = self.integer_number(t);
        let v = self.any_unbox(p, any, t);
        self.any_write = false;
        v
    }

    /// [`Self::numbers_kept`] of the value at `p` where it is an argument's (any_number.rs
    /// `any_to_kept`).
    pub(super) fn argument_kept(&mut self, p: &Place, from: TyId, t: TyId) {
        if self.any_exact_args && from == self.cx.any_ty() {
            self.numbers_kept(p, t);
        }
    }

    /// Stops with the `TypeError` where the `any` at `vp` (only read) holds an array or a record
    /// with a number a `t` made of it can't hold (module docs).
    pub(super) fn numbers_kept(&mut self, vp: &Place, t: TyId) {
        for (c, tag) in self.kept_containers(t) {
            let any = self.cx.any_ty();
            let desc = Operand::Copy(proj(vp, Proj::Field(1)));
            let word = self.any_tag_word(desc);
            let is = Rvalue::Binary(BinOp::Eq, word, cint(tag as i128, Ty::U64));
            let is = self.rvalue_temp(Ty::Bool, is);
            let (test, look, next) = (self.new_block(), self.new_block(), self.new_block());
            self.branch(is, test, next);
            self.switch_to(test);
            let own = self.any_holds_own(vp, any, c);
            self.branch(own, next, look);
            self.switch_to(look);
            let up = self.items_up_arg();
            let args = vec![self.addr(vp.clone()), up];
            let f = self.cx.late_glue(Glue::AnyNumbersKept, c);
            self.call(Callee::Func(f), args, None, false);
            self.goto(next);
            self.switch_to(next);
        }
    }

    /// The array or tuple type and the record type an array and an object become as a `t`, where
    /// they hold integers (module docs), each with the tag word of what becomes one.
    fn kept_containers(&mut self, t: TyId) -> Vec<(TyId, u64)> {
        self.containers_in(t, &mut FxHashSet::default())
    }

    fn containers_in(&mut self, t: TyId, seen: &mut FxHashSet<TyId>) -> Vec<(TyId, u64)> {
        let mut lists = vec![];
        let mut objects = vec![];
        for m in self.members_of(t) {
            if self.cx.is_dynamic(m) {
                return vec![];
            }
            match self.cx.kind(m) {
                TyKind::Array(_) | TyKind::Tuple(_) => lists.push(m),
                TyKind::Adt(..) | TyKind::Dyn(..) => objects.push(m),
                _ => {}
            }
        }
        let mut out = vec![];
        for (of, tag) in [(lists, TAG_OBJECT | TAG_ARRAY_BIT), (objects, TAG_OBJECT)] {
            if let [c] = of[..] {
                let items = self.items_of(c);
                if items.into_iter().any(|e| self.holds_integers(e, seen)) {
                    out.push((c, tag));
                }
            }
        }
        out
    }

    /// `t`, an option's payload, or the members of a union.
    fn members_of(&mut self, t: TyId) -> Vec<TyId> {
        match self.cx.kind(t) {
            TyKind::Option(x, _) => self.members_of(x),
            TyKind::Adt(d, _) if self.cx.is_union(t) => {
                let n = self.cx.enum_def(d).variants.len() as u32;
                (0..n)
                    .flat_map(|k| self.cx.variant_tys(t, k))
                    .collect::<Vec<_>>()
                    .into_iter()
                    .flat_map(|m| self.members_of(m))
                    .collect()
            }
            _ => vec![t],
        }
    }

    /// The types of what the container `c` holds: an array's elements, a tuple's, one each, a
    /// record's values.
    fn items_of(&mut self, c: TyId) -> Vec<TyId> {
        match self.cx.kind(c) {
            TyKind::Array(e) => vec![e],
            TyKind::Tuple(es) => es,
            _ => (self.prelude_record(c).into_iter())
                .filter(|&(k, _)| matches!(self.cx.kind(k), TyKind::Str))
                .map(|(_, v)| v)
                .collect(),
        }
    }

    fn holds_integers(&mut self, e: TyId, seen: &mut FxHashSet<TyId>) -> bool {
        self.integer_number(e) || (seen.insert(e) && !self.containers_in(e, seen).is_empty())
    }

    /// `Glue::AnyNumbersKept` of the container type `c`, for the `any` at `v`, which holds an
    /// array (`c` an array or a tuple) or an object (a record) of another type; `up` as in
    /// `Glue::AnyItemsFit` (any_fits.rs).
    pub(super) fn numbers_kept_body(&mut self, v: vir::Local, up: vir::Local, c: TyId) {
        // Only a type that holds itself (`type J = i32 | J[]`) looks into one value twice.
        if self.holds_itself(c) {
            let g = self.cx.late_glue(Glue::AnyNumbersKept, c);
            self.note_items(v, up, g, super::unit());
        }
        let any = self.cx.any_ty();
        let vp = self.deref_param(v, any);
        let end = self.new_block();
        let items = self.items_of(c);
        if self.prelude_record(c).is_some() {
            self.fields_kept(&vp, items[0], end);
            self.entries_kept(&vp, items[0]);
        } else {
            self.elements_kept(
                &vp,
                &items,
                matches!(self.cx.kind(c), TyKind::Tuple(_)),
                end,
            );
        }
        self.goto(end);
        self.switch_to(end);
        self.terminate(Terminator::Return(super::unit()));
    }

    /// Is the container type `c` among the containers its own items become?
    fn holds_itself(&mut self, c: TyId) -> bool {
        let mut seen = FxHashSet::default();
        let mut work = vec![c];
        while let Some(t) = work.pop() {
            for e in self.items_of(t) {
                for (inner, _) in self.kept_containers(e) {
                    if inner == c {
                        return true;
                    }
                    if seen.insert(inner) {
                        work.push(inner);
                    }
                }
            }
        }
        false
    }

    /// Where the `any` at `vp` holds an object of a literal's type, its fields, each for a
    /// record's `e`, then on to `end`. Another object goes on.
    fn fields_kept(&mut self, vp: &Place, e: TyId, end: BlockId) {
        let imp = self.cx.hir.any_impl.unwrap_or(0);
        let data = self.copy_to_temp(Operand::Copy(proj(vp, Proj::Field(0))), Ty::Ptr);
        let desc = Operand::Copy(proj(vp, Proj::Field(1)));
        let mut held: Vec<TyId> = self.cx.facts.dyn_types.iter().copied().collect();
        held.retain(|&t| self.only_fields(t));
        // In the order the types were made; a program with many has the rest listed.
        held.sort();
        held.truncate(FIELDS_IN_PLACE);
        for t in held {
            let want = self.vtable_addr(VtableKey::Impl(imp, t));
            let is = Rvalue::Binary(BinOp::Eq, desc.clone(), want);
            let is = self.rvalue_temp(Ty::Bool, is);
            let (hit, miss) = (self.new_block(), self.new_block());
            self.branch(is, hit, miss);
            self.switch_to(hit);
            let vp = self.any_value_place(data, t);
            let n = (self.plain_adt(t)).map_or(0, |(d, _)| self.cx.adt_def(d).fields.len());
            for k in 0..n as u32 {
                let from = self.cx.member_ty(t, k);
                let fp = self.field_place(&vp, t, k);
                self.place_kept(&fp, from, e);
            }
            self.goto(end);
            self.switch_to(miss);
        }
    }

    /// Is all an object of type `t` holds in its fields, each there: an object literal's type
    /// without accessors, keys that may be absent, or keys beside its type's?
    fn only_fields(&mut self, t: TyId) -> bool {
        let Some((d, _)) = self.plain_adt(t) else {
            return false;
        };
        let a = self.cx.adt_def(d);
        let hidden = |f: &hir::FieldDef| velt_sema::property_order::is_hidden_key(&f.name);
        let n = a.fields.len() as u32;
        a.kind == hir::AdtKind::Anon
            && !a.fields.iter().any(hidden)
            && !self.has_accessor_fields(d)
            && !self.added_props()
            && !self.is_proxy(t)
            && !self.fn_props(t)
            && !self.cx.is_json_value(t)
            && self.prelude_record(t).is_none()
            && self.cx.extras_part(t).is_none()
            && (0..n).all(|k| self.cx.presence_slot(t, k).is_none())
    }

    /// The values of the object the `any` at `vp` holds, each for a record's `e`.
    fn entries_kept(&mut self, vp: &Place, e: TyId) {
        let any = self.cx.any_ty();
        let list = self.cx.intern(TyKind::Array(any));
        let lvt = self.cx.ty(list);
        let lp = Place::local(self.temp(lvt));
        let v = ty::Any::arg(self.addr(vp.clone()));
        hooks::record_view_items(self, v).emit_to(self, lp.clone());
        let arr = self.content(&lp, list);
        let len = Operand::Copy(proj(&arr, Proj::Field(1)));
        self.each_index(len, |lw, k| {
            let p = lw.elem_place(&arr, k, any);
            lw.item_kept(&p, e);
        });
        self.drop_glue(lp, list);
    }

    /// The elements of the array or tuple the `any` at `vp` holds, for the element types `items`
    /// (`tuple`: one each, in order), then on to `end`. Another value goes on.
    fn elements_kept(&mut self, vp: &Place, items: &[TyId], tuple: bool, end: BlockId) {
        let imp = self.cx.hir.any_impl.unwrap_or(0);
        let any = self.cx.any_ty();
        let data = self.copy_to_temp(Operand::Copy(proj(vp, Proj::Field(0))), Ty::Ptr);
        let desc = Operand::Copy(proj(vp, Proj::Field(1)));
        let number = self.cx.intern(TyKind::Float(FloatTy::F64));
        // In the order the types were made, so the code doesn't depend on a hash.
        let mut held: Vec<(TyId, Vec<TyId>)> = vec![];
        for t in self.cx.facts.dyn_types.iter().copied().collect::<Vec<_>>() {
            match self.cx.kind(t) {
                TyKind::Array(e) => held.push((t, vec![e])),
                TyKind::Tuple(es) => held.push((t, es)),
                _ => {}
            }
        }
        held.retain(|(_, es)| {
            let plain = |e: &TyId| {
                matches!(self.cx.kind(*e), TyKind::Str | TyKind::Bool) || (!tuple && *e == items[0])
            };
            !es.iter().all(plain)
        });
        let first = |es: &[TyId]| es != [any] && es != [number];
        held.sort_by_key(|(t, es)| (first(es), *t));
        for (t, es) in held {
            let want = self.vtable_addr(VtableKey::Impl(imp, t));
            let is = Rvalue::Binary(BinOp::Eq, desc.clone(), want);
            let is = self.rvalue_temp(Ty::Bool, is);
            let (hit, miss) = (self.new_block(), self.new_block());
            self.branch(is, hit, miss);
            self.switch_to(hit);
            let vp = self.any_value_place(data, t);
            if matches!(self.cx.kind(t), TyKind::Tuple(_)) {
                for (k, &from) in es.iter().enumerate() {
                    let Some(&e) = items.get(if tuple { k } else { 0 }) else {
                        break;
                    };
                    if !self.cx.is_unit(from) {
                        let ep = self.field_place(&vp, t, k as u32);
                        self.place_kept(&ep, from, e);
                    }
                }
            } else {
                let arr = self.content(&vp, t);
                let len = Operand::Copy(proj(&arr, Proj::Field(1)));
                let from = es[0];
                if tuple {
                    for (k, &e) in items.iter().enumerate() {
                        let k = cint(k as i128, Ty::U64);
                        let more = Rvalue::Binary(BinOp::Lt, k.clone(), len.clone());
                        let more = self.rvalue_temp(Ty::Bool, more);
                        let look = self.new_block();
                        self.branch(more, look, end);
                        self.switch_to(look);
                        let ep = self.elem_place(&arr, k, from);
                        self.place_kept(&ep, from, e);
                    }
                } else {
                    let e = items[0];
                    match self.cx.kind(from) {
                        TyKind::Float(FloatTy::F64) => self.floats_kept(&arr, len, e),
                        _ if from == any => self.anys_kept(&arr, len, e),
                        _ => self.each_index(len, |lw, k| {
                            let ep = lw.elem_place(&arr, k, from);
                            lw.place_kept(&ep, from, e);
                        }),
                    }
                }
            }
            self.goto(end);
            self.switch_to(miss);
        }
    }

    /// The `len` elements of the `number[]` contents `arr`, for an `e`: one branch for them all.
    fn floats_kept(&mut self, arr: &Place, len: Operand, e: TyId) {
        let ints = self.integers_of(e);
        let Some(&last) = ints.last() else {
            return;
        };
        let number = self.cx.intern(TyKind::Float(FloatTy::F64));
        let all = Place::local(self.temp(Ty::Bool));
        self.assign(all.clone(), Rvalue::Use(Self::ctrue()));
        self.each_index(len, |lw, k| {
            let ep = lw.elem_place(arr, k, number);
            let f = lw.rvalue_temp(Ty::F64, Rvalue::Use(Operand::Copy(ep)));
            let ok = lw.is_whole(&f, &ints);
            let both = Rvalue::Binary(BinOp::BitAnd, Operand::Copy(all.clone()), ok);
            lw.assign(all.clone(), both);
        });
        let (next, no) = (self.new_block(), self.new_block());
        self.branch(Operand::Copy(all), next, no);
        self.switch_to(no);
        self.number_misfit(last);
        self.switch_to(next);
    }

    /// The `len` elements of the `any[]` contents `arr`, for an `e`: while they are plain numbers
    /// [`AT_ONCE`] at a time in a loop that calls nothing, the rest one by one.
    fn anys_kept(&mut self, arr: &Place, len: Operand, e: TyId) {
        let any = self.cx.any_ty();
        let k = self.temp(Ty::U64);
        let at = Operand::Copy(Place::local(k));
        self.assign(Place::local(k), Rvalue::Use(cint(0, Ty::U64)));
        let number = self.cx.intern(TyKind::Float(FloatTy::F64));
        let ints = self.integers_of(e);
        if let (Some(&last), true) = (ints.last(), self.cx.facts.dyn_types.contains(&number)) {
            let (head, body) = (self.new_block(), self.new_block());
            let (no, rest) = (self.new_block(), self.new_block());
            self.goto(head);
            self.switch_to(head);
            let after = Rvalue::Binary(BinOp::Add, at.clone(), cint(AT_ONCE, Ty::U64));
            let after = self.rvalue_temp(Ty::U64, after);
            let more = Rvalue::Binary(BinOp::Le, after.clone(), len.clone());
            let more = self.rvalue_temp(Ty::Bool, more);
            self.branch(more, body, rest);
            self.switch_to(body);
            for j in 0..AT_ONCE {
                let i = Rvalue::Binary(BinOp::Add, at.clone(), cint(j, Ty::U64));
                let i = self.rvalue_temp(Ty::U64, i);
                let ep = self.elem_place(arr, i, any);
                let is = self.any_holds_own(&ep, any, number);
                let (test, next) = (self.new_block(), self.new_block());
                self.branch(is, test, rest);
                self.switch_to(test);
                let f = self.held_float(&ep);
                let ok = self.is_whole(&f, &ints);
                self.branch(ok, next, no);
                self.switch_to(next);
            }
            self.assign(Place::local(k), Rvalue::Use(after));
            self.goto(head);
            self.switch_to(no);
            self.number_misfit(last);
            self.switch_to(rest);
        }
        self.count_loop(k, len, |lw, k| {
            let ep = lw.elem_place(arr, k, any);
            lw.item_kept(&ep, e);
        });
    }

    /// The number in the `any` at `p`, which holds an `f64`.
    fn held_float(&mut self, p: &Place) -> Operand {
        let data = self.operand_place(Operand::Copy(proj(p, Proj::Field(0))), Ty::Ptr);
        let f = Operand::Copy(proj(&data, Proj::Deref(Ty::F64)));
        self.rvalue_temp(Ty::F64, Rvalue::Use(f))
    }

    /// The element or field at `ep`, of type `from`, for an `e`.
    fn place_kept(&mut self, ep: &Place, from: TyId, e: TyId) {
        if from == e || self.integers_of(e).contains(&from) {
            return;
        }
        if self.cx.is_dynamic(from) {
            return self.item_kept(ep, e);
        }
        match self.cx.kind(from) {
            TyKind::Str | TyKind::Bool => {}
            TyKind::Float(FloatTy::F64) => {
                let ints = self.integers_of(e);
                let Some(&last) = ints.last() else {
                    return;
                };
                let f = self.rvalue_temp(Ty::F64, Rvalue::Use(Operand::Copy(ep.clone())));
                let next = self.new_block();
                self.when_whole(&f, &ints, next);
                self.number_misfit(last);
                self.switch_to(next);
            }
            _ if self.cx.is_unit(from) => {}
            _ => {
                let boxable = self.cx.any_boxable(from);
                if !boxable && !self.union_like(from) {
                    return;
                }
                let any = self.cx.any_ty();
                let avt = self.cx.ty(any);
                let p = Place::local(self.temp(avt));
                let v = self.share_value(Operand::Copy(ep.clone()), from);
                match boxable {
                    true => self.any_box_into(v, from, &p),
                    false => self.any_into(v, from, any, &p),
                }
                self.item_kept(&p, e);
                self.drop_glue(p, any);
            }
        }
    }

    /// Stops where the `any` at `p`, an element or entry, is a number an `e` can't hold, or has
    /// one in it.
    fn item_kept(&mut self, p: &Place, e: TyId) {
        let ints = self.integers_of(e);
        if let Some(&last) = ints.last() {
            let desc = Operand::Copy(proj(p, Proj::Field(1)));
            let next = self.new_block();
            let f64_ty = self.cx.intern(TyKind::Float(FloatTy::F64));
            if self.cx.facts.dyn_types.contains(&f64_ty) {
                // The common case first, without a call.
                let any = self.cx.any_ty();
                let is = self.any_holds_own(p, any, f64_ty);
                let (float, other) = (self.new_block(), self.new_block());
                self.branch(is, float, other);
                self.switch_to(float);
                let f = self.held_float(p);
                self.when_whole(&f, &ints, next);
                self.number_misfit(last);
                self.switch_to(other);
            }
            let (number, no_number) = (self.new_block(), self.new_block());
            self.when_tag(&desc, TAG_NUMBER, number);
            self.goto(no_number);
            self.switch_to(number);
            for &i in &ints {
                self.when_integer_holds(p, i, next);
            }
            self.number_misfit(last);
            self.switch_to(no_number);
            self.numbers_kept(p, e);
            self.goto(next);
            self.switch_to(next);
            return;
        }
        self.numbers_kept(p, e);
    }

    /// Goes to `yes` when one of the integer types `ints` holds the number `f`; on in the current
    /// block when not.
    fn when_whole(&mut self, f: &Operand, ints: &[TyId], yes: BlockId) {
        let ok = self.is_whole(f, ints);
        let no = self.new_block();
        self.branch(ok, yes, no);
        self.switch_to(no);
    }

    /// Does one of the integer types `ints` hold the number `f`? Without a branch.
    fn is_whole(&mut self, f: &Operand, ints: &[TyId]) -> Operand {
        let mut any_of: Option<Operand> = None;
        for &t in ints {
            let vt = self.cx.ty(t);
            let kept = match self.cx.kind(t) {
                TyKind::Int(IntTy::U64 | IntTy::USize) => {
                    self.rvalue_temp(vt, Rvalue::Cast(f.clone(), vt))
                }
                _ => {
                    // Not a `Cast`, which saturates with two compares and selects: out of range
                    // the bare conversion gives a number that isn't `f` either.
                    let trunc = Intrinsic::TruncI64 { f32: false };
                    let i = Rvalue::Intrinsic(trunc, vec![f.clone()]);
                    let i = self.rvalue_temp(Ty::I64, i);
                    match vt {
                        Ty::I64 => i,
                        _ => self.rvalue_temp(vt, Rvalue::Cast(i, vt)),
                    }
                }
            };
            let ok = self.float_kept(f, &kept, t);
            any_of = Some(match any_of {
                None => ok,
                Some(o) => self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::BitOr, o, ok)),
            });
        }
        any_of.unwrap_or_else(Self::ctrue)
    }

    /// The integer types a number becomes as an `e` (any_set.rs `integer_number`), in order.
    fn integers_of(&mut self, e: TyId) -> Vec<TyId> {
        match self.cx.kind(e) {
            TyKind::Int(_) => vec![e],
            TyKind::Option(x, _) => self.integers_of(x),
            _ if self.cx.is_union(e) => {
                let ints = self.union_integers(e);
                ints.into_iter().map(|(_, t)| t).collect()
            }
            _ => vec![],
        }
    }

    /// A loop over the indices below `len`.
    fn each_index(&mut self, len: Operand, body: impl FnOnce(&mut Self, Operand)) {
        let k = self.temp(Ty::U64);
        self.assign(Place::local(k), Rvalue::Use(cint(0, Ty::U64)));
        self.count_loop(k, len, body);
    }
}
