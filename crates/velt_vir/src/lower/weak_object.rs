//! `object` as a `WeakMap` key, a `WeakSet` member and a `WeakRef` target (issue #926; owner
//! decision 3 on #1176), on the weak core of weak.rs.
//!
//! An `object` is a dynamic value `{ data, descriptor }`. Once a program uses `object` that way
//! (`Boxing::weak_object`), every concrete type a dynamic value holds is counted and
//! weak-capable (boxing/weak.rs), and every `any` table has one more word, [`SLOT_WEAK`]:
//!
//! | word | the value |
//! |---|---|
//! | 0 | cannot be weakly held: a primitive, `null` / `undefined`, or an object the conversion boxed (a tuple, a function value) |
//! | 1 | its data pointer is a counted, weak-capable object without trace glue |
//! | other | the same, and the word is the object's trace glue |
//!
//! The weak key is the data pointer, so a key keeps its identity through `any`, `unknown` and
//! `object`. A map whose key type is `object` has no key trace of its own: each `set` passes
//! the key's (std's `weakMapSetTraced` hook). The trace glue looks into dynamic values through
//! the same word, and into a function value the conversion boxed by its table (`trace_dyn_fn`),
//! so a `WeakMap<object, object>` whose values refer back to their keys (sigx's
//! raw → proxy cache) frees both once nothing else refers to either. A `WeakRef<object>` keeps
//! the target's descriptor with its slot (std's `weakRefNewWith` hook), from which `deref()`
//! rebuilds the `object`. Programs that never make `object` weak compile as before.
//!
//! An interface value as a key (`WeakMap<Instance, V>`, sigx's component instances) is keyed the
//! same way: its interface table keeps the `any` table of the concrete type in its name slot
//! (`Cx::any_table_entry`, as for a conversion to `any`), whose weak word says what the data
//! pointer is. A `WeakRef` of an interface keeps the interface table, from which `deref()`
//! rebuilds the interface value.
//!
//! A program whose cycles go through `any` values has the word too (`Cx::traces_any`), for the
//! cycle collector: there it says only how to trace the object the data pointer leads to.

use velt_sema::hir::{self, DefId, Nothing, TyId, TyKind};

use super::glue::Glue;
use super::hook_calls::{self as hooks, ty, Construct, HookTy};
use super::operand::proj;
use super::{cint, Cx, FnLower, Work};
use crate::lower::record::Overview;
use crate::vir::{BinOp, Const, Operand, Place, Proj, Rvalue, Terminator, Ty};

/// The weak slot of an `any` table (module docs), after the member slots (any_has.rs's 11).
pub(super) const SLOT_WEAK: i128 = 12;

/// What the weak slot of a type's `any` table holds.
pub(in crate::lower) enum WeakSlot {
    No,
    Opaque,
    /// The object's class is known at run time: its own table has its trace glue. Only where the
    /// slot is read by cycle collections alone.
    Table,
    Trace(Const),
}

/// Which operation takes the key: the `TypeError` JavaScript gives for a value that cannot be
/// weakly held.
#[derive(Clone, Copy)]
pub(super) enum WeakUse {
    MapSet,
    SetAdd,
    Ref,
}

impl WeakUse {
    fn error(self) -> &'static str {
        match self {
            WeakUse::MapSet => "TypeError: Invalid value used as weak map key",
            WeakUse::SetAdd => "TypeError: Invalid value used in weak set",
            WeakUse::Ref => "TypeError: WeakRef: invalid target",
        }
    }
}

impl Cx<'_> {
    /// The weak slot of the `any` table of `t` (module docs).
    ///
    /// Where only a cycle collection reads it (`Cx::traces_any`), it is the trace glue of a counted
    /// object, 1 for one that refers to nothing, or 2 for one of a tracked class with a table. And
    /// there it is that of a function's box (glue/trace_env.rs), or of an object literal's.
    pub(in crate::lower) fn weak_slot(&mut self, t: TyId) -> WeakSlot {
        if self.holds_env(t) && self.traces_fn_box(t) {
            return WeakSlot::Trace(Const::Func(self.func(Work::Glue(Glue::FnBoxTrace, t))));
        }
        if self.traces_value_box(t) {
            return WeakSlot::Trace(Const::Func(self.func(Work::Glue(Glue::TraceIn, t))));
        }
        let object = match self.weak_object() {
            true => self.weak_keyable(t),
            false => (self.is_class(t) || self.boxed(t)) && self.counted(t),
        };
        if !object {
            return WeakSlot::No;
        }
        if self.traceable(t) && self.object_refers(t) {
            WeakSlot::Trace(Const::Func(self.func(Work::Glue(Glue::Trace, t))))
        } else if !self.weak_object() && !self.traceable(t) && self.tracked_class(t) {
            WeakSlot::Table
        } else {
            WeakSlot::Opaque
        }
    }
}

/// A dynamic weak key, evaluated: its data pointer, the `any` table of what it holds and its
/// weak word; for an interface value, `table` is its interface table.
pub(super) struct DynKey {
    pub(super) data: Operand,
    pub(super) desc: Operand,
    pub(super) word: Operand,
    pub(super) table: Option<Operand>,
}

impl FnLower<'_, '_> {
    /// Is `kt` (substituted) `object` or an interface, a weak key that is a dynamic value
    /// (`{ data, table }`)?
    pub(super) fn dyn_weak_key(&self, kt: TyId) -> bool {
        matches!(self.cx.kind(kt), TyKind::Dyn(..))
    }

    /// The interface of the interface type `kt` (not a dynamic type).
    fn weak_iface(&self, kt: TyId) -> Option<DefId> {
        match self.cx.kind(kt) {
            TyKind::Dyn(d, _) if !self.cx.is_dynamic(kt) => Some(d),
            _ => None,
        }
    }

    /// The `object` or interface key (borrowed): `None` in a pass whose tables lack the weak
    /// slot (the next pass has it).
    pub(super) fn dyn_key(&mut self, key: &hir::Expr, kt: TyId) -> Option<DynKey> {
        self.cx.note_weak_object();
        self.cx.note_identity(kt);
        self.cx.note_weak_seed(kt);
        let iface = self.weak_iface(kt);
        if let Some(d) = iface {
            // Its tables keep the `any` tables (as for a conversion to `object`).
            self.cx.note_dyn_to_any(d);
            self.cx.note_to_object(None);
        }
        // An `any` or `unknown` key (std's table of added properties, added_props.velt) may
        // hold any type dynamic values hold, as an `object` converted from one does.
        let object =
            matches!(self.cx.kind(kt), TyKind::Dyn(d, _) if Some(d) == self.cx.hir.object());
        if iface.is_none() && !object {
            self.cx.note_to_object(None);
        }
        let k = self.expr(key);
        let tables = iface.is_none_or(|d| self.cx.boxing.dyn_to_any.contains(&d));
        if !self.cx.weak_object() || !tables {
            self.cx.facts.unmet.set();
            return None;
        }
        let (data, desc) = self.any_parts(k, kt);
        let (desc, table) = match iface {
            Some(_) => (self.iface_any_table(desc.clone()), Some(desc)),
            None => (desc, None),
        };
        let word = self.dispatch(desc.clone(), SLOT_WEAK);
        Some(DynKey {
            data,
            desc,
            word,
            table,
        })
    }

    /// The `any` table an interface table keeps in its name slot (every table of an interface
    /// in `Boxing::dyn_to_any` has one).
    fn iface_any_table(&mut self, table: Operand) -> Operand {
        let at = self.dispatch(table, super::glue::SLOT_NAME);
        let has = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Ne, at.clone(), cint(0, Ty::Ptr)),
        );
        let (bad, good) = (self.new_block(), self.new_block());
        self.branch(has, good, bad);
        self.switch_to(bad);
        self.panic_msg("ICE: an interface table without the `any` table of its type");
        self.terminate(Terminator::Unreachable);
        self.switch_to(good);
        at
    }

    /// The address a probe (`get`, `has`, `delete`) looks up: the data pointer, or null for a
    /// value that cannot be a key (never in a map, as in JavaScript, where they find nothing).
    pub(super) fn dyn_probe_addr(&mut self, k: &DynKey) -> Operand {
        let ok = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Ne, k.word.clone(), cint(0, Ty::Ptr)),
        );
        let out = self.temp(Ty::Ptr);
        self.assign(Place::local(out), Rvalue::Use(cint(0, Ty::Ptr)));
        let done = self.new_block();
        self.when(ok, done);
        self.assign(Place::local(out), Rvalue::Use(k.data.clone()));
        self.goto(done);
        self.switch_to(done);
        Operand::Copy(Place::local(out))
    }

    /// Stop with JavaScript's `TypeError` unless the key can be weakly held (`set`, `add`,
    /// `new WeakRef`). An object Velt cannot hold weakly yet gets a message of its own.
    pub(super) fn dyn_key_check(&mut self, k: &DynKey, what: WeakUse) {
        let ok = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Ne, k.word.clone(), cint(0, Ty::Ptr)),
        );
        let (bad, good) = (self.new_block(), self.new_block());
        self.branch(ok, good, bad);
        self.switch_to(bad);
        let tag = self.any_tag_of(k.desc.clone());
        let (prim, obj) = (self.new_block(), self.new_block());
        let lo = cint(super::any::TAG_FUNCTION as i128, Ty::U64);
        let is_obj = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Ge, tag, lo));
        self.branch(is_obj, obj, prim);
        self.switch_to(prim);
        self.panic_msg(what.error());
        self.terminate(Terminator::Unreachable);
        self.switch_to(obj);
        self.panic_msg(&format!(
            "{} (this kind of object cannot be weakly held yet)",
            what.error()
        ));
        self.terminate(Terminator::Unreachable);
        self.switch_to(good);
    }

    /// The key's trace glue from its weak word (1: none).
    pub(super) fn dyn_key_trace(&mut self, k: &DynKey) -> Operand {
        self.weak_word_trace(k.word.clone())
    }

    fn weak_word_trace(&mut self, word: Operand) -> Operand {
        let out = self.temp(Ty::Ptr);
        self.assign(Place::local(out), Rvalue::Use(word.clone()));
        let one = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, word, cint(1, Ty::Ptr)));
        let done = self.new_block();
        self.when(one, done);
        self.assign(Place::local(out), Rvalue::Use(cint(0, Ty::Ptr)));
        self.goto(done);
        self.switch_to(done);
        Operand::Copy(Place::local(out))
    }

    /// `new WeakRef(target)` of an `object` or interface value: the slot keeps the descriptor
    /// (the interface table).
    pub(super) fn weakref_new_dyn(&mut self, target: &hir::Expr, kt: TyId) -> Operand {
        let Some(k) = self.dyn_key(target, kt) else {
            return cint(0, Ty::U32);
        };
        self.dyn_key_check(&k, WeakUse::Ref);
        self.weakref_new_key(&k)
    }

    /// The `WeakRef` slot of the checked dynamic key `k`, keeping its descriptor.
    pub(super) fn weakref_new_key(&mut self, k: &DynKey) -> Operand {
        let kept = k.table.clone().unwrap_or_else(|| k.desc.clone());
        let desc = ty::U64::arg(self.cast_to(kept, Ty::Ptr, Ty::U64));
        let data = ty::USize::arg(self.as_usize(k.data.clone()));
        hooks::weak_ref_new_with(self, Construct::Weak, data, desc)
            .emit(self)
            .op()
    }

    /// `deref()` of a `WeakRef<object>` (`t`: `object` or `object | null`): the target with its
    /// descriptor, or `undefined` once it was freed (as JavaScript's `deref()`). An interface
    /// target is rebuilt with its interface table.
    pub(super) fn weakref_deref_dyn(&mut self, r: Operand, t: TyId, obj: TyId) -> Operand {
        let ovt = self.cx.ty(obj);
        let out = Place::local(self.temp(ovt));
        let d = self.weakref_deref_ptr(r.clone());
        let live = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Ne, d.clone(), cint(0, Ty::Ptr)),
        );
        let (yes, no, done) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(live.clone(), yes, no);
        self.switch_to(yes);
        let w = hooks::weak_ref_word(self, Construct::Weak, ty::U32::arg(r))
            .emit(self)
            .op();
        let desc = self.cast_to(w, Ty::U64, Ty::Ptr);
        self.assign(proj(&out, Proj::Field(0)), Rvalue::Use(d));
        self.assign(proj(&out, Proj::Field(1)), Rvalue::Use(desc));
        self.goto(done);
        self.switch_to(no);
        // An option (`Inst | undefined`) is absent once the target is gone, with a payload of
        // nothing to drop; an `object` holds JavaScript's `undefined`.
        let option = t != obj && matches!(self.cx.ty(t), Ty::Agg(_));
        if option {
            let zero = self.zero_value(ovt);
            self.assign(out.clone(), Rvalue::Use(zero));
        } else {
            self.any_nothing_into(Nothing::Undefined, &out);
        }
        self.goto(done);
        self.switch_to(done);
        let v = Operand::Copy(out);
        if !option {
            return self.own_value(v, t);
        }
        // `build_agg` owns the option it builds.
        self.build_agg(t, vec![live, v])
    }

    /// The trace glue's step into the interface value at `place`, whose table keeps an `any` table: as
    /// the `any` of its object ([`Self::trace_as_any`]).
    pub(super) fn trace_iface_as_any(
        &mut self,
        place: Place,
        tv: (crate::vir::Local, crate::vir::Local),
    ) {
        let table = Operand::Copy(proj(&place, Proj::Field(1)));
        let done = self.new_block();
        let has = self.non_null(table.clone());
        self.when(has, done);
        let desc = self.dispatch(table, super::glue::SLOT_NAME);
        let has = self.non_null(desc.clone());
        self.when(has, done);
        let any = self.cx.any_ty();
        let any = self.cx.ty(any);
        let value = Place::local(self.temp(any));
        let data = Operand::Copy(proj(&place, Proj::Field(0)));
        self.assign(proj(&value, Proj::Field(0)), Rvalue::Use(data));
        self.assign(proj(&value, Proj::Field(1)), Rvalue::Use(desc));
        self.trace_as_any(value, tv);
        self.goto(done);
        self.switch_to(done);
    }

    /// The trace glue's step into the dynamic value at `place`, by the glue of an `any`
    /// ([`Self::trace_dyn`]): the types it may hold are listed there alone. In the glue of each
    /// interface type they were most of the code of a program with many of them.
    pub(super) fn trace_as_any(
        &mut self,
        place: Place,
        tv: (crate::vir::Local, crate::vir::Local),
    ) {
        let any = self.cx.any_ty();
        let args = vec![
            self.addr(place),
            Operand::Copy(Place::local(tv.0)),
            Operand::Copy(Place::local(tv.1)),
        ];
        self.call_glue(super::Glue::TraceIn, any, args);
    }

    /// Body of the trace glue of an `any` at `place`: visit its data pointer when its weak word
    /// says it is a counted object.
    pub(super) fn trace_dyn(&mut self, place: Place, tv: (crate::vir::Local, crate::vir::Local)) {
        let desc = Operand::Copy(proj(&place, Proj::Field(1)));
        let data = Operand::Copy(proj(&place, Proj::Field(0)));
        let done = self.new_block();
        let has_desc = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Ne, desc.clone(), cint(0, Ty::Ptr)),
        );
        self.when(has_desc, done);
        let word = self.dispatch(desc.clone(), SLOT_WEAK);
        let held = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Ne, word.clone(), cint(0, Ty::Ptr)),
        );
        let (visit, boxed) = (self.new_block(), self.new_block());
        self.branch(held, visit, boxed);
        self.switch_to(visit);
        if !self.cx.weak_object() {
            self.visit_by_table(word.clone(), data.clone(), tv, done);
        }
        if self.cx.traces_boxes() {
            let tag = self.any_tag_word(desc.clone());
            let bit = cint(super::any::TAG_FN_BOX_BIT as i128, Ty::U64);
            let bit = self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::BitAnd, tag, bit));
            let is = Rvalue::Binary(BinOp::Ne, bit, cint(0, Ty::U64));
            let is = self.rvalue_temp(Ty::Bool, is);
            let (boxed, other) = (self.new_block(), self.new_block());
            self.branch(is, boxed, other);
            self.switch_to(boxed);
            self.visit_fn_box(data.clone(), word.clone(), tv);
            self.goto(done);
            self.switch_to(other);
        }
        let tf = self.weak_word_trace(word);
        self.call_visit(tv, data.clone(), tf);
        self.goto(done);
        self.switch_to(boxed);
        self.trace_dyn_fn(desc, data, tv);
        self.goto(done);
        self.switch_to(done);
    }

    /// `trace_dyn` of a value whose weak word is 0: a function value the conversion boxed
    /// (`desc` the `any` table of a function type) is traced as a part of the dynamic value, as
    /// a field of a function type is (glue/trace_env.rs): the box is that value's alone (a share
    /// boxes a share of the function, share.rs `dyn_share_body`), so its environment's counted
    /// references are reported once for each value holding one. So a weak map entry whose value
    /// is a closure over its key, held as `any` (std's added properties: sigx's `dispose`), is
    /// an ephemeron cycle like any other.
    fn trace_dyn_fn(
        &mut self,
        desc: Operand,
        data: Operand,
        tv: (crate::vir::Local, crate::vir::Local),
    ) {
        let fns = self.cx.held_fns();
        let imp = self.cx.hir.any_impl().unwrap_or(0);
        let done = self.new_block();
        for &c in fns.iter() {
            let want = self.vtable_addr(super::glue::VtableKey::Impl(imp, c));
            let is = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, desc.clone(), want));
            let (yes, no) = (self.new_block(), self.new_block());
            self.branch(is, yes, no);
            self.switch_to(yes);
            self.trace_boxed_fn(data.clone(), c, tv);
            self.goto(done);
            self.switch_to(no);
        }
        self.goto(done);
        self.switch_to(done);
    }
}

impl Cx<'_> {
    /// Does the `any` table of the function type `t` name the glue of its box ([`Self::weak_slot`]): does a
    /// cycle collection look into it? (Where `object` is weakly held, [`Self::held_fns`] says which do.)
    pub(super) fn traces_fn_box(&mut self, t: TyId) -> bool {
        !self.weak_object() && self.traces_any() && self.refers(t)
    }

    /// Does a dynamic value keep a value of type `t` that is no counted object, an object literal above all
    /// (`h.bag = { host: h }`), in a box of its own or of its copies' (any_borrowed.rs), as it does a
    /// function? (The weak core knows no such box.)
    pub(in crate::lower) fn value_box(&mut self, t: TyId) -> bool {
        !self.weak_graph()
            && !self.is_class(t)
            && !self.boxed(t)
            && !self.counted(t)
            && !self.holds_env(t)
            && (self.has_lock_set() || self.shared_dyn_box(t))
    }

    /// Does the `any` table of `t` name the glue of such a box, for a cycle collection?
    pub(super) fn traces_value_box(&mut self, t: TyId) -> bool {
        !self.weak_object() && self.traces_any() && self.value_box(t) && self.refers(t)
    }

    /// The types that dynamic values keep so and a collection looks into.
    pub(in crate::lower) fn value_boxes(&mut self) -> Vec<TyId> {
        let held: Vec<TyId> = self.facts.dyn_held.iter().copied().collect();
        (held.into_iter())
            .filter(|&t| self.traces_value_box(t))
            .collect()
    }

    /// Does a dynamic value hold a box, of a function or a value, that a collection looks into?
    fn traces_boxes(&mut self) -> bool {
        let held: Vec<TyId> = self.facts.dyn_held.iter().copied().collect();
        (held.into_iter())
            .any(|t| self.holds_env(t) && self.traces_fn_box(t) || self.traces_value_box(t))
    }

    /// The function types a dynamic value may hold in a box of its own (`trace_dyn_fn`) whose
    /// environment the trace glue visits, sorted; found once per pass.
    pub(in crate::lower) fn held_fns(&mut self) -> std::rc::Rc<[TyId]> {
        crate::lower::record::answer("held_fns", (), |o| self.find_held_fns(o))
    }

    fn find_held_fns(&mut self, o: Overview<'_>) -> std::rc::Rc<[TyId]> {
        if let Some(fns) = &self.refs.held_fns {
            return fns.clone();
        }
        let mut fns: Vec<TyId> = (self.boxing.dyn_types.all(o).copied())
            .filter(|&t| self.holds_env(t))
            .collect();
        fns.sort_by_key(|t| t.0);
        fns.retain(|&t| !self.boxed(t) && !self.shared_dyn_box(t) && self.refers(t));
        let fns: std::rc::Rc<[TyId]> = fns.into();
        self.refs.held_fns = Some(fns.clone());
        fns
    }
}
