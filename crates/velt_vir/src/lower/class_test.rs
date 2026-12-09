//! `instanceof` on class values and interface values (`PatKind::InstanceOf`) and the
//! downcast of a narrowed value (`ExprKind::Downcast`).
//!
//! Every class gets an id from a pre-order walk of the class hierarchy (roots and subclasses in
//! definition order), so the subclasses of class `C` have the ids `lo..=hi` right after `C`'s
//! own (`lo`). Each class vtable (and each interface vtable of a class) stores the id of its
//! concrete class in its first word (`SLOT_CLASS_ID`, glue/vtable.rs; 0 for other types), and
//! `x instanceof C` is one load and a range check: O(1), no allocation.

use rustc_hash::FxHashMap;

use velt_sema::hir::{self, AdtKind, DefId, TyId, TyKind};

use super::operand::proj;
use super::{cint, Cx, FnLower};
use crate::vir::{BinOp, Operand, Place, Proj, Rvalue, Ty};

/// Class id word of an interface table whose value is an object with a vtable pointer: read the
/// id from the object's own table.
pub(super) const ASK_OBJECT: u64 = u64::MAX;

/// Class id words of the interface tables of `struct` values (#641) start here, one per type,
/// numbered as their first table is made (`Cx::value_ids`: the same order whether std is read up
/// front or on demand, where a `TyId` is not): above every class id, below the marker words.
/// `===` on interface values compares two values of one struct type by content through it
/// (same.rs `dyn_values_same`).
pub(in crate::lower) const VALUE_IDS: u64 = 1 << 48;

impl Cx<'_> {
    /// The id range of class `d` and its subclasses (`d` itself has the first id).
    pub(super) fn class_range(&mut self, d: DefId) -> (u64, u64) {
        if self.lay.class_ids.is_none() {
            self.lay.class_ids = Some(self.number_classes());
        }
        let ids = self.lay.class_ids.as_ref();
        ids.and_then(|m| m.get(&d).copied())
            .unwrap_or_else(|| super::ice("instanceof of a non-class type"))
    }

    /// The class id word of a vtable of the concrete type `ty`: its class id in a class's
    /// table, 0 for types that are not classes. An interface table of a class whose objects
    /// carry a vtable pointer says `ASK_OBJECT`: the interface value may hold a subclass object
    /// (`ToDyn` of a subclass through the base's `implements` uses the base's table).
    pub(super) fn class_id_word(&mut self, ty: TyId, interface_table: bool) -> u64 {
        if interface_table && self.value_struct(ty) {
            let n = self.value_ids.len() as u64;
            return VALUE_IDS + *self.value_ids.entry(ty).or_insert(n);
        }
        match self.kind(ty) {
            // An enum's type is an `Adt` too, of no class.
            TyKind::Adt(d, _) if matches!(self.hir.def(d), hir::Def::Adt(a) if a.kind == AdtKind::Class) => {
                if interface_table && self.has_header(d) {
                    ASK_OBJECT
                } else {
                    self.class_range(d).0
                }
            }
            _ => 0,
        }
    }

    /// Is `d` one of the standard library's classes for proxies, or `hasOwnProperty` as a value
    /// (`number_classes`)?
    fn numbered_last(&self, d: DefId) -> bool {
        use super::any_proxy::{
            PRELUDE_ARRAY_METHOD, PRELUDE_HAS_OWN, PRELUDE_PROXY, PRELUDE_REFLECT, PROXY_HAS_OWN,
        };
        let last = [
            PRELUDE_PROXY,
            PRELUDE_REFLECT,
            PRELUDE_ARRAY_METHOD,
            PRELUDE_HAS_OWN,
            PROXY_HAS_OWN,
        ];
        matches!(self.hir.def(d), hir::Def::Adt(a) if last.contains(&a.name.as_str()))
    }

    /// Is `d` the hook `ArrayView` (array_view.rs)? Numbered after every other class, so
    /// that no other class's id moves for it.
    fn view_class(&self, d: DefId) -> bool {
        matches!(self.hir.def(d), hir::Def::Adt(a) if a.name == super::array_view::VIEW_CLASS)
    }

    /// Where `d` is numbered among the classes: 0 for a class of the program or of a module every
    /// program reads. More for a class of a hook module read on demand, which a program with std
    /// read up front has whether it uses it or not, so none may move another class's id: the
    /// state of `console.log`'s line breaking (std/lang/hooks/inspect_layout_container.velt)
    /// and a tuple view's (std/lang/hooks/tuple_view.velt) where the program builds one, then
    /// the iterator helpers' and the walks through `any`'s classes, then a record view's source
    /// (record_view.rs), then the line breaking's state and a tuple view's where nothing builds
    /// them (their constructors are unchecked): numbered last of all, ids no code reads.
    fn on_demand_rank(&self, d: DefId) -> u8 {
        let hir::Def::Adt(a) = self.hir.def(d) else {
            return 0;
        };
        if a.name == super::record_view::VIEW_SOURCE {
            return 3;
        }
        // The iterator helpers' and the walks through `any`'s, which a check demands where it
        // finds them needed, with std up front too (`velt_sema::iteration_module`): a program has
        // them both ways or neither, but read after the classes std up front reads.
        let module = a.name.rsplit_once("::").map_or("", |(m, _)| m);
        if velt_sema::iteration_module(module) {
            return 2;
        }
        let tuple_view = velt_common::std_hook!(tuple_view);
        if a.name != velt_common::std_hooks::INSPECT_LAYOUT_STATE && a.name != tuple_view {
            return 0;
        }
        match a.ctor.is_some_and(|c| !self.hir.unchecked.contains(&c)) {
            true => 1,
            false => 4,
        }
    }

    /// Pre-order ids of every class (from 1), with the last id of each subtree.
    fn number_classes(&self) -> FxHashMap<DefId, (u64, u64)> {
        let mut children: FxHashMap<Option<DefId>, Vec<DefId>> = FxHashMap::default();
        for i in 0..self.hir.defs.len() {
            let id = DefId(i as u32);
            if let hir::Def::Adt(a) = self.hir.def(id) {
                // A `declare c type` is never an object with a class header: no id, so the ids
                // don't depend on which C bindings std has loaded (#4125).
                if a.kind == AdtKind::Class && !a.c_type {
                    let base = a.base.and_then(|b| match self.raw_kind(b) {
                        TyKind::Adt(bd, _) => Some(*bd),
                        _ => None,
                    });
                    children.entry(base).or_default().push(id);
                }
            }
        }
        let mut out = FxHashMap::default();
        let mut next = 1;
        // Explicit stack (deep hierarchies must not overflow the compiler's stack): (class,
        // whether its subclasses are numbered already).
        let mut stack: Vec<(DefId, bool)> = vec![];
        // `Proxy` and `Reflect` (std/lang/proxy/index.velt) and the other classes of `numbered_last` are
        // numbered last, so the classes of programs that don't use them keep their ids.
        let mut roots: Vec<DefId> = children.get(&None).cloned().unwrap_or_default();
        // The classes of hook modules read on demand come after those: a program that doesn't
        // use one (and has std read up front) has it or not (`on_demand_rank`).
        roots.sort_by_key(|&d| {
            (
                self.on_demand_rank(d),
                self.view_class(d),
                self.numbered_last(d),
            )
        });
        for &root in roots.iter().rev() {
            stack.push((root, false));
        }
        while let Some((d, done)) = stack.pop() {
            if done {
                let lo = out.get(&d).map_or(0, |r: &(u64, u64)| r.0);
                out.insert(d, (lo, next - 1));
                continue;
            }
            out.insert(d, (next, next));
            next += 1;
            stack.push((d, true));
            for &c in children.get(&Some(d)).into_iter().flatten().rev() {
                stack.push((c, false));
            }
        }
        out
    }
}

impl Cx<'_> {
    /// Can a value of type `ty` be an object of a class that extends `ty`'s
    /// (`Intrinsic::IsExactClass`)? Only a class some class of the program extends.
    pub(super) fn may_be_subclass(&mut self, ty: TyId) -> bool {
        match self.kind(ty) {
            TyKind::Adt(d, _) if self.adt_def(d).kind == AdtKind::Class => self.has_subclasses(d),
            _ => super::ice("isExactClass of a value that is not of a class type"),
        }
    }
}

impl FnLower<'_, '_> {
    /// `Intrinsic::IsExactClass` of `x`: `true`, without evaluating `x`, when nothing extends
    /// its class; else its class id is its class's own (the first of the class's range).
    pub(super) fn exact_class_test(&mut self, x: &hir::Expr) -> Operand {
        let ty = self.sub(x.ty);
        if !self.cx.may_be_subclass(ty) {
            return Operand::Const(crate::vir::Const::Bool(true), Ty::Bool);
        }
        let TyKind::Adt(class, _) = self.cx.kind(ty) else {
            super::ice("isExactClass of a value that is not of a class type")
        };
        let v = self.expr(x);
        let place = self.place_of(v, ty);
        let id = self.class_id_of(&place, ty);
        let own = cint(self.cx.class_range(class).0 as i128, Ty::U64);
        self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, id, own))
    }

    /// The class id of the object at `place`, a class object or an interface value of type `ty`.
    fn class_id_of(&mut self, place: &Place, ty: TyId) -> Operand {
        match self.cx.kind(ty) {
            TyKind::Dyn(..) => {
                let place = self.through_adapters(place, ty);
                self.dyn_class_id(&place, self.cx.has_proxies())
            }
            _ if self.cx.proxiable(ty) => {
                let obj = self.rvalue_temp(Ty::Ptr, Rvalue::Use(Operand::Copy(place.clone())));
                self.proxy_class_id(&obj, |lw| {
                    let vt = lw.obj_vtable(obj.clone(), ty);
                    lw.vtable_class_id(vt)
                })
            }
            _ => {
                let vt = self.obj_vtable(Operand::Copy(place.clone()), ty);
                self.vtable_class_id(vt)
            }
        }
    }

    /// `place` (a class object or an interface value of type `ty`) is an instance of `class`.
    pub(super) fn instance_test(&mut self, place: &Place, ty: TyId, class: DefId) -> Operand {
        let id = self.class_id_of(place, ty);
        let (lo, hi) = self.cx.class_range(class);
        let lo_c = cint(lo as i128, Ty::U64);
        if lo == hi {
            return self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, id, lo_c));
        }
        // `lo <= id <= hi` as one unsigned comparison: `id - lo` wraps for ids below `lo`.
        let off = self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::Sub, id, lo_c));
        let span = cint((hi - lo) as i128, Ty::U64);
        self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Le, off, span))
    }

    /// The class id word of the vtable at `vt`.
    pub(super) fn vtable_class_id(&mut self, vt: Operand) -> Operand {
        let vp = self.operand_place(vt, Ty::Ptr);
        let word = proj(&vp, Proj::Deref(Ty::U64));
        self.rvalue_temp(Ty::U64, Rvalue::Use(Operand::Copy(word)))
    }

    /// The class id of the value of the interface value at `place`: its table's, or, when the
    /// table says `ASK_OBJECT` (a class whose objects have a vtable pointer, so the object may
    /// be of a subclass), the object's own table's. With `proxies`, the object may be a typed
    /// proxy (its pointer tagged), whose class is its target's.
    pub(super) fn dyn_class_id(&mut self, place: &Place, proxies: bool) -> Operand {
        let vt = Operand::Copy(proj(place, Proj::Field(1)));
        let first = self.vtable_class_id(vt);
        let id = self.temp(Ty::U64);
        self.assign(Place::local(id), Rvalue::Use(first.clone()));
        let ask = cint(ASK_OBJECT as i128, Ty::U64);
        let is_obj = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, first, ask));
        let (obj, join) = (self.new_block(), self.new_block());
        self.branch(is_obj, obj, join);
        self.switch_to(obj);
        let own = if proxies {
            let data = self.rvalue_temp(
                Ty::Ptr,
                Rvalue::Use(Operand::Copy(proj(place, Proj::Field(0)))),
            );
            self.proxy_class_id(&data, |lw| {
                let dp = lw.operand_place(data.clone(), Ty::Ptr);
                let hdr = Operand::Copy(proj(&dp, Proj::Deref(Ty::Ptr)));
                lw.vtable_class_id(hdr)
            })
        } else {
            let data = self.operand_place(Operand::Copy(proj(place, Proj::Field(0))), Ty::Ptr);
            let hdr = Operand::Copy(proj(&data, Proj::Deref(Ty::Ptr)));
            self.vtable_class_id(hdr)
        };
        self.assign(Place::local(id), Rvalue::Use(own));
        self.goto(join);
        self.switch_to(join);
        Operand::Copy(Place::local(id))
    }

    /// The object of a narrowed value `v` of type `from`, as type `to`: the data pointer of an
    /// interface value (of the value its adapters wrap, adapters.rs), a class object as it is.
    /// `owned` when `v` is moved out of a local, so the object is passed on in its place;
    /// `taken` when `v` is the caller's to give up (`consume`). A type held in the interface
    /// value's box (an accessor interface's object type, sema's iface_from_object.rs, in a
    /// program that never counts it, #3126) is the box's contents: read in place, or, `taken`,
    /// moved out of the box (`dyn_box_take`).
    pub(super) fn downcast_value(
        &mut self,
        v: Operand,
        (from, to): (TyId, TyId),
        owned: bool,
        taken: bool,
    ) -> Operand {
        let from = self.sub(from);
        if !matches!(self.cx.kind(from), TyKind::Dyn(..)) || self.dead() {
            return v;
        }
        let to = self.sub(to);
        let p = self.place_of(v, from);
        let data = match owned {
            true => self.owned_through_adapters(p, from),
            false => Operand::Copy(proj(&self.through_adapters(&p, from), Proj::Field(0))),
        };
        if !self.in_dyn_box(to) {
            return data;
        }
        if taken {
            return self.dyn_box_take(data, to);
        }
        let vt = self.cx.ty(to);
        let dp = self.operand_place(data, Ty::Ptr);
        Operand::Copy(proj(&dp, Proj::Deref(vt)))
    }

    /// Is a value of type `to` an interface value's box's contents (`value_to_dyn`), not its
    /// data pointer (a class object, a boxed value): a type that is no pointer, nor itself an
    /// interface value?
    fn in_dyn_box(&mut self, to: TyId) -> bool {
        !matches!(self.cx.kind(to), TyKind::Dyn(..)) && self.cx.ty(to) != Ty::Ptr
    }

    /// [`downcast_value`](Self::downcast_value) of the value at place `p`.
    pub(super) fn downcast_place(&mut self, p: Place, from: TyId) -> Place {
        let from = self.sub(from);
        match self.cx.kind(from) {
            TyKind::Dyn(..) => proj(&self.through_adapters(&p, from), Proj::Field(0)),
            _ => p,
        }
    }
}
