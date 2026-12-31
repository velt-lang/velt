//! `AnyTo` an object type from an `any` holding an object of another object type (#1675):
//! `const e: G = { name: "e" } as any` with `interface G { name: string; tag?: string }`. Node
//! keeps the object and reads `e.tag` as `undefined`; Velt's object types have fixed layouts,
//! so in a program without proxies (with them it is a view, any_view.rs) the target is built
//! from the object's members, each read as through `any` and converted as `AnyTo` converts it:
//! an optional member it lacks is absent, a required one a `TypeError` (the conversion of
//! `undefined`). The result is a new object: a later write to one is not seen through the other.
//! A member of a union of number literals (`1 | 2`) is a `TypeError`: where a view works, the
//! conversion makes one (velt_sema view_refusal.rs), and such a write isn't lost without a word.
//! A `struct` (a value, never a view) is filled the same way in a program with proxies too:
//! `{ key: "k", value: 1 }` reaching a `set` trap as `unknown`, then `v as Entry` (#4383).
//! A function is an object too: an object type (not a function with properties) is filled from
//! a function's properties (any_fn_props.rs), also in a program with proxies, since a function
//! is never a view: sigx's `(dispose as { __sigxDisposed?: boolean }).__sigxDisposed`.
//! So is a string at a type with its `length`, where only members of the result are read
//! (`ObjectViews::strings`): anything else would tell the new object from the string.

use velt_sema::hir::{self, TyId, TyKind};

use super::any::{TAG_FUNCTION, TAG_OBJECT, TAG_STRING};
use super::any_cast_lacks::Getter;
use super::any_has::{HAS_YES, SLOT_HAS};
use super::any_view::walk::ConvertedBy;
use super::glue::Glue;
use super::hook_calls::{self as hooks, ty as hty, Construct, HookTy};
use super::operand::proj;
use super::{cint, Cx, FnLower, Work};
use crate::vir::{self, BinOp, BlockId, Callee, Const, Operand, Place, Proj, Rvalue, Ty};

/// Where a cast boxed a value of a known type ([`FnLower::any_object_fill`]): that type, and the
/// target's members that are getters of its class.
type FillSource<'a> = Option<(TyId, &'a [(String, Getter)])>;

/// The `stdUsed` name of "a conversion asks whether a key that reads as `undefined` is there".
pub(super) const KEEPS_UNDEFINED: &str = "anyKeepsUndefined";

impl Cx<'_> {
    /// May an object of type `t` have a key that reads as `undefined`: a record of such values, or an object
    /// with a field that may be? In every other table the conversion finds no `has` slot, so a `Date` or a
    /// `{ n: number }` held as `any` costs nothing more.
    pub(super) fn may_keep_undefined(&mut self, t: TyId) -> bool {
        let may = |cx: &Self, f: TyId| {
            cx.is_dynamic(f)
                || match cx.raw_kind(f) {
                    TyKind::Option(_, n) => n.has_undefined(),
                    TyKind::Unit => true,
                    _ => false,
                }
        };
        if let Some(v) = self.view_record_value(t) {
            return may(self, v);
        }
        let TyKind::Adt(d, _) = *self.raw_kind(t) else {
            return false;
        };
        let hir::Def::Adt(a) = self.hir.def(d) else {
            return false;
        };
        if a.name == super::any_proxy::PRELUDE_PROXY {
            return true;
        }
        if a.name
            .starts_with(velt_common::std_modules::CANONICAL_PREFIX)
        {
            return false;
        }
        let extended = a.kind == hir::AdtKind::Class && self.has_subclasses(d);
        extended
            || self.extras_part(t).is_some()
            || self.demands(velt_common::std_hooks::hook_index::added_index)
            || self.adt_field_tys(t).into_iter().any(|f| may(self, f))
    }
}

impl FnLower<'_, '_> {
    /// Where the `any` at `p` (of type `from`, owned) holds an object and `ty` is an object type
    /// (not a class): `ty` built from its members (module docs), then on to `done` with it in
    /// `out`. Any other value goes on in the current block. `src`: the type of the object the
    /// `any` holds, where the cast boxed a value of that type (any_cast_lacks.rs): its members
    /// are read through its own glue, and those that are getters of its class by calling them,
    /// so the program needs no member slots in its `any` tables.
    pub(super) fn any_object_fill(
        &mut self,
        p: &Place,
        (from, src): (TyId, FillSource),
        ty: TyId,
        out: &Place,
        done: BlockId,
    ) {
        let Some((d, _)) = self.plain_adt(ty) else {
            return;
        };
        let objects = self.object_fills(ty, src.is_some());
        let callable = (self.cx.adt_def(d).fields.first()).is_some_and(|f| f.name == "#call");
        let functions = !callable && self.fills_with(ty, src.is_some(), true);
        // At a site that takes a string, only one: the rest of the conversion takes any other value.
        let strings = std::mem::take(&mut self.string_fill) && functions;
        if !(objects || functions) {
            return;
        }
        let a = self.cx.adt_def(d);
        let fields: Vec<(String, bool)> = a
            .fields
            .iter()
            .map(|f| (f.name.clone(), f.optional || f.cell))
            .collect();
        let desc = Operand::Copy(proj(p, Proj::Field(1)));
        let data = Operand::Copy(proj(p, Proj::Field(0)));
        let tag = self.any_tag_of(desc.clone());
        // A function with properties (`#call` first, hir_encodings.md) comes from a function.
        let want = if callable { TAG_FUNCTION } else { TAG_OBJECT };
        let is = |lw: &mut Self, t: u64| {
            let c = cint(t as i128, Ty::U64);
            lw.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, tag.clone(), c))
        };
        let is_obj = match (objects, functions) {
            _ if strings => is(self, TAG_STRING),
            (true, false) => is(self, want),
            (false, _) => is(self, TAG_FUNCTION),
            (true, true) => {
                let (o, f) = (is(self, want), is(self, TAG_FUNCTION));
                self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::BitOr, o, f))
            }
        };
        let (fill, no) = (self.new_block(), self.new_block());
        self.branch(is_obj, fill, no);
        self.switch_to(fill);
        // The fill is a conversion site of its own (any_errors.rs `CastFail::site`), its drops
        // owed in a scope of its own: a member's failure drops what the fill owes at that point,
        // the members converted before it included, then goes to the blocks shared by the fill's
        // failures, which drop only what is outside it. Shared with the conversion's other
        // failures, a block made at the first member's failure missed what later members owed
        // (a converted member leaked when the next one failed).
        self.push_scope(super::ScopeKind::Block);
        let site = (self.cast_fail.site).replace((self.scopes.len() - 1, None, None));
        let getters = src.is_some_and(|(_, g)| !g.is_empty());
        let made = match self.any_memo {
            Some(m) if self.cx.boxed(ty) && !getters => {
                Some(self.fill_memo_or_box(m, (p, from), &data, ty, (out, done)))
            }
            _ => None,
        };
        // Until the object is built, a panic the program catches (a member's `TypeError`, the
        // stack check's `RangeError`) drops what this conversion holds on its way out: the value
        // it takes, and the members converted so far (#5093).
        // Owed, the value goes on every way out: a member's failure must not drop it again as
        // `cast_fail.drop`. A member converted in place names its own value there
        // (any_unbox_slow.rs `any_unbox_rest_here`, any_errors.rs `any_type_error_owning`), but
        // one through `Glue::AnyUnboxTry` (`any_unbox_try_pass`) leaves the caller's in it.
        let held = (self.cast_fail.drop).take_if(|(q, t)| q == p && *t == from);
        let mut owed = vec![self.owe_drop(p.clone(), from)];
        if self.any_memo.is_some() {
            self.stop_if_stack_out(ty);
        }
        let any = self.cx.any_ty();
        let avt = self.cx.ty(any);
        let names: Vec<String> = fields.iter().map(|(n, _)| n.clone()).collect();
        let known = self.known_source(&desc, ty, &names);
        let tys = self.cx.adt_field_tys(ty);
        let filling = self.record_fill;
        self.record_fill += 1;
        let copied = std::mem::replace(&mut self.copied_members, true);
        // No route for a trap's error out of the conversion: in a program with proxies (known
        // from the second pass of lowering on) the fill is not made.
        let routes = std::mem::replace(&mut self.proxy_routes, false);
        let mut ops = vec![];
        let mut flags = vec![];
        for (i, ((name, optional), fty)) in fields.iter().zip(tys).enumerate() {
            let tmp = Place::local(self.temp(avt));
            if i == 0 && callable {
                // The function itself, checked as the call signature's type.
                let f = self.share_value(Operand::Copy(p.clone()), any);
                self.assign(tmp.clone(), Rvalue::Use(f));
                ops.push(self.any_unbox_member(&tmp, fty));
                continue;
            }
            // Read from an object of a known type without a box (any_known_source.rs).
            let read = match &known {
                Some(k)
                    if src.is_none()
                        && !self.cx.is_unit(fty)
                        && self.cx.cell_field(ty, i as u32).is_none() =>
                {
                    let vt = self.cx.ty(fty);
                    let (val, read) = (Place::local(self.temp(vt)), self.new_block());
                    self.known_member((k, &data), (name, fty), &val, read)
                        .then_some((val, read))
                }
                _ => None,
            };
            let ta = self.addr(tmp.clone());
            let key = self.str_lit(name);
            let ka = self.operand_addr(key, Ty::Agg(crate::vir::STR_AGG));
            match src {
                Some((s, getters)) => {
                    // What the glue doesn't answer (`unsupported`) reads `undefined`.
                    self.any_nothing_into(hir::Nothing::Undefined, &tmp);
                    match getters.iter().find(|(n, _)| n == name) {
                        Some(&(_, g)) => self.fill_getter(&data, s, (name, g), &tmp),
                        None => {
                            self.direct_glue(Glue::AnyGet, s, vec![data.clone(), ka.clone(), ta]);
                        }
                    }
                }
                None => self.any_get_name(&data, &desc, name, (ka.clone(), ta)),
            }
            if !optional {
                let mut v = self.any_unbox_member(&tmp, fty);
                if let Some((val, read)) = read {
                    self.assign(val.clone(), Rvalue::Use(v));
                    self.goto(read);
                    self.switch_to(read);
                    v = Operand::Copy(val);
                }
                if !self.cx.is_unit(fty) {
                    let v = self.owe_value(v, fty, &mut owed);
                    ops.push(v);
                }
                continue;
            }
            // An optional member: absent while the object's reads as `undefined`.
            let vt = self.cx.ty(fty);
            let flag = Place::local(self.temp(Ty::Bool));
            let (val, direct) = match read {
                Some((val, read)) => (val, Some(read)),
                None => (Place::local(self.temp(vt)), None),
            };
            let t = self.any_tag_of(Operand::Copy(proj(&tmp, Proj::Field(1))));
            let undef = cint(super::any::TAG_UNDEFINED as i128, Ty::U64);
            let missing = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, t, undef));
            let (absent, present, join) = (self.new_block(), self.new_block(), self.new_block());
            self.branch(missing, absent, present);
            self.switch_to(absent);
            self.drop_glue(tmp.clone(), any);
            let none = match self.cx.hir.any_impl().filter(|_| self.cx.is_dynamic(fty)) {
                Some(imp) => self.dynamic_undefined_moved(imp, fty),
                None => self.none_value(fty),
            };
            self.assign(val.clone(), Rvalue::Use(none));
            // A key that holds `undefined` is one of the object's all the same (#7512).
            let keyed = self.cx.presence_slot(ty, i as u32).is_some() && !strings;
            let is = match keyed {
                true => self.converted_has((&data, &desc, src.map(|s| s.0)), &ka),
                false => Operand::Const(Const::Bool(false), Ty::Bool),
            };
            self.assign(flag.clone(), Rvalue::Use(is));
            self.goto(join);
            self.switch_to(present);
            let v = match self.cx.cell_field(ty, i as u32) {
                // Held out of line: a new cell holding the value.
                Some((cell, value)) => {
                    let inner = self.any_unbox_member(&tmp, value);
                    let obj = self.alloc_object_raw(cell);
                    let fp = self.field_place(&obj, cell, 0);
                    self.store(fp, inner);
                    Operand::Copy(obj)
                }
                None => self.any_unbox_member(&tmp, fty),
            };
            self.assign(val.clone(), Rvalue::Use(v));
            self.assign(
                flag.clone(),
                Rvalue::Use(Operand::Const(Const::Bool(true), Ty::Bool)),
            );
            self.goto(join);
            if let Some(read) = direct {
                self.switch_to(read);
                self.assign(
                    flag.clone(),
                    Rvalue::Use(Operand::Const(Const::Bool(true), Ty::Bool)),
                );
                self.goto(join);
            }
            self.switch_to(join);
            if !self.cx.is_unit(fty) {
                // A field held out of line holds its cell when present: not owed (it would leak on
                // a panic's way out, as before).
                if self.cx.cell_field(ty, i as u32).is_none() {
                    owed.push(self.owe_drop(val.clone(), fty));
                }
                ops.push(Operand::Copy(val));
            }
            if self.cx.presence_slot(ty, i as u32).is_some() {
                flags.push(Operand::Copy(flag));
            }
        }
        self.record_fill = filling;
        self.copied_members = copied;
        self.proxy_routes = routes;
        ops.extend(flags);
        // The object's key order, when `ty`'s objects carry one (key_order_word.rs).
        let keys_of = src.map(|(s, _)| s);
        ops.extend(self.fill_order_word((&data, &desc, keys_of), ty, &names));
        // The keys the object has that `ty` lacks, when it keeps them (extra_keys.rs).
        self.take_run(owed.remove(0));
        let extras = self.fill_extras((p, from), ty, known.as_ref());
        for key in owed {
            self.take_run(key);
        }
        self.cast_fail.drop = held.or(self.cast_fail.drop.take());
        match extras {
            Some(e) => ops.push(e),
            None => self.drop_glue(p.clone(), from),
        }
        let v = match made {
            Some((b, key)) => {
                self.take_run(key);
                self.fill_box(b, ty, ops)
            }
            None => self.filled_object(ty, ops),
        };
        // Nothing is owed any more: the scope drops nothing.
        self.pop_scope();
        self.cast_fail.site = site;
        self.assign(out.clone(), Rvalue::Use(v));
        self.goto(done);
        self.switch_to(no);
    }

    /// The members of the union `ty` (`n` variants) that an object of another type may be built as.
    pub(super) fn filled_members(&mut self, ty: TyId, n: u32) -> Vec<(u32, TyId)> {
        (0..n)
            .filter_map(|v| match self.cx.variant_tys(ty, v)[..] {
                [pt] if self.object_fills(pt, false) => Some((v, pt)),
                _ => None,
            })
            .collect()
    }

    /// In `AnyTo` to the union `ty` (`n` variants) of the `any` at `p` (of type `from`, owned)
    /// that holds none of its members, in a program without proxies: an object of another type
    /// built as the first member it fits (any_union_object.rs) of those [`Self::any_object_fill`]
    /// fills, into `out`, and on to `done`, as sema's conversion of a union in the program's own code does member by member
    /// (`o as Leaf | string`). Glue converts a union this way where the target is a type
    /// argument (`cur as T` of an array view's element, #5312); anything else goes on in the
    /// current block. With proxies it is a view (any_view.rs `union_object_view`).
    pub(super) fn union_object_fill(
        &mut self,
        p: &Place,
        from: TyId,
        ty: TyId,
        n: u32,
        out: &Place,
        done: BlockId,
    ) {
        let members = self.filled_members(ty, n);
        let wide = members.len() > WIDE && from == self.cx.any_ty();
        self.union_object_member(p, ty, &members, |lw, v, pt| {
            let vt = lw.cx.ty(pt);
            let val = Place::local(lw.temp(vt));
            let made = lw.new_block();
            match wide.then(|| lw.fills_by_tag(p, pt)).flatten() {
                Some(is) => {
                    let (fill, no) = (lw.new_block(), lw.new_block());
                    lw.branch(is, fill, no);
                    lw.switch_to(fill);
                    lw.converted_by(ConvertedBy::Fill, p, pt, &val, made);
                    if !lw.dead() {
                        lw.goto(no);
                    }
                    lw.switch_to(no);
                }
                None => lw.any_object_fill(p, (from, None), pt, &val, made),
            }
            let other = lw.new_block();
            lw.goto(other);
            lw.switch_to(made);
            lw.union_member_into(ty, v, val, out);
            lw.goto(done);
            lw.switch_to(other);
        });
    }
}

/// A union of more object types than this converts to each by a function of its own (`Glue::AnyFill`):
/// written out, a hundred of them were one function of 100,000 lines, which the code generator holds
/// whole.
const WIDE: usize = 8;

impl FnLower<'_, '_> {
    /// Is the `any` at `p` one that [`Self::any_object_fill`] builds a `ty` from? `None` where it builds
    /// none, or one of a function with properties.
    fn fills_by_tag(&mut self, p: &Place, ty: TyId) -> Option<Operand> {
        let (d, _) = self.plain_adt(ty)?;
        let (objects, functions) = (
            self.object_fills(ty, false),
            self.fills_with(ty, false, true),
        );
        let callable = (self.cx.adt_def(d).fields.first()).is_some_and(|f| f.name == "#call");
        if callable || !objects {
            return None;
        }
        let tag = self.any_tag_of(Operand::Copy(proj(p, Proj::Field(1))));
        // The last two (any.rs).
        let (op, least) = match functions {
            true => (BinOp::Ge, TAG_FUNCTION),
            false => (BinOp::Eq, TAG_OBJECT),
        };
        let least = cint(least as i128, Ty::U64);
        Some(self.rvalue_temp(Ty::Bool, Rvalue::Binary(op, tag, least)))
    }

    /// In a conversion's glue, before the members of the object at `data` are converted to build
    /// a `ty` (boxed): a new box, recorded in the memo (any_memo.velt), which the members'
    /// conversions find if they reach the object again (a cycle, #2422), and which
    /// [`Self::fill_box`] fills; or, where the conversion already built one from it as a `ty`, the
    /// new box freed, a new reference to that one written to `out`, the `any` at `p` (of type
    /// `from`) dropped, then on to `done`. A member
    /// conversion that panics leaves the box unfilled and unreleased: nothing drops it.
    fn fill_memo_or_box(
        &mut self,
        memo: vir::Local,
        (p, from): (&Place, TyId),
        data: &Operand,
        ty: TyId,
        (out, done): (&Place, BlockId),
    ) -> (Operand, vir::Local) {
        let at = self.as_usize(Operand::Copy(Place::local(memo)));
        let src = self.as_usize(data.clone());
        // The type's stable spelling hashed, not its `TyId`: the id numbers types in the order
        // std is loaded, so the program's VIR would differ with std loaded up front or on demand.
        let id = cint(
            i128::from(crate::tls::stable_id(&self.cx.type_key(ty))),
            Ty::U64,
        );
        let payload = self.cx.payload_ty(ty);
        let b = self.counted_alloc_of(payload, ty);
        let made = self.as_usize(b.clone());
        let found = hooks::any_memo_take(
            self,
            Construct::Dynamic,
            hty::USize::arg(at),
            hty::USize::arg(src),
            hty::U64::arg(id),
            hty::USize::arg(made),
        )
        .emit(self)
        .op();
        let zero = cint(0, Ty::U64);
        let seen = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Ne, found.clone(), zero));
        let (hit, miss) = (self.new_block(), self.new_block());
        self.branch(seen, hit, miss);
        self.switch_to(hit);
        self.counted_free(b.clone(), payload);
        let obj = self.cast_to(found, Ty::U64, Ty::Ptr);
        let v = self.share_value(obj, ty);
        self.drop_glue(p.clone(), from);
        self.assign(out.clone(), Rvalue::Use(v));
        self.goto(done);
        self.switch_to(miss);
        // A member's conversion that panics, caught, leaves the box unfilled: its reference goes
        // on the way out, and the box with it if no member's object took one (#2422's review).
        // Its contents are not dropped: nothing was written there.
        let key = self.copy_to_temp(b.clone(), Ty::Ptr);
        let release: super::cleanup::Awaited = std::rc::Rc::new(move |lw| {
            lw.release_unfilled(Operand::Copy(Place::local(key)), ty);
        });
        self.own_run(key, release.clone(), release);
        (b, key)
    }

    /// Register the drop of the value at `place` (of type `t`) for a panic's way out of the
    /// conversion, until [`take_run`](Self::take_run) with the key returned.
    pub(super) fn owe_drop(&mut self, place: Place, t: TyId) -> vir::Local {
        let key = self.temp(Ty::Bool);
        let drop: super::cleanup::Awaited =
            std::rc::Rc::new(move |lw| lw.drop_glue(place.clone(), t));
        self.own_run(key, drop.clone(), drop);
        key
    }

    /// The converted member `v` (of type `t`) in a local of its own, owed as
    /// [`owe_drop`](Self::owe_drop) says.
    pub(super) fn owe_value(&mut self, v: Operand, t: TyId, owed: &mut Vec<vir::Local>) -> Operand {
        let vt = self.cx.ty(t);
        let l = self.copy_to_temp(v, vt);
        owed.push(self.owe_drop(Place::local(l), t));
        Operand::Copy(Place::local(l))
    }

    /// Release the reference to the unfilled box `b` of the boxed type `ty`, freeing the box
    /// (not its contents) with the last.
    fn release_unfilled(&mut self, b: Operand, ty: TyId) {
        let payload = self.cx.payload_ty(ty);
        let weak = self.cx.weak_capable(ty);
        let q = b.clone();
        self.release_of(b, ty, weak, |lw| lw.counted_free(q, payload));
    }

    /// The box `b` of [`Self::fill_memo_or_box`], given its fields `ops` (as `filled_object`).
    fn fill_box(&mut self, b: Operand, ty: TyId, ops: Vec<Operand>) -> Operand {
        let payload = self.cx.payload_ty(ty);
        let Ty::Agg(a) = payload else {
            super::ice("an object type that is no aggregate")
        };
        let bp = self.operand_place(b.clone(), Ty::Ptr);
        self.assign(proj(&bp, Proj::Deref(payload)), Rvalue::Aggregate(a, ops));
        b
    }

    /// Can an object of the object type `ty` be built from another object's members
    /// ([`Self::any_object_fill`])? `direct`: read through the source type's own glue, so the
    /// program's `any` tables need no member slots.
    pub(super) fn object_fills(&mut self, ty: TyId, direct: bool) -> bool {
        self.fills_with(ty, direct, false)
    }

    /// `object_fills`, from a function's properties where `function` says so: a function is
    /// never a view, so in a program with proxies too.
    fn fills_with(&mut self, ty: TyId, direct: bool, function: bool) -> bool {
        let Some((d, _)) = self.plain_adt(ty) else {
            return false;
        };
        let a = self.cx.adt_def(d);
        // A `struct` is a value: never a proxy's target nor a view, so it is filled in a
        // program with proxies too (#4383).
        let value =
            a.kind == hir::AdtKind::Struct && self.cx.value_struct(ty) && !self.cx.c_struct(ty);
        // With proxies an object of another type becomes a view instead (any_view.rs), and a
        // trap's error would need a route out of the conversion. A function with properties
        // has no view (`add_proxiable`): it is filled from the function.
        let viewless = value || function || self.cx.is_function_object(ty);
        !((self.cx.hir.dyn_members().is_none() && !direct)
            || self.cx.uncopied(ty)
            || (self.cx.boxing.proxies_anywhere.get() && !viewless)
            || self.record_fill >= super::any_record::FILL_DEPTH
            || !(a.kind == hir::AdtKind::Anon || value)
            // An `{}` where the program reads all of its keys (extra_keys.rs).
            || (a.fields.is_empty() && self.cx.extras_slot(ty).is_none())
            || (a.fields.iter().enumerate())
                .any(|(i, f)| f.name.starts_with('#') && (i, f.name.as_str()) != (0, "#call"))
            || self.prelude_record(ty).is_some())
    }

    /// Read member `name`, the getter `def` of the class `src`, of the object at `data` into the
    /// `any` at `out` by calling the getter (any_cast_lacks.rs `plain_getter`), through the
    /// object's vtable at `slot` when a class overrides it; `out` keeps what it holds when the
    /// getter can't be called from here.
    fn fill_getter(
        &mut self,
        data: &Operand,
        src: TyId,
        (name, (def, slot)): (&str, Getter),
        out: &Place,
    ) {
        let Some(owner) = self.cx.fn_def(def).self_ty else {
            return;
        };
        let m = hir::DynMember {
            name: name.to_string(),
            kind: hir::DynMemberKind::Getter,
            def,
            owner,
            rest: false,
        };
        let Some(r) = self.ready_with(src, &m, false) else {
            return;
        };
        let obj = self.temp(Ty::Ptr);
        self.assign(Place::local(obj), Rvalue::Use(data.clone()));
        let Some(slot) = slot else {
            let this = self.any_this(obj, src);
            return self.any_invoke(&r, this, vec![], out);
        };
        let modes: Vec<hir::PassMode> = (self.cx.fn_def(def).params.iter())
            .map(|p| p.mode)
            .collect();
        let o = Operand::Copy(Place::local(obj));
        let vt = self.obj_vtable(o.clone(), src);
        let entry = self.dispatch(vt, i128::from(slot));
        let v = self.call_ptr(entry, o, &[], Some(&modes), (r.ret, None, None));
        self.any_box_result(v, &r, out);
    }

    /// Has the object `data` of the table `desc` that is converted, or of the type `src` where that is
    /// known, the key at `key`, which reads as `undefined`? What its glue can't tell counts as no, and so
    /// does a table without the slot ([`Cx::may_keep_undefined`]).
    fn converted_has(
        &mut self,
        (data, desc, src): (&Operand, &Operand, Option<TyId>),
        key: &Operand,
    ) -> Operand {
        let no = Operand::Const(Const::Bool(false), Ty::Bool);
        let args = vec![data.clone(), key.clone(), cint(0, Ty::Ptr)];
        let yes = cint(HAS_YES, Ty::U8);
        if let Some(s) = src {
            if !self.cx.may_keep_undefined(s) {
                return no;
            }
            let st = self.direct_glue(Glue::AnyHas, s, args);
            return self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, st, yes));
        }
        self.cx.note_std_use(KEEPS_UNDEFINED);
        let has = Place::local(self.temp(Ty::Bool));
        self.assign(has.clone(), Rvalue::Use(no));
        let slot = self.dispatch(desc.clone(), SLOT_HAS);
        let null = Rvalue::Binary(BinOp::Eq, slot, cint(0, Ty::Ptr));
        let null = self.rvalue_temp(Ty::Bool, null);
        let (ask, done) = (self.new_block(), self.new_block());
        self.branch(null, done, ask);
        self.switch_to(ask);
        let st = self.any_slot(desc.clone(), SLOT_HAS, args, vec![Ty::Ptr; 3]);
        self.assign(has.clone(), Rvalue::Binary(BinOp::Eq, st, yes));
        self.goto(done);
        self.switch_to(done);
        Operand::Copy(has)
    }

    /// Call the glue `g` of the type `src` directly, not through an `any`'s descriptor; its
    /// status.
    pub(super) fn direct_glue(&mut self, g: Glue, src: TyId, args: Vec<Operand>) -> Operand {
        let f = self.cx.func(Work::Glue(g, src));
        let st = Place::local(self.temp(Ty::U8));
        self.call(Callee::Func(f), args, Some(st.clone()), false);
        Operand::Copy(st)
    }

    /// A pattern binds member `i` of the object type `ty`, a `never` (#3121): no value is one,
    /// so the program stops with sema's `TypeError` for a read of it (`never_field_read`).
    pub(super) fn never_member_bound(&mut self, ty: TyId, i: u32) {
        let name = match self.plain_adt(ty) {
            Some((d, _)) => self.cx.adt_def(d).fields[i as usize].name.clone(),
            None => format!("{i}"),
        };
        let on = self.any_target_name(ty);
        self.panic_msg(&format!(
            "TypeError: `{name}` of a `{on}` is `never`: no value is one to read"
        ));
    }
}
