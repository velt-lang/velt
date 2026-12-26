//! The pairs of `Object.entries(o)` of an object with keys its type lacks (velt_sema
//! `kept_lists.rs`). Such a key's value may be of none of the types TypeScript gives the pair, which
//! goes by the names alone (`for (const [k] of Object.entries(o))`), filters by them, or prints the
//! list, as in Node. So a pair is a tuple view (tuple_view.rs) that converts each part where a read
//! reaches it, and stops there at one that doesn't fit, where a cast's view converts all at once.
//!
//! `TupleView.read` says which parts the mirror holds; the others are zero, which drops as nothing.
//!
//! A pattern takes the parts it names at once, whether or not the program uses them:
//!
//! ```ts
//! for (const [k, v] of Object.entries(o)) if (k === "n") sum += v;
//! ```
//!
//! So `v` is bound to the `any` the pair has then (`LInfo::raw`), and the first read converts it
//! ([`FnLower::raw_part_read`]), whatever is written to the pair meanwhile. A pair that is no view
//! has a value of the type, which is bound as it is. An arrow gets the `any` of either
//! ([`FnLower::captured_part`]), as sema has it read there (velt_sema `kept_pairs.rs`).

use rustc_hash::FxHashSet;
use velt_sema::hir::{self, PassMode, Pat, PatKind, TyId, TyKind, UseMode};

use super::flags::NAMED;
use super::operand::proj;
use super::{cint, record, Cx, FnLower, ScopeKind};
use crate::vir::{BinOp, BlockId, Local, Operand, Place, Proj, Rvalue, Ty};

/// The field `read` of std's `TupleView`, and how many parts it has a bit for.
const READ: u32 = 2;
const PARTS: usize = 64;

/// A local bound to a part that is converted where it is read.
#[derive(Clone)]
pub(super) struct RawPart {
    /// The part as the `any` it is, until a read converts it; else zero.
    raw: Place,
    /// Where its value is, once it has one.
    value: Place,
    /// The `any` the arrows that hold the local take, once one is made.
    whole: Option<Place>,
}

impl Cx<'_> {
    /// Is `t` the type of the pairs of a list with keys an object's type lacks?
    pub(super) fn lazy_tuple(&self, t: TyId) -> bool {
        matches!(self.raw_kind(t), TyKind::Tuple(_))
            && record::answer("lazy_tuple", t, |_| self.lazy_tuples().contains(&t))
    }

    /// The types [`Self::lazy_tuple`] is true of.
    fn lazy_tuples(&self) -> &FxHashSet<TyId> {
        self.lazy_tuples.get_or_init(|| {
            record::table(|o| {
                let mut out = FxHashSet::default();
                for d in self.hir.all_defs(o) {
                    let hir::Def::Fn(f) = d else { continue };
                    if f.name != velt_sema::KEPT_LIST || !velt_sema::lists_kept(f) {
                        continue;
                    }
                    if let TyKind::Array(e) = *self.raw_kind(f.ret) {
                        if matches!(self.raw_kind(e), TyKind::Tuple(es) if es.len() <= PARTS) {
                            out.insert(e);
                        }
                    }
                }
                out
            })
        })
    }

    /// Is the function being built the one that lists them, or its callback?
    fn lists_kept(&self) -> bool {
        self.cur_def.is_some_and(|d| match self.hir.def(d) {
            hir::Def::Fn(f) => f.name.starts_with(velt_sema::KEPT_LIST),
            _ => false,
        })
    }
}

impl FnLower<'_, '_> {
    /// The pair of type `ty` the `any` at `p` (owned) holds, for the list: a view that converts
    /// each part where it is read. `None` for any other conversion.
    pub(super) fn lazy_pair(&mut self, p: &Place, ty: TyId) -> Option<Operand> {
        if !self.cx.lazy_tuple(ty) || !self.cx.lists_kept() {
            return None;
        }
        self.cx.note_tuple_view(ty);
        (self.cx.tuple_view(ty)).then(|| self.tuple_view_new(p, ty, true))
    }

    /// `TupleView.read` of the view object `v` (untagged).
    fn parts_read(&mut self, v: &Operand) -> Place {
        let class = self.tuple_view_class();
        self.proxy_hot_place(v, class, READ)
    }

    /// Does the mirror of the view object `v` hold part `i`?
    pub(super) fn part_read(&mut self, v: &Operand, i: usize) -> Operand {
        if i >= PARTS {
            return Self::ctrue();
        }
        let read = Operand::Copy(self.parts_read(v));
        let bit = cint(1i128 << i, Ty::U64);
        let bit = self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::BitAnd, read, bit));
        self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Ne, bit, cint(0, Ty::U64)))
    }

    /// The mirror of the view object `v` holds part `i` now.
    pub(super) fn note_part_read(&mut self, v: &Operand, i: usize) {
        if i < PARTS {
            let read = self.parts_read(v);
            let bit = cint(1i128 << i, Ty::U64);
            let now = Rvalue::Binary(BinOp::BitOr, Operand::Copy(read.clone()), bit);
            let now = self.rvalue_temp(Ty::U64, now);
            self.assign(read, Rvalue::Use(now));
        }
    }

    /// The mirror of the view object `v` holds every part.
    pub(super) fn note_all_read(&mut self, v: &Operand) {
        let read = self.parts_read(v);
        self.assign(read, Rvalue::Use(cint(i128::from(u64::MAX), Ty::U64)));
    }

    /// The live view `bx` of type `t`, for a cast, which converts every part at once.
    pub(super) fn all_parts_read(&mut self, bx: Operand, t: TyId) -> Operand {
        if self.cx.lazy_tuple(t) {
            let p = Place::local(self.copy_to_temp(bx.clone(), Ty::Ptr));
            self.content(&p, t);
        }
        bx
    }

    /// Binds part `i` of the pair at `place` of type `ty` to the name `p` is, as the pair has it now
    /// (module docs). False for another pattern or pair, which `bind_parts` binds.
    pub(super) fn bind_lazy_part(
        &mut self,
        p: &Pat,
        (place, ty, i): (&Place, TyId, usize),
        register: bool,
    ) -> bool {
        let PatKind::Binding(id, mode) = p.kind else {
            return false;
        };
        if !self.cx.lazy_tuple(ty) || self.dead() {
            return false;
        }
        let e = self.tuple_elems(ty)[i];
        // An arrow that holds the name needs the `any` (sema's `kept_pairs.rs`).
        let held = self.cx.is_dynamic(p.ty);
        if self.cx.is_dynamic(e) || !(held || self.cx.tuple_view(ty)) {
            return false;
        }
        if self.init_local(id) {
            self.declare_init_binding(id, e, false);
        }
        let info = &self.info[id.0 as usize];
        let (Some(l), t, indirect, assigned) = (info.vir, info.ty, info.indirect, info.assigned)
        else {
            return false;
        };
        if info.cell || info.in_cell || t != e || (assigned && indirect) {
            return false;
        }
        let (et, any) = (self.cx.ty(e), self.cx.any_ty());
        let avt = self.cx.ty(any);
        // The name owns its value, as `bind_local` has it, but where the arm of a `match` takes that
        // over later, or it is bound by reference: then it names the one kept beside it.
        let owns = self.info[id.0 as usize].droppable || !self.cx.tracked(e);
        let own = !indirect && owns && (register || assigned);
        if assigned && !own {
            return false;
        }
        let value = match own {
            true => Place::local(l),
            false => Place::local(self.temp(et)),
        };
        // Zero until one of them holds the part: what is zero drops as nothing.
        let raw = Place::local(self.temp(avt));
        self.zero_slot(&value, et);
        self.zero_slot(&raw, avt);
        let whole = held.then(|| {
            let whole = Place::local(self.temp(avt));
            self.zero_slot(&whole, avt);
            whole
        });
        let plain = |lw: &mut Self| {
            let part = lw.field_place(place, ty, i as u32);
            for x in lw.cx.in_place_parts(e) {
                lw.cx.note_identity_borrow(x);
            }
            // Moved out of a pair the pattern takes apart (`bind_local`), else a share of it.
            let part = match mode == UseMode::Move && !lw.share_binds {
                true => Operand::Copy(part),
                false => lw.share_value(Operand::Copy(part), e),
            };
            lw.assign(value.clone(), Rvalue::Use(part));
        };
        if self.cx.tuple_view(ty) {
            let hdr = self.content_with(place, ty, super::array_view::ViewSync::Slots(vec![]));
            let (is, v) = self.tuple_view_word(&hdr);
            let (view, own, done) = (self.new_block(), self.new_block(), self.new_block());
            self.branch(is, view, own);
            self.switch_to(view);
            let part = self.tuple_view_at(&v, i);
            self.assign(raw.clone(), Rvalue::Use(Operand::Copy(part)));
            self.goto(done);
            self.switch_to(own);
            plain(self);
            self.goto(done);
            self.switch_to(done);
        } else {
            plain(self);
        }
        for a in [Some(&raw), whole.as_ref()].into_iter().flatten() {
            self.own_place(a.clone(), any);
        }
        if own {
            if self.info[id.0 as usize].droppable {
                self.mark_init(id);
                self.register_local_drop(id);
            }
        } else {
            self.own_place(value.clone(), e);
            let at = match indirect {
                true => self.addr(value.clone()),
                false => Operand::Copy(value.clone()),
            };
            self.assign(Place::local(l), Rvalue::Use(at));
            // `value` owns it: what keeps it takes a reference.
            self.info[id.0 as usize].droppable = false;
        }
        self.info[id.0 as usize].raw = Some(RawPart { raw, value, whole });
        true
    }

    /// Before a read of the local `id`: the part of a pair it was bound to, converted the first
    /// time. One that is no value of its type stops here, at each read.
    pub(super) fn raw_part_read(&mut self, id: hir::LocalId) {
        let info = &self.info[id.0 as usize];
        let (Some(part), e, vir, indirect) = (info.raw.clone(), info.ty, info.vir, info.indirect)
        else {
            return;
        };
        if self.dead() {
            return;
        }
        let (convert, done) = (self.new_block(), self.new_block());
        let is = self.holds_part(&part.raw);
        self.branch(is, convert, done);
        self.switch_to(convert);
        let any = self.cx.any_ty();
        let avt = self.cx.ty(any);
        let taken = self.share_value(Operand::Copy(part.raw.clone()), any);
        let taken = Place::local(self.copy_to_temp(taken, avt));
        let x = self.any_unbox_view(&taken, any, e);
        if !self.dead() {
            self.assign(part.value.clone(), Rvalue::Use(x));
            self.drop_glue(part.raw.clone(), any);
            self.zero_slot(&part.raw, avt);
            if let Some(l) = vir.filter(|l| !indirect && part.value != Place::local(*l)) {
                self.assign(Place::local(l), Rvalue::Use(Operand::Copy(part.value)));
            }
            self.goto(done);
        }
        self.switch_to(done);
    }

    /// The local `id` is about to get another value: what it was bound to is not read any more.
    pub(super) fn raw_part_replaced(&mut self, id: hir::LocalId) {
        let Some(part) = self.info[id.0 as usize].raw.clone() else {
            return;
        };
        if !self.dead() {
            let any = self.cx.any_ty();
            let avt = self.cx.ty(any);
            self.drop_glue(part.raw.clone(), any);
            self.zero_slot(&part.raw, avt);
        }
    }

    /// What capture `c` of closure `f` holds of a part it takes as an `any`; `None` for any other.
    pub(super) fn captured_part(&mut self, f: &hir::FnDef, c: &hir::Capture) -> Option<Operand> {
        let info = &self.info[c.outer.0 as usize];
        let part = info.raw.clone()?;
        let (whole, e) = (part.whole.clone()?, info.ty);
        let taken = f.params.iter().find(|p| p.local == c.inner)?.ty;
        if !self.cx.is_dynamic(taken) || self.dead() {
            return None;
        }
        let any = self.cx.any_ty();
        // Made once: the part as it is, or the value it was converted to.
        let (make, raw, value, done) = (
            self.new_block(),
            self.new_block(),
            self.new_block(),
            self.new_block(),
        );
        let has = self.holds_part(&whole);
        self.branch(has, done, make);
        self.switch_to(make);
        let is = self.holds_part(&part.raw);
        self.branch(is, raw, value);
        self.switch_to(raw);
        let v = self.share_value(Operand::Copy(part.raw), any);
        self.assign(whole.clone(), Rvalue::Use(v));
        self.goto(done);
        self.switch_to(value);
        let v = self.share_value(Operand::Copy(part.value), e);
        self.any_box_into(v, e, &whole);
        self.goto(done);
        self.switch_to(done);
        Some(match c.mode {
            PassMode::Borrow | PassMode::BorrowMut => self.addr(whole),
            PassMode::Owned | PassMode::Copy => self.share_value(Operand::Copy(whole), any),
        })
    }

    /// Does the `any` at `p` hold a part, not zero?
    fn holds_part(&mut self, p: &Place) -> Operand {
        let table = Operand::Copy(proj(p, Proj::Field(1)));
        self.non_null(table)
    }

    /// Prints the pair at `place` of type `ty` as what it was made from, on the way to the block
    /// given; one that is no view goes on here. `None` for another type.
    pub(super) fn format_lazy_pair(
        &mut self,
        buf: &Operand,
        place: &Place,
        ty: TyId,
        depth: &Operand,
    ) -> Option<BlockId> {
        if !self.cx.lazy_tuple(ty) || !self.cx.tuple_view(ty) {
            return None;
        }
        let hdr = self.content_with(place, ty, super::array_view::ViewSync::Slots(vec![]));
        let (is, v) = self.tuple_view_word(&hdr);
        let (view, plain, done) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(is, view, plain);
        self.switch_to(view);
        let any = self.cx.any_ty();
        let target = self.tuple_view_target(&v);
        self.format_nested(buf, &target, any, depth);
        self.goto(done);
        self.switch_to(plain);
        Some(done)
    }

    /// Does `p` bind no name that the body has?
    pub(super) fn unnamed(&self, p: &Pat) -> bool {
        match &p.kind {
            PatKind::Wildcard => true,
            PatKind::Binding(id, _) => {
                !self.init_local(*id) && self.info[id.0 as usize].fate & NAMED == 0
            }
            PatKind::Tuple(ps) => ps.iter().all(|p| self.unnamed(p)),
            _ => false,
        }
    }

    /// The rest of a `for...of` over the array `arr` of the view type `ty` from element `k` on, whose
    /// body names no element (`for (const _ of Object.values(o)) n++`): none is converted.
    pub(super) fn for_of_unread(
        &mut self,
        label: &Option<String>,
        (arr, ty, k): (&Place, TyId, Local),
        body: &hir::Block,
    ) {
        let first = self.loop_start();
        let (cond_bb, body_bb, exit) = (self.new_block(), self.new_block(), self.new_block());
        self.goto(cond_bb);
        self.switch_to(cond_bb);
        let kv = Operand::Copy(Place::local(k));
        let len = self.view_len(arr, ty);
        let more = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Lt, kv.clone(), len));
        self.branch(more, body_bb, exit);
        self.switch_to(body_bb);
        self.push_scope(ScopeKind::Loop {
            label: label.clone(),
            brk: exit,
            cont: cond_bb,
        });
        self.push_scope(ScopeKind::Block);
        let next = self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::Add, kv, cint(1, Ty::U64)));
        self.assign(Place::local(k), Rvalue::Use(next));
        self.block(body);
        self.pop_scope();
        self.goto(cond_bb);
        self.pop_scope();
        self.note_loop(cond_bb, first);
        self.switch_to(exit);
    }
}
