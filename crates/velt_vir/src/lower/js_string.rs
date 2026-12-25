//! `String(x)` of an object, as JavaScript writes it (#613): a class instance through its
//! `toString()` (sema calls it where it knows the class; here it is the `to_string` hook, for
//! generic code), else `Object.prototype.toString`'s `[object Object]`, or `[object Name]` for
//! std's classes, as Node's built-ins write their `Symbol.toStringTag` (`[object Map]`,
//! `[object Headers]`). An error is a class with a `toString()` (the prelude `Error`'s,
//! `name: message`), a union by its member (an array member as `Array.prototype.toString`
//! writes it), and everything else (enums, `JsonValue`) is written by the format glue.

use velt_sema::hir::{self, TyId, TyKind};

use super::hook_calls::{self as hooks, ty, HookTy};
use super::hooks::Hook;
use super::{FnLower, ScopeKind};
use crate::lower::record::Overview;
use crate::vir::{Operand, Place, Ty, STR_AGG};

impl FnLower<'_, '_> {
    /// Is an option's payload of type `e` written by [`Self::push_js_object`]: an object, a union
    /// with an object or list member, or an option of one?
    fn js_object_payload(&mut self, e: TyId) -> bool {
        match self.cx.kind(e) {
            TyKind::Option(inner, _) => self.js_object_payload(inner),
            _ => {
                self.js_object(e)
                    || self.cx.is_union(e) && (self.union_has_object(e) || self.union_js_list(e))
            }
        }
    }

    /// Append JS's `String(x)` of the object (or `null`) at `place` (of type `ty`) to the
    /// builder at `buf`; false (nothing written) if `ty` is not an object written that way.
    pub(super) fn push_js_object(&mut self, buf: &Operand, place: &Place, ty: TyId) -> bool {
        if self.cx.is_dynamic(ty) {
            return self.push_dyn_error(buf, place, ty);
        }
        if let TyKind::Option(e, n) = self.cx.kind(ty) {
            // An object, or a union with an object member (`number | VNode | undefined`), also
            // inside another option (`{ v: string } | null | undefined`, #1286).
            if !self.js_object_payload(e) {
                return false;
            }
            let (some_bb, none_bb, done) = (self.new_block(), self.new_block(), self.new_block());
            let some = self.option_is_some(place, ty);
            self.branch(some, some_bb, none_bb);
            self.switch_to(none_bb);
            self.push_text(buf, n.word());
            self.goto(done);
            self.switch_to(some_bb);
            let payload = self.some_payload(place, ty);
            self.push_js_object(buf, &payload, e);
            self.goto(done);
            self.switch_to(done);
            return true;
        }
        let lists = self.cx.is_union(ty) && self.union_js_list(ty);
        if lists || (self.cx.is_union(ty) && self.union_has_object(ty)) {
            // The active member, as JS writes it: an object member as `[object Object]`, an
            // array or tuple member as `Array.prototype.toString` does (`1,2`, #1274).
            self.for_each_variant(place, ty, |lw, v, parts| {
                if let Some(l) = lw.variant_literal(ty, v) {
                    lw.push_literal(buf, &l, false);
                }
                for (pp, pt) in parts {
                    if !lw.push_js_object(buf, &pp, pt) {
                        lw.push_js_string(buf, &pp, pt);
                    }
                }
            });
            return true;
        }
        if !self.js_object(ty) {
            return false;
        }
        if self.holds_view(ty) {
            // A view of a nothing (any_view.rs) is written as that nothing.
            let p = Operand::Copy(place.clone());
            let nil = self.view_nothing(p.clone(), true);
            let (yes, no, done) = (self.new_block(), self.new_block(), self.new_block());
            self.branch(nil, yes, no);
            self.switch_to(yes);
            let null = self.view_nothing(p, false);
            let (n, u) = (self.new_block(), self.new_block());
            self.branch(null, n, u);
            for (b, word) in [(n, "null"), (u, "undefined")] {
                self.switch_to(b);
                self.push_text(buf, word);
                self.goto(done);
            }
            self.switch_to(no);
            let concat = self.concat_hint;
            let other = &mut |lw: &mut Self| lw.push_object_text(buf, place, ty);
            self.push_view_text(buf, place, concat, other);
            self.goto(done);
            self.switch_to(done);
            return true;
        }
        self.push_object_text(buf, place, ty);
        true
    }

    /// An array element of the type `ty` that may hold a view (any_view.rs) at `place`, written
    /// as the object it views ([`Self::push_view_text`]), a view of a nothing as `join` writes
    /// `null` and `undefined`: as nothing (#4795). False for a type that holds none.
    pub(super) fn push_view_element(&mut self, buf: &Operand, place: &Place, ty: TyId) -> bool {
        if !self.holds_view(ty) {
            return false;
        }
        let nil = self.view_nothing(Operand::Copy(place.clone()), true);
        let (some, done) = (self.new_block(), self.new_block());
        self.branch(nil, done, some);
        self.switch_to(some);
        // Another object, a `Proxy` too, as the element's type is written (`[object Object]`).
        let tag = self.object_tag(ty);
        self.push_view_text(buf, place, false, &mut |lw| match tag {
            Some(tag) => lw.push_tagged(buf, place, ty, tag),
            None => lw.push_js_string(buf, place, ty),
        });
        self.goto(done);
        self.switch_to(done);
        true
    }

    /// For a view of an object of another type (any_view.rs) at `place`, `String(x)` of the
    /// object it views as an `any` (`anyString`): its own `toString`, `[Symbol.toPrimitive]` or
    /// `[Symbol.toStringTag]`, as in Node (#4795); `other` writes any other value, after a test
    /// of a bit, as a program without views writes it. `concat`: the value is an operand of `+`
    /// (`ConcatToString`), written with the hint `"default"` (`anyConcatText`: `valueOf` first);
    /// `join` writes its elements with the string hint also under `+`. Sema demands the hooks in
    /// a program checked for views.
    pub(super) fn push_view_text(
        &mut self,
        buf: &Operand,
        place: &Place,
        concat: bool,
        other: &mut dyn FnMut(&mut Self),
    ) {
        if !self.any_text_loaded(concat) {
            return other(self);
        }
        let tagged = self.proxy_tagged(Operand::Copy(place.clone()));
        let (proxy, plain, done) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(tagged, proxy, plain);
        self.switch_to(proxy);
        let held = self.view_target_of(Operand::Copy(place.clone()));
        let (view, not_view) = (self.new_block(), self.new_block());
        self.branch(held.0, view, not_view);
        self.switch_to(view);
        self.push_any_text(buf, held.1, concat);
        if !self.dead() {
            self.goto(done);
        }
        // `other` is lowered twice, and takes the hint when it writes the object.
        let hint = self.concat_hint;
        for b in [not_view, plain] {
            self.switch_to(b);
            self.concat_hint = hint;
            other(self);
            self.goto(done);
        }
        self.switch_to(done);
    }

    /// Is the hook [`Self::push_any_text`] calls part of the program?
    fn any_text_loaded(&mut self, concat: bool) -> bool {
        let hook = match concat {
            true => velt_common::std_hook!(any_concat_text),
            false => velt_common::std_hook!(any_string),
        };
        self.cx.std_hook_if_loaded(hook).is_some()
    }

    /// The class instance at `place` (of type `ty`) written as `String(x)` of an `any` holding it
    /// is (`anyString`; `concat`: `anyConcatText`), where its class, or a subclass's instance it
    /// may be, has a `[Symbol.toPrimitive]` (#5402), or an interface value is. False (nothing written) for any other type.
    /// Sema demands the hooks where a program with such a class writes a list or a union.
    pub(super) fn push_by_primitive(
        &mut self,
        buf: &Operand,
        place: &Place,
        ty: TyId,
        concat: bool,
    ) -> bool {
        // An interface value, a type parameter's instantiation: its class says what it is.
        let iface = matches!(self.cx.kind(ty), TyKind::Dyn(..)) && !self.cx.is_dynamic(ty);
        if !(iface || self.may_have_primitive(ty)) || !self.any_text_loaded(concat) {
            return false;
        }
        let any = self.cx.any_ty();
        let vt = self.cx.ty(any);
        let held = Place::local(self.temp(vt));
        let v = self.share_value(Operand::Copy(place.clone()), ty);
        self.any_box_into(v, ty, &held);
        self.push_any_text(buf, held, concat);
        true
    }

    /// Has the class `ty` a `[Symbol.toPrimitive]`, its own, inherited, or one a subclass
    /// declares?
    pub(super) fn may_have_primitive(&mut self, ty: TyId) -> bool {
        let TyKind::Adt(d, _) = self.cx.kind(ty) else {
            return false;
        };
        self.cx.is_class(ty)
            && (self.own_to_primitive(ty)
                || self.cx.has_subclasses(d) && self.cx.primitive_below(d))
    }

    /// The text of the `any` at `held` (owned, dropped here) with the string hint, or with
    /// `"default"` when `concat`.
    fn push_any_text(&mut self, buf: &Operand, held: Place, concat: bool) {
        let at = self.text_site();
        let a = ty::Any::arg(self.addr(held.clone()));
        let at = ty::Str::arg(self.addr(at));
        // The result is dropped here, on the one path that has it, not with the statement's
        // temporaries; the scope is the call's own (a glue function has none).
        self.push_scope(ScopeKind::Temps);
        // Dropped with the scope, also where the call throws.
        let any = self.cx.any_ty();
        self.own_place(held, any);
        let text = match concat {
            true => hooks::any_concat_text(self, a, at).emit_fault(self),
            false => hooks::any_string(self, a, at).emit_fault(self),
        };
        if let Operand::Copy(s) = &text {
            self.take_temp(s);
        }
        self.pop_scope();
        if let (false, Operand::Copy(s)) = (self.dead(), text) {
            let sp = self.addr(s.clone());
            self.push_str(buf, sp);
            let str_ = self.cx.str_ty();
            self.drop_glue(s, str_);
        }
    }

    /// This location as text, for a text hook's stops (known when lowering).
    fn text_site(&mut self) -> Place {
        let text = self
            .panic_loc()
            .filter(|l| *l != super::srcloc::ARG_LOC)
            .and_then(|l| self.cx.locs.as_ref().map(|m| m.describe(l)))
            .unwrap_or_else(|| "an unknown location".into());
        let at = self.str_lit(&text);
        Place::local(self.copy_to_temp(at, Ty::Agg(STR_AGG)))
    }

    /// `push_js_object` of the object (no nothing) at `place` of the type `ty`. Under a
    /// `ConcatToString` (`concat_hint`), the object's class's entry comes first: a subclass's
    /// `valueOf()` runs before `ty`'s own `toString()`.
    fn push_object_text(&mut self, buf: &Operand, place: &Place, ty: TyId) {
        if self.push_by_primitive(buf, place, ty, self.concat_hint) {
            return;
        }
        if self.concat_hint {
            let plain = |lw: &mut Self| {
                if !lw.push_to_string(buf, place, ty) {
                    lw.push_object_tag(buf, place, ty);
                }
            };
            if self.push_sub_to_string(buf, place, ty, plain) {
                return;
            }
        }
        if self.push_to_string(buf, place, ty) {
            return;
        }
        if self.push_sub_to_string(buf, place, ty, |lw| lw.push_object_tag(buf, place, ty)) {
            return;
        }
        self.push_object_tag(buf, place, ty);
    }

    /// JS's `Object.prototype.toString` of the object at `place` (of type `ty`):
    /// `[object Object]`, `[object Map]`, ...
    fn push_object_tag(&mut self, buf: &Operand, place: &Place, ty: TyId) {
        let std = match self.cx.kind(ty) {
            TyKind::Adt(d, _) => self
                .cx
                .adt_def(d)
                .name
                .starts_with(velt_common::std_modules::CANONICAL_PREFIX),
            _ => false,
        };
        if self.prelude_record(ty).is_some() && self.cx.hir.null_proto_records() {
            // A record made by `Object.create(null)` has no `toString` or `valueOf`: Node's
            // `TypeError` (its map is marked, std/prelude/map.velt `[RECORD_MARK_NULL_PROTO]`).
            let map_ty = self.cx.adt_field_tys(ty)[0];
            let map = self.field_place(place, ty, 0);
            let np = self.null_proto_mark(&map, map_ty);
            let (bad, ok) = (self.new_block(), self.new_block());
            self.branch(np, bad, ok);
            self.switch_to(bad);
            self.fault_type_error("Cannot convert object to primitive value");
            self.goto(ok);
            self.switch_to(ok);
        }
        let tag = match self.prelude_record(ty).is_some() || !std {
            // A subclass of `Map` or `Set` keeps its base's `Symbol.toStringTag`.
            true => match self.collection_subclass(ty) {
                Some((base, _)) => self.cx.type_name(base),
                None => "Object".to_string(),
            },
            false => self.cx.type_name(ty),
        };
        self.push_text(buf, &format!("[object {tag}]"));
    }

    /// Append the class object at `place` (of type `ty`) through its `toString()` (the
    /// `to_string` hook, dispatched through the vtable); false (nothing written) if `ty` has no
    /// such hook.
    pub(super) fn push_to_string(&mut self, buf: &Operand, place: &Place, ty: TyId) -> bool {
        if !self.js_object(ty) {
            return false;
        }
        let Some(m) = self.hook(ty, Hook::ToString) else {
            return false;
        };
        let (res, rty) = self.call_hook(m, Operand::Copy(place.clone()), ty, None);
        let s = self.addr(res.clone());
        self.push_str(buf, s);
        self.drop_glue(res, rty);
        true
    }

    /// `String(x)` of the `any` / `unknown` at `place` (of type `ty`) when it may hold an error
    /// (#1242): an instance of the prelude's `Error` (or of a subclass) through its `toString()`
    /// (`Error: boom`, or a subclass's own), anything else as the format glue writes it. False
    /// (nothing written) in a program without the prelude's `Error`.
    fn push_dyn_error(&mut self, buf: &Operand, place: &Place, ty: TyId) -> bool {
        let Some(err) = self.cx.prelude_error() else {
            return false;
        };
        let ety = self.cx.intern(TyKind::Adt(err, vec![]));
        if self.hook(ety, Hook::ToString).is_none() {
            return false;
        }
        let (err_bb, other_bb, done) = (self.new_block(), self.new_block(), self.new_block());
        let is_err = self.instance_test(place, ty, err);
        self.branch(is_err, err_bb, other_bb);
        self.switch_to(err_bb);
        let obj = self.downcast_place(place.clone(), (ty, ety));
        self.push_to_string(buf, &obj, ety);
        self.goto(done);
        self.switch_to(other_bb);
        self.format_top(buf, place, ty);
        self.goto(done);
        self.switch_to(done);
        true
    }

    /// Is `ty` a class, struct or object type that `String(x)` writes as JS does (not a
    /// `JsonValue`)?
    fn js_object(&mut self, ty: TyId) -> bool {
        let TyKind::Adt(d, _) = self.cx.kind(ty) else {
            return false;
        };
        matches!(self.cx.hir.def(d), hir::Def::Adt(_)) && !self.cx.is_json_value(ty)
    }

    /// Does union `ty` have a member [`js_object`](Self::js_object) writes?
    /// Does the union `ty` have an array or tuple member, and none that holds `ty` again? A
    /// recursive union (`type Child = string | Child[]`) is left to the format glue: its arrays
    /// would be written inline without end.
    fn union_js_list(&mut self, ty: TyId) -> bool {
        let TyKind::Adt(d, _) = self.cx.kind(ty) else {
            return false;
        };
        let n = self.cx.enum_def(d).variants.len() as u32;
        let members: Vec<TyId> = (0..n).flat_map(|k| self.cx.variant_tys(ty, k)).collect();
        members
            .iter()
            .any(|m| matches!(self.cx.kind(*m), TyKind::Array(_) | TyKind::Tuple(_)))
            && !members.iter().any(|m| self.holds_type(*m, ty, 0))
    }

    /// Does a value of `t` hold a `target` (through arrays, tuples, nullables and unions)?
    /// Deep types count as holding it.
    fn holds_type(&mut self, t: TyId, target: TyId, depth: u32) -> bool {
        if t == target || depth > 8 {
            return true;
        }
        match self.cx.kind(t) {
            TyKind::Array(e) | TyKind::Option(e, _) => self.holds_type(e, target, depth + 1),
            TyKind::Tuple(ts) => ts
                .into_iter()
                .any(|e| self.holds_type(e, target, depth + 1)),
            TyKind::Adt(d, _) if self.cx.is_union(t) => {
                let n = self.cx.enum_def(d).variants.len() as u32;
                let ms: Vec<TyId> = (0..n).flat_map(|k| self.cx.variant_tys(t, k)).collect();
                ms.into_iter()
                    .any(|m| self.holds_type(m, target, depth + 1))
            }
            _ => false,
        }
    }

    fn union_has_object(&mut self, ty: TyId) -> bool {
        let members = self.union_members(ty);
        members.into_iter().any(|p| self.js_object(p))
    }

    /// Is `ty` a union with an array or tuple member, which `String(x)` writes as a JS list?
    pub(super) fn union_has_list(&mut self, ty: TyId) -> bool {
        let members = self.union_members(ty);
        members.into_iter().any(|p| self.writes_js_list(p))
    }

    /// The payload types of union `ty`'s members (none if `ty` is not a union).
    pub(super) fn union_members(&mut self, ty: TyId) -> Vec<TyId> {
        if !self.cx.is_union(ty) {
            return vec![];
        }
        let TyKind::Adt(d, args) = self.cx.kind(ty) else {
            return vec![];
        };
        let payloads: Vec<TyId> = self
            .cx
            .enum_def(d)
            .variants
            .iter()
            .flat_map(|v| v.payload.clone())
            .collect();
        payloads
            .into_iter()
            .map(|p| self.cx.subst(p, &args))
            .collect()
    }
}

/// The name of the prelude's `Error` class.
const PRELUDE_ERROR: &str = velt_common::std_item!(prelude_error, "Error");

impl super::Cx<'_> {
    /// The prelude's `Error` class, if the program has it.
    pub(super) fn prelude_error(&mut self) -> Option<hir::DefId> {
        crate::lower::record::answer("prelude_error", (), |o| self.find_prelude_error(o))
    }

    fn find_prelude_error(&mut self, o: Overview<'_>) -> Option<hir::DefId> {
        let hir = self.hir;
        *self.prelude_error.get_or_insert_with(|| {
            (0..hir.all_defs(o).len() as u32)
                .map(hir::DefId)
                .find(|&d| matches!(hir.def(d), hir::Def::Adt(a) if a.name == PRELUDE_ERROR))
        })
    }
}
