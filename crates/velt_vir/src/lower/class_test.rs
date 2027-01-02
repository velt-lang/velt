//! `instanceof` on class values and interface values (`PatKind::InstanceOf`) and the
//! downcast of a narrowed value (`ExprKind::Downcast`).
//!
//! Every class has an id from its qualified name and a display (class_ids.rs): its depth, then the
//! ids of its bases from the root down and its own. Each class vtable (and each interface vtable
//! of a class) stores the id of its concrete class in its first word (`SLOT_CLASS_ID`,
//! glue/vtable.rs; 0 for other types) and its display in the next (`SLOT_DISPLAY`; an empty one
//! for other types), behind two words for its texts (class_ids/texts.rs). `x instanceof C`, for a class
//! `C` at depth `d` that some class extends, reads the id of `x`'s display at `min(d, depth of x's class)`: `C`'s id there means `x`'s
//! class is `C` or extends it. (Where `x`'s class is shallower, that word is `x`'s own class's id,
//! which is not `C`'s: ids are unique.) Displays are padded with ids 0 to `FIXED_DEPTHS` ids, so
//! for `d` below it the index is `d`, a constant, and the depth is not read: one load from the
//! table, one from the display, one compare. A class nothing extends is tested by its id alone. Both
//! are O(1), with no allocation, and neither depends on the program's other classes, so library
//! code compiles the same whatever classes the program adds (#2943).

mod cast_lent;

use velt_sema::hir::{self, AdtKind, DefId, TyId, TyKind};

use super::operand::proj;
use super::{cint, Cx, FnLower};
use crate::vir::{BinOp, Operand, Place, Proj, Rvalue, Ty, UnOp};

/// Class id word of an interface table whose value is an object with a vtable pointer: read the
/// id from the object's own table.
pub(super) const ASK_OBJECT: u64 = u64::MAX;

/// Class id words of the interface tables of `struct` values (#641) start here, one per type,
/// numbered as their first table is made (`Cx::value_ids`: the same order whether std is read up
/// front or on demand, where a `TyId` is not): above every class id, below the marker words.
/// `===` on interface values compares two values of one struct type by content through it
/// (same.rs `dyn_values_same`).
pub(in crate::lower) const VALUE_IDS: u64 = 1 << 48;

/// The words of a display before its depth.
const HEAD: i128 = super::class_ids::TEXTS as i128;

/// Which word of a table [`FnLower::class_word_of`] reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ClassWord {
    /// The class id (`SLOT_CLASS_ID`, at byte 0).
    Id,
    /// The display's address (`SLOT_DISPLAY`).
    Display,
    /// The table itself, whose address tells a class's instantiation (any_subclass.rs).
    Table,
}

impl Cx<'_> {
    /// The class id word of a vtable of the concrete type `ty`: its class id in a class's
    /// table, 0 for types that are not classes. An interface table of a class whose objects
    /// carry a vtable pointer says `ASK_OBJECT`: the interface value may hold a subclass object
    /// (`ToDyn` of a subclass through the base's `implements` uses the base's table).
    pub(super) fn class_id_word(&mut self, ty: TyId, interface_table: bool) -> u64 {
        crate::lower::record::answer("class_id_word", (ty, interface_table), |_| {
            self.find_class_id_word(ty, interface_table)
        })
    }

    fn find_class_id_word(&mut self, ty: TyId, interface_table: bool) -> u64 {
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
                    self.class_id(d)
                }
            }
            _ => 0,
        }
    }

    /// The display of a table of the concrete type `ty` (`any`: its `any` table): its class's, or one
    /// without ids.
    pub(in crate::lower) fn display_of(&mut self, ty: TyId, any: bool) -> crate::vir::StaticId {
        match self.kind(ty) {
            TyKind::Adt(d, _)
                if self.adt_def(d).kind == AdtKind::Class && !self.adt_def(d).c_type =>
            {
                self.class_display(d)
            }
            _ if any => self.kind_display(ty),
            _ => self.empty_display(),
        }
    }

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
    /// its class; else its class id is its class's own.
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
        let id = self.class_word_of(&place, ty, ClassWord::Id);
        let own = cint(self.cx.class_id(class) as i128, Ty::U64);
        self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, id, own))
    }

    /// Word `word` of the class of the object at `place`, a class object or an interface value
    /// of type `ty`.
    pub(super) fn class_word_of(&mut self, place: &Place, ty: TyId, word: ClassWord) -> Operand {
        match self.cx.kind(ty) {
            TyKind::Dyn(..) => {
                let place = self.through_adapters(place, ty);
                self.dyn_class_word(&place, self.cx.has_proxies(), word)
            }
            _ if self.cx.proxiable(ty) => {
                let obj = self.rvalue_temp(Ty::Ptr, Rvalue::Use(Operand::Copy(place.clone())));
                self.proxy_class_word(&obj, word, |lw| {
                    let vt = lw.obj_vtable(obj.clone(), ty);
                    lw.vtable_word(vt, word)
                })
            }
            _ => {
                let vt = self.obj_vtable(Operand::Copy(place.clone()), ty);
                self.vtable_word(vt, word)
            }
        }
    }

    /// `place` (a class object or an interface value of type `ty`) is an instance of `class`.
    pub(super) fn instance_test(&mut self, place: &Place, ty: TyId, class: DefId) -> Operand {
        if !self.cx.has_subclasses(class) {
            let id = self.class_word_of(place, ty, ClassWord::Id);
            let own = cint(self.cx.class_id(class) as i128, Ty::U64);
            return self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, id, own));
        }
        let display = self.class_word_of(place, ty, ClassWord::Display);
        self.display_test(display, class)
    }

    /// The display at `display` names `class` (module docs): its class is `class` or extends it.
    pub(super) fn display_test(&mut self, display: Operand, class: DefId) -> Operand {
        let key = self.cx.class_key(class);
        let off = match key.depth {
            // Every display has a word there (`FIXED_DEPTHS`): no need for the object's depth.
            d if d < super::class_ids::FIXED_DEPTHS => cint(8 * (HEAD + 1 + d as i128), Ty::U64),
            d => {
                // min(d, depth) without a branch: depth ^ ((d ^ depth) & -(d < depth)).
                let at = Rvalue::Binary(BinOp::PtrAdd, display.clone(), cint(8 * HEAD, Ty::U64));
                let at = self.rvalue_temp(Ty::Ptr, at);
                let dp = self.operand_place(at, Ty::Ptr);
                let depth = Rvalue::Use(Operand::Copy(proj(&dp, Proj::Deref(Ty::U64))));
                let depth = self.rvalue_temp(Ty::U64, depth);
                let want = cint(d as i128, Ty::U64);
                let less = Rvalue::Binary(BinOp::Lt, want.clone(), depth.clone());
                let less = self.rvalue_temp(Ty::Bool, less);
                let less = self.rvalue_temp(Ty::U64, Rvalue::Cast(less, Ty::U64));
                let mask = self.rvalue_temp(Ty::U64, Rvalue::Unary(UnOp::Neg, less));
                let diff = Rvalue::Binary(BinOp::BitXor, want, depth.clone());
                let diff = self.rvalue_temp(Ty::U64, diff);
                let pick = Rvalue::Binary(BinOp::BitAnd, diff, mask);
                let pick = self.rvalue_temp(Ty::U64, pick);
                let min = Rvalue::Binary(BinOp::BitXor, depth, pick);
                let min = self.rvalue_temp(Ty::U64, min);
                let one = cint(HEAD + 1, Ty::U64);
                let index = self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::Add, min, one));
                let eight = cint(8, Ty::U64);
                self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::Mul, index, eight))
            }
        };
        let at = self.rvalue_temp(Ty::Ptr, Rvalue::Binary(BinOp::PtrAdd, display, off));
        let ap = self.operand_place(at, Ty::Ptr);
        let id = Rvalue::Use(Operand::Copy(proj(&ap, Proj::Deref(Ty::U64))));
        let id = self.rvalue_temp(Ty::U64, id);
        let own = cint(key.id as i128, Ty::U64);
        self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, id, own))
    }

    /// The class id word of the vtable at `vt`.
    pub(super) fn vtable_class_id(&mut self, vt: Operand) -> Operand {
        self.vtable_word(vt, ClassWord::Id)
    }

    /// Word `word` of the vtable at `vt`.
    pub(super) fn vtable_word(&mut self, vt: Operand, word: ClassWord) -> Operand {
        let (vp, deref) = match word {
            ClassWord::Table => return vt,
            ClassWord::Id => (self.operand_place(vt, Ty::Ptr), Ty::U64),
            ClassWord::Display => {
                let off = cint(super::glue::vtable::DISPLAY_OFFSET, Ty::U64);
                let at = self.rvalue_temp(Ty::Ptr, Rvalue::Binary(BinOp::PtrAdd, vt, off));
                (self.operand_place(at, Ty::Ptr), Ty::Ptr)
            }
        };
        self.rvalue_temp(
            deref,
            Rvalue::Use(Operand::Copy(proj(&vp, Proj::Deref(deref)))),
        )
    }

    /// Word `word` of the class of the value of the interface value at `place`: its table's,
    /// or, when the table's class id says `ASK_OBJECT` (a class whose objects have a vtable
    /// pointer, so the object may be of a subclass), the object's own table's. With `proxies`,
    /// the object may be a typed proxy (its pointer tagged), whose class is its target's.
    pub(super) fn dyn_class_word(
        &mut self,
        place: &Place,
        proxies: bool,
        word: ClassWord,
    ) -> Operand {
        let vt = Operand::Copy(proj(place, Proj::Field(1)));
        let first = self.vtable_class_id(vt.clone());
        let in_table = match word {
            ClassWord::Id => first.clone(),
            _ => self.vtable_word(vt, word),
        };
        let out = self.temp(match word {
            ClassWord::Id => Ty::U64,
            _ => Ty::Ptr,
        });
        self.assign(Place::local(out), Rvalue::Use(in_table));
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
            self.proxy_class_word(&data, word, |lw| {
                let dp = lw.operand_place(data.clone(), Ty::Ptr);
                let hdr = Operand::Copy(proj(&dp, Proj::Deref(Ty::Ptr)));
                lw.vtable_word(hdr, word)
            })
        } else {
            let data = self.operand_place(Operand::Copy(proj(place, Proj::Field(0))), Ty::Ptr);
            let hdr = Operand::Copy(proj(&data, Proj::Deref(Ty::Ptr)));
            self.vtable_word(hdr, word)
        };
        self.assign(Place::local(out), Rvalue::Use(own));
        self.goto(join);
        self.switch_to(join);
        Operand::Copy(Place::local(out))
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
        let table = self.narrowed_table(&p, from, to);
        let data = match owned {
            true => self.owned_through_adapters(p, from),
            false => Operand::Copy(proj(&self.through_adapters(&p, from), Proj::Field(0))),
        };
        if let Some(table) = table {
            return self.narrowed_proxy(data, table);
        }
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

    /// The program reads a value of type `from` that passed `instanceof` as the class `to`: such a
    /// class may hold a proxy, as one converted to may (`any_holds_own`). Lowering's own downcasts
    /// follow a test that no proxy passes.
    pub(super) fn note_narrowed(&mut self, from: TyId, to: TyId) {
        let (from, to) = (self.sub(from), self.sub(to));
        if matches!(self.cx.kind(from), TyKind::Dyn(..)) && self.cx.is_class(to) {
            self.cx.note_proxy_target(to);
        }
    }

    /// The table of the dynamic value at `p` (an `any`) narrowed to the class `to`, where it may be
    /// the `Proxy` class's: `instanceof` asks a proxy's target (proxy_union.rs), so what passed it
    /// may be a proxy. An interface value's data is a
    /// tagged proxy already.
    fn narrowed_table(&mut self, p: &Place, from: TyId, to: TyId) -> Option<Operand> {
        let TyKind::Adt(class, _) = self.cx.kind(to) else {
            return None;
        };
        if !self.cx.is_class(to) || self.cx.boxing.proxy_class.get() == Some(class) {
            return None;
        }
        if !self.cx.is_dynamic(from) || !self.cx.proxiable(to) {
            return None;
        }
        let table = proj(&self.through_adapters(p, from), Proj::Field(1));
        Some(self.rvalue_temp(Ty::Ptr, Rvalue::Use(Operand::Copy(table))))
    }

    /// The object `data` of an `any` with the table `table` as a proxiable class: a proxy is
    /// tagged (proxy_typed.rs).
    fn narrowed_proxy(&mut self, data: Operand, table: Operand) -> Operand {
        let out = Place::local(self.temp(Ty::Ptr));
        let (no, done) = (self.new_block(), self.new_block());
        self.proxy_unbox(data.clone(), table, &out, done, no);
        self.switch_to(no);
        self.assign(out.clone(), Rvalue::Use(data));
        self.goto(done);
        self.switch_to(done);
        Operand::Copy(out)
    }

    /// Is a value of type `to` an interface value's box's contents (`value_to_dyn`), not its
    /// data pointer (a class object, a boxed value): a type that is no pointer, nor itself an
    /// interface value?
    fn in_dyn_box(&mut self, to: TyId) -> bool {
        !matches!(self.cx.kind(to), TyKind::Dyn(..)) && self.cx.ty(to) != Ty::Ptr
    }

    /// [`downcast_value`](Self::downcast_value) of the value at place `p`.
    pub(super) fn downcast_place(&mut self, p: Place, (from, to): (TyId, TyId)) -> Place {
        let (from, to) = (self.sub(from), self.sub(to));
        if !matches!(self.cx.kind(from), TyKind::Dyn(..)) {
            return p;
        }
        let table = self.narrowed_table(&p, from, to);
        let data = proj(&self.through_adapters(&p, from), Proj::Field(0));
        if let Some(table) = table {
            let v = self.narrowed_proxy(Operand::Copy(data), table);
            return Place::local(self.copy_to_temp(v, Ty::Ptr));
        }
        match self.in_dyn_box(to) {
            true => proj(&data, Proj::Deref(self.cx.ty(to))),
            false => data,
        }
    }
}

impl FnLower<'_, '_> {
    /// Read a number through the checked cast that sema's `tested_downcast` builds.
    /// The class test only inspects the interface, and the number is copied before
    /// any other code can run. The field can therefore lend its value until then.
    /// Keep the check and its failure, including the original source location.
    pub(super) fn read_through_cast(
        &mut self,
        base: &hir::Expr,
        target: TyId,
        index: u32,
    ) -> Option<Operand> {
        use hir::{ExprKind as K, PatKind as P, UseMode};

        let K::Block(block) = &base.kind else {
            return None;
        };
        let [stmt] = block.stmts.as_slice() else {
            return None;
        };
        let hir::StmtKind::Let {
            local,
            init: Some(init),
        } = &stmt.kind
        else {
            return None;
        };
        let K::If { cond, then, els } = &block.value.as_ref()?.kind else {
            return None;
        };
        let K::Downcast(value) = &then.kind else {
            return None;
        };
        let K::Match { scrutinee, arms } = &cond.kind else {
            return None;
        };
        let [yes, no] = arms.as_slice() else {
            return None;
        };
        let P::InstanceOf(class) = yes.pat.kind else {
            return None;
        };
        if !matches!(value.kind, K::Local(l, UseMode::Move) if l == *local)
            || !matches!(scrutinee.kind, K::Local(l, UseMode::Borrow) if l == *local)
            || yes.guard.is_some()
            || no.guard.is_some()
            || !matches!(yes.body.kind, K::Lit(hir::Lit::Bool(true)))
            || !matches!(no.pat.kind, P::Wildcard)
            || !matches!(no.body.kind, K::Lit(hir::Lit::Bool(false)))
            || !matches!(&els.kind, K::Call { callee: hir::Callee::Intrinsic(hir::Intrinsic::Panic), args }
                    if hir::panic_type_error(args, true).is_some())
        {
            return None;
        }
        let source = super::stabilize::shared_place(init).unwrap_or(init);
        let K::Field {
            base: owner, mode, ..
        } = &source.kind
        else {
            return None;
        };
        if !matches!(owner.kind, K::Local(..))
            || self.asyncx.is_some()
            || self.frozen_root(source)
            || self.in_shared_cell(source)
            || (*mode == UseMode::Move && !self.borrowed_root(source) && !self.counted_part(owner))
        {
            return None;
        }
        let from = self.sub(source.ty);
        let holder = self.sub(owner.ty);
        let info = &self.info[local.0 as usize];
        if info.ty != from
            || info.indirect
            || info.in_cell
            || info.cell
            || info.weak.is_some()
            || info.vir.is_none()
            || info.cursor.is_some()
            || !matches!(self.cx.kind(from), TyKind::Dyn(..))
            || self.cx.is_dynamic(from)
            || !matches!(self.cx.kind(target), TyKind::Adt(d, _) if d == class)
            || !self.cx.is_class(target)
            || !self.cx.is_class(holder)
            || self.cx.proxiable(target)
            || self.cx.proxiable(holder)
            || self.cx.has_adapters()
        {
            return None;
        }
        let field = self.cx.member_ty(target, index);
        let ty = self.cx.ty(field);
        if !super::place::number(ty) {
            return None;
        }

        self.lend(*local, source);
        if self.dead() {
            return Some(super::unit());
        }
        let test = self.expr(cond);
        let (ok, fail) = (self.new_block(), self.new_block());
        self.branch(test, ok, fail);
        self.switch_to(fail);
        self.expr_stmt(els);
        self.switch_to(ok);
        self.note_narrowed(from, target);
        let tmp = self.local_place(*local);
        let object = self.downcast_place(tmp, (from, target));
        let p = self.field_place(&object, target, index);
        Some(self.rvalue_temp(ty, Rvalue::Use(Operand::Copy(p))))
    }
}
