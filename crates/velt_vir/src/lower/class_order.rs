//! The key order a class object carries (velt_sema `key_order::ordered_classes`). Node's
//! object has no property for a field its class only declares (`declare x?: T`, a bodyless
//! `m?(): R`) until the program assigns one, and then lists it last, after the fields the
//! constructors defined. The objects of a hierarchy with such a field keep their own order in a
//! word right after their header, in key_order_word.rs's format, holding the field indices of
//! the object's class; the readers of an object with its own order (printing, keys, `for...in`,
//! spreads, JSON) list its keys by it. Every other class keeps its layout.
//!
//! A new object's word lists every field in declaration order. A derived class's initializers,
//! which run after its base constructor (that may have assigned a declared field), move that
//! class's own fields last; an assignment that makes a declared field present moves it last
//! (`FnLower::order_written`), as JavaScript adds the key then.

use rustc_hash::FxHashSet;
use velt_sema::hir::{DefId, TyId};
use velt_sema::key_order::ordered_classes;

use super::key_order_word::order_word;
use super::{cint, Cx, FnLower};
use crate::vir::{self, Operand, Place, Rvalue, Ty};

impl Cx<'_> {
    /// Do the objects of class `d` carry their own key order (module docs)?
    pub(super) fn class_order(&mut self, d: DefId) -> bool {
        self.ordered_classes().contains(&d)
    }

    /// The classes whose objects carry their own key order (built once).
    pub(super) fn ordered_classes(&mut self) -> &FxHashSet<DefId> {
        let hir = self.hir;
        self.lay.ordered.get_or_insert_with(|| ordered_classes(hir))
    }

    /// The VIR field index of the key order word of an object of class `d`, if it has one: right
    /// after the vtable pointer.
    pub(super) fn class_order_slot(&mut self, d: DefId) -> Option<u32> {
        self.class_order(d).then(|| self.has_header(d) as u32)
    }
}

impl FnLower<'_, '_> {
    /// The word of a new object of class `ty` (`obj` points to it): every field in declaration
    /// order. Nothing for a class whose objects carry none.
    pub(super) fn init_class_order(&mut self, obj: &Place, ty: TyId) {
        let Some(wp) = self.order_place(obj, ty) else {
            return;
        };
        let n = self.cx.adt_field_tys(ty).len() as u32;
        let w = order_word(&(0..n).collect::<Vec<_>>());
        self.assign(wp, Rvalue::Use(cint(w as i128, Ty::U64)));
    }

    /// Once the base constructor of the object `obj` points to (of class `ty`) has run: the
    /// fields from `from` on, which the classes below it define now, move last in its word, in
    /// declaration order, after any field the base constructor assigned (module docs).
    pub(super) fn class_order_after_base(&mut self, obj: &Place, ty: TyId, from: usize) {
        let n = self.cx.adt_field_tys(ty).len();
        if from >= n {
            return;
        }
        let Some(wp) = self.order_place(obj, ty) else {
            return;
        };
        for i in from..n {
            self.order_move_last(&wp, i as u32);
        }
    }

    /// Field index `index` moves last in the key order word at `wp`.
    pub(super) fn order_move_last(&mut self, wp: &Place, index: u32) {
        let f = self.cx.func(super::work::Work::KeyOrderMove);
        let w = Operand::Copy(wp.clone());
        let out = self.temp(Ty::U64);
        let i = cint(i128::from(index), Ty::U64);
        self.call(
            vir::Callee::Func(f),
            vec![w, i],
            Some(Place::local(out)),
            false,
        );
        self.assign(wp.clone(), Rvalue::Use(Operand::Copy(Place::local(out))));
    }
}
