//! `String(x)` of a list: arrays and tuples as JS's `Array.prototype.toString` writes them, also
//! inside an option or as a union's member ([`push_js_string`](FnLower::push_js_string)).
//!
//! An array whose element type reaches the array type again (`type C = string | C[]`, #1485)
//! would not end the inline expansion, so such an array is written by a glue function of its own
//! (`Glue::JsText`), which calls itself for the nested arrays. Other arrays are written inline.

use rustc_hash::FxHashSet;

use velt_sema::hir::{TyId, TyKind};

use super::super::glue::Glue;
use super::super::operand::proj;
use super::super::{cint, FnLower, ScopeKind};
use crate::vir::{BinOp, Const, Operand, Place, Proj, Rvalue, Terminator, Ty};

impl FnLower<'_, '_> {
    /// Append `String(x)` of the value at `place` (#757): JS's `Array.prototype.toString` for
    /// arrays and tuples (the elements joined with ",", nested arrays the same way, `null` as
    /// empty text), also as the active member of a union, the `console.log` text for
    /// everything else.
    pub(in crate::lower) fn push_js_string(&mut self, buf: &Operand, place: &Place, ty: TyId) {
        match self.cx.kind(ty) {
            TyKind::Array(e) => self.push_js_array(buf, place, ty, e),
            TyKind::Tuple(tys) => {
                // Writing one element may run the program's code, which may free what holds the
                // tuple (an array it grows): the others are read from a share.
                let runs = tys.len() > 1 && self.runs_text_method(ty);
                let mut held = place.clone();
                if runs {
                    self.push_scope(ScopeKind::Temps);
                    let shared = self.share_value(Operand::Copy(place.clone()), ty);
                    let shared = self.own_value(shared, ty);
                    held = self.place_of(shared, ty);
                }
                for (i, &t) in tys.iter().enumerate() {
                    if i > 0 {
                        self.push_text(buf, ",");
                    }
                    let p = self.field_place(&held, ty, i as u32);
                    self.push_js_element(buf, &p, t);
                }
                if runs {
                    self.pop_scope();
                }
            }
            TyKind::Option(e, n) if self.js_list_payload(e) => {
                let (some_bb, none_bb, done) =
                    (self.new_block(), self.new_block(), self.new_block());
                let some = self.option_is_some(place, ty);
                self.branch(some, some_bb, none_bb);
                self.switch_to(none_bb);
                self.push_text(buf, n.word());
                self.goto(done);
                self.switch_to(some_bb);
                let payload = self.some_payload(place, ty);
                self.push_js_string(buf, &payload, e);
                self.goto(done);
                self.switch_to(done);
            }
            // `string | string[]`: the active member, an array joined as above (#1485).
            TyKind::Adt(..) if self.union_has_list(ty) => {
                self.for_each_variant(place, ty, |lw, v, parts| {
                    if let Some(l) = lw.variant_literal(ty, v) {
                        lw.push_literal(buf, &l, false);
                    }
                    for (pp, pt) in parts {
                        lw.push_js_string(buf, &pp, pt);
                    }
                });
            }
            _ => self.format_top(buf, place, ty),
        }
    }

    /// The elements (of type `e`, writing one runs the program's code) of the array of content
    /// `arr`, which the caller keeps alive, with `sep` (the address of a string; `None`: ",")
    /// between them, as JavaScript's `join` reads them: as many as there are at the start, one
    /// that is gone when its turn comes written as nothing.
    pub(super) fn push_running_list(
        &mut self,
        buf: &Operand,
        arr: &Place,
        e: TyId,
        sep: Option<Operand>,
    ) {
        let len = Operand::Copy(proj(arr, Proj::Field(1)));
        let start = self.rvalue_temp(Ty::U64, Rvalue::Use(len.clone()));
        let k = self.temp(Ty::U64);
        self.assign(Place::local(k), Rvalue::Use(cint(0, Ty::U64)));
        self.count_loop(k, start, |lw, k| {
            let first = lw.rvalue_temp(
                Ty::Bool,
                Rvalue::Binary(BinOp::Eq, k.clone(), cint(0, Ty::U64)),
            );
            let (sep_bb, elem_bb) = (lw.new_block(), lw.new_block());
            lw.branch(first, elem_bb, sep_bb);
            lw.switch_to(sep_bb);
            match &sep {
                Some(a) => lw.push_str(buf, a.clone()),
                None => lw.push_text(buf, ","),
            }
            lw.goto(elem_bb);
            lw.switch_to(elem_bb);
            let there = lw.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Lt, k.clone(), len));
            let (yes, next) = (lw.new_block(), lw.new_block());
            lw.branch(there, yes, next);
            lw.switch_to(yes);
            let p = lw.elem_place(arr, k, e);
            lw.push_js_element(buf, &p, e);
            if !lw.dead() {
                lw.goto(next);
            }
            lw.switch_to(next);
        });
    }

    /// Whether [`push_js_string`](Self::push_js_string) writes values of `ty` as a JS list.
    pub(in crate::lower) fn writes_js_list(&self, ty: TyId) -> bool {
        matches!(self.cx.kind(ty), TyKind::Array(_) | TyKind::Tuple(_))
    }

    /// Whether an option's payload of type `e` is written as a JS list: an array or tuple, a
    /// union with one, or an option of one (`number[] | null | undefined`, #1286).
    fn js_list_payload(&mut self, e: TyId) -> bool {
        match self.cx.kind(e) {
            TyKind::Option(inner, _) => self.js_list_payload(inner),
            _ => self.writes_js_list(e) || self.union_has_list(e),
        }
    }

    /// Append JS's `Array.prototype.toString` of the array at `place` (of type `ty`, elements
    /// of type `e`): through its glue when the array may hold itself, else inline.
    pub(super) fn push_js_array(&mut self, buf: &Operand, place: &Place, ty: TyId, e: TyId) {
        if self.reaches_itself(ty) {
            let a = self.addr(place.clone());
            let (err, at) = self.text_error_slot(ty);
            let threw = self.call_glue(Glue::JsText, ty, vec![a, buf.clone(), at]);
            self.text_threw(ty, err, |_| threw);
            return;
        }
        self.push_js_array_inline(buf, place, ty, e);
    }

    /// The body of `Glue::JsText` for array type `ty`: the array at `*p` appended to the
    /// builder `buf`; true when an element's text threw, with the error in `*err`.
    pub(in crate::lower) fn js_text_body(
        &mut self,
        p: crate::vir::Local,
        (buf, err): (Operand, Operand),
        ty: TyId,
    ) {
        let place = self.deref_param(p, ty);
        let is = |threw| Operand::Const(Const::Bool(threw), Ty::Bool);
        self.text_catching(ty, (err, is(true)), |lw| {
            if let TyKind::Array(e) = lw.cx.kind(ty) {
                lw.push_js_array_inline(&buf, &place, ty, e);
            }
            lw.terminate(Terminator::Return(is(false)));
        });
    }

    /// The elements joined with ",", each as [`push_js_element`](Self::push_js_element) writes it.
    fn push_js_array_inline(&mut self, buf: &Operand, place: &Place, ty: TyId, e: TyId) {
        if self.runs_primitive(e) {
            // An element's `[Symbol.toPrimitive]` may replace the variable holding the array.
            self.push_scope(ScopeKind::Temps);
            let shared = self.share_value(Operand::Copy(place.clone()), ty);
            let shared = self.own_value(shared, ty);
            let held = self.place_of(shared, ty);
            let arr = self.content(&held, ty);
            self.push_running_list(buf, &arr, e, None);
            self.pop_scope();
            return;
        }
        let arr = self.content(place, ty);
        let len = Operand::Copy(proj(&arr, Proj::Field(1)));
        let k = self.temp(Ty::U64);
        self.assign(Place::local(k), Rvalue::Use(cint(0, Ty::U64)));
        self.count_loop(k, len, |lw, k| {
            let first = lw.rvalue_temp(
                Ty::Bool,
                Rvalue::Binary(BinOp::Eq, k.clone(), cint(0, Ty::U64)),
            );
            let (sep_bb, elem_bb) = (lw.new_block(), lw.new_block());
            lw.branch(first, elem_bb, sep_bb);
            lw.switch_to(sep_bb);
            lw.push_text(buf, ",");
            lw.goto(elem_bb);
            lw.switch_to(elem_bb);
            let p = lw.elem_place(&arr, k, e);
            lw.push_js_element(buf, &p, e);
        });
    }

    /// Does array type `ty` reach itself through its elements (arrays, tuples, nullable types
    /// and union members, which `String(x)` writes inline)?
    fn reaches_itself(&mut self, ty: TyId) -> bool {
        let TyKind::Array(e) = self.cx.kind(ty) else {
            return false;
        };
        let mut seen = FxHashSet::default();
        let mut work = vec![e];
        while let Some(t) = work.pop() {
            if t == ty {
                return true;
            }
            if !seen.insert(t) {
                continue;
            }
            match self.cx.kind(t) {
                TyKind::Array(e) | TyKind::Option(e, _) | TyKind::Shared(e) => work.push(e),
                TyKind::Tuple(tys) => work.extend(tys.iter().copied()),
                TyKind::Adt(..) => {
                    let members = self.union_members(t);
                    work.extend(members);
                }
                _ => {}
            }
        }
        false
    }
}
