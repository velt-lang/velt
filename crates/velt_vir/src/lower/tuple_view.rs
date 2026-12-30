//! Tuple views (#3055; std/lang/hooks/tuple_view.velt): a tuple converted to a tuple type of
//! other element types (sema's `dynamic_tuple_view`: `[object, string]` passed where a
//! `[Record<string, any>, string]` is expected, written `AnyTo(U, t as any)`), or an `any`
//! holding an array or a tuple converted to a tuple type, is a view of that one value, as in
//! Node, not a copy.
//!
//! Only the *tuple view types* can hold a view: the tuple types an `any` is converted to in the
//! program's own code. They are boxed, and their box holds a word before the elements: 0 for a
//! plain tuple, else the `TupleView` object (the original as an `any`) tagged with bit 0, as an
//! array view's header is, so that std's table of array views (rt_abi.md "Views") holds
//! tuple views too: its entry is the view's box, whose first word is the tagged view object. The
//! elements after it are the view's mirror, the original's converted to the view's element
//! types. On a view type:
//!
//! | operation | word 0 | word set (a view) |
//! |---|---|---|
//! | a read of element `i` | the element | element `i` brought up to date first: the original's (`tupleViewAt`) converted, unless the mirror's is the same value (`tupleViewKeeps`) |
//! | a write of element `i` | the element | the element, then written back to the original (`tupleViewSet`) |
//! | any other access to the contents | the elements | each element brought up to date first |
//! | to `any` | the tuple | the original |
//! | drop | the elements | the elements, the view object, and the view's entry in the table |
//! | deep copy, transfer | the elements | a plain tuple of the elements brought up to date |
//!
//! **Identity.** A value has at most one live view of each view type: a conversion asks the
//! table first (keyed by the original's data pointer and the view type), so two conversions of
//! one value to `U` are one value (`===`, `Set` keys).
//!
//! **Loops.** A view word test is noted for loop versioning (view_unswitch/): a loop with such
//! tests runs a copy without them while no `TupleView` is alive, which std counts.
//!
//! A program without such a conversion has no view types and compiles as before.

use velt_sema::hir::{self, TyId, TyKind};

use super::array_view::{ViewFlush, ViewSync};
use super::array_view_index::Reach;
use super::boxing::Boxing;
use super::hook_calls::{self as hooks, ty, HookTy};
use super::operand::proj;
use super::{cint, ice, Cx, FnLower};
use crate::vir::{self, Const, Operand, Place, Proj, Rvalue, Ty};

const VIEW_CLASS: &str = velt_common::std_hook!(tuple_view);
const VIEW_NEW: &str = velt_common::std_hook!(tuple_view_new);
pub(super) const VIEWS_LIVE: &str = velt_common::std_hook!(tuple_views_live);

impl Cx<'_> {
    /// May a value of the tuple type `t` be a view?
    pub(super) fn tuple_view(&self, t: TyId) -> bool {
        self.boxing.tuple_views.has(|| self.ph_rep(t))
    }

    /// Record an `AnyTo` to the tuple type `t` (not counted in the standard library).
    /// A view's element of a tuple type is converted from `any` too, so it is a view type as well
    /// (`[[number, string], string]` viewed as `[[number | string, string], string]`).
    pub(super) fn note_tuple_view(&mut self, t: TyId) {
        if self.counts_tuple_view(t) {
            for e in self.nested_tuples(t) {
                self.facts.tuple_view_targets.insert(e);
            }
        }
    }

    /// Record the tuple type `t` of a value converted to a tuple type through `any` (a view's
    /// original), boxed so that the view writes to the tuple itself, and its elements of tuple
    /// types (the originals of the view's elements).
    pub(super) fn note_tuple_view_source(&mut self, t: TyId) {
        if self.counts_tuple_view(t) {
            for e in self.nested_tuples(t) {
                self.facts.tuple_view_sources.insert(e);
            }
        }
    }

    /// Record the tuple type `t` of a value converted to an array type through `any` (an array
    /// view's original, array_view.rs), boxed with its elements of tuple types, so that the
    /// `any` the view holds is the tuple itself and a later write to the tuple shows through
    /// the view. Alone it makes no tuple view types.
    pub(super) fn note_array_view_source(&mut self, t: TyId) {
        if self.counts_tuple_view(t) {
            for e in self.nested_tuples(t) {
                self.note_identity_borrow(e);
            }
        }
    }

    /// The tuple type `t` and the tuple types of its elements, at any depth.
    fn nested_tuples(&self, t: TyId) -> Vec<TyId> {
        let mut out = vec![t];
        let mut i = 0;
        while i < out.len() {
            if let TyKind::Tuple(es) = self.raw_kind(out[i]) {
                for &e in es {
                    if matches!(self.raw_kind(e), TyKind::Tuple(_)) && !out.contains(&e) {
                        out.push(e);
                    }
                }
            }
            i += 1;
        }
        out
    }

    /// Is `t` a tuple type, met outside the standard library's bodies?
    fn counts_tuple_view(&self, t: TyId) -> bool {
        // The conversions of a shared std body's glue are the std body's (shape/glue.rs).
        let std = self.shapes.std_glue
            || self.cur_def.is_some_and(|d| match self.hir.def(d) {
                hir::Def::Fn(f) => f
                    .name
                    .starts_with(velt_common::std_modules::CANONICAL_PREFIX),
                _ => false,
            });
        // The glue of a type's `any` table (no definition of its own) converts for whichever
        // code put a value of that type into an `any`: the program's only where sema found such
        // a conversion in its code (velt_sema `tuple_conversions.rs`); else std's, which doesn't
        // count.
        let glue_for_std = self.cur_def.is_none()
            && !(self.hir.hooks_demanded())
                .contains(velt_common::std_hooks::hook_index::tuple_view_new);
        !std && !glue_for_std && matches!(self.raw_kind(t), TyKind::Tuple(_))
    }

    /// The view types implied by this pass's facts: the targets, each boxed, and the types of
    /// the tuples they view, boxed so that the `any` a view holds is the tuple itself.
    pub(super) fn close_tuple_views(&mut self, next: &mut Boxing) {
        if self.facts.tuple_view_targets.is_empty() {
            return;
        }
        // Sema demands the hooks where the program's code may make a view (velt_sema
        // `tuple_conversions.rs`); a view type it missed would be a copy, never a view.
        let demanded = (self.hir.hooks_demanded())
            .contains(velt_common::std_hooks::hook_index::tuple_view_new);
        if !demanded {
            ice("a tuple view type in a program sema demanded no tuple view hooks for");
        }
        if self.std_hook_if_loaded(VIEW_NEW).is_none() {
            return;
        }
        for &t in &self.facts.tuple_view_targets {
            next.tuple_views.insert(t);
            next.boxes.insert(t);
        }
        next.boxes
            .extend(self.facts.tuple_view_sources.iter().copied());
    }

    /// The inline buffer of `n` `any` values that a dynamic call passes its arguments in: the
    /// layout of the tuple type `[any; n]`, or a layout of its own when that type is a boxed
    /// view type (`x as [any, any]` in the program), so field `k` is always argument `k`.
    pub(super) fn any_args_ty(&mut self, n: usize) -> Ty {
        let any = self.any_ty();
        let tup = self.intern(TyKind::Tuple(vec![any; n]));
        match self.ty(tup) {
            Ty::Agg(a) if !self.boxed(tup) => Ty::Agg(a),
            _ => {
                let avt = self.ty(any);
                Ty::Agg(self.new_agg(format!("[any; {n}] arguments"), &vec![avt; n]))
            }
        }
    }

    /// The VIR fields before the elements of a value of the tuple type `t`: the view word.
    pub(super) fn tuple_view_base(&self, t: TyId) -> u32 {
        u32::from(self.tuple_view(t))
    }
}

impl FnLower<'_, '_> {
    /// In `AnyTo(ty, a)`: notes the tuple `a` was made from when `ty` is an array type (sema's
    /// `tuple_to_array.rs`: `[string, number]` as `readonly (string | number)[]`).
    pub(super) fn note_array_view_of_tuple(&mut self, a: &hir::Expr, ty: TyId) {
        if let (TyKind::Array(_), hir::ExprKind::ToDyn { expr, .. }) = (self.cx.kind(ty), &a.kind) {
            let src = self.sub(expr.ty);
            self.cx.note_array_view_source(src);
        }
    }

    /// `target_barrier` of an assignment whose target is field `index` of the tuple at `bp` (of
    /// type `bty`): a tuple view writes back only that element, since the others in its mirror
    /// may be stale (written since through the original or through another view).
    pub(super) fn field_target_barrier(&mut self, bp: &Place, bty: TyId, index: u32) {
        let mark = self.view_writes_mark();
        self.target_barrier(bp, bty);
        if self.cx.tuple_view(bty) {
            self.view_write_at(Reach::Through(mark), bty, cint(i128::from(index), Ty::U64));
        }
    }

    /// The instance of `tupleViewsLive` (view_unswitch/mod.rs).
    pub(super) fn tuple_views_live_fn(&mut self) -> vir::FuncId {
        let d = self.cx.std_hook(VIEWS_LIVE);
        self.cx.func_for_direct(d, vec![], self.mode)
    }

    /// The type `TupleView`.
    pub(super) fn tuple_view_class(&mut self) -> TyId {
        let d = self.cx.std_hook(VIEW_CLASS);
        self.cx.intern(TyKind::Adt(d, vec![]))
    }

    /// The place of the original (an `any`) of the `TupleView` object `v` (untagged).
    pub(super) fn tuple_view_target(&mut self, v: &Operand) -> Place {
        let cls = self.tuple_view_class();
        self.proxy_hot_place(v, cls, 0)
    }

    /// The view word of the inline value `hdr` of the view type `t`: `(is_view, untagged)`.
    pub(super) fn tuple_view_word(&mut self, hdr: &Place) -> (Operand, Operand) {
        let w = self.rvalue_temp(
            Ty::Ptr,
            Rvalue::Use(Operand::Copy(proj(hdr, Proj::Field(0)))),
        );
        let is = self.proxy_tagged(w.clone());
        (is, self.proxy_untag(w))
    }

    /// The element types of the tuple type `t`.
    pub(super) fn tuple_elems(&mut self, t: TyId) -> Vec<TyId> {
        match self.cx.kind(t) {
            TyKind::Tuple(es) => es,
            k => ice(format_args!("tuple view of {k:?}")),
        }
    }

    /// In `AnyTo` to the view type `ty`, of the `any` at `p` (owned) holding no `ty`: when it
    /// holds an array or a tuple, a view of it, moved into `out`, and on to `done`; anything
    /// else goes on in the current block.
    pub(super) fn tuple_view_make(
        &mut self,
        p: &Place,
        desc: Operand,
        ty: TyId,
        out: &Place,
        done: vir::BlockId,
    ) {
        let is = self.holds_array(p, desc);
        let (yes, no) = (self.new_block(), self.new_block());
        self.branch(is, yes, no);
        self.switch_to(yes);
        let v = self.tuple_view_new(p, ty, false);
        self.assign(out.clone(), Rvalue::Use(v));
        self.goto(done);
        self.switch_to(no);
    }

    /// The view of type `ty` of the value the `any` at `p` holds (moved in): its live view of
    /// that type (a new reference to it; the `any` is released), or a new one, which becomes its live
    /// view, its elements converted, or each where a read reaches it (`lazy`, lazy_parts.rs).
    pub(super) fn tuple_view_new(&mut self, p: &Place, ty: TyId, lazy: bool) -> Operand {
        let data = self.rvalue_temp(Ty::Ptr, Rvalue::Use(Operand::Copy(proj(p, Proj::Field(0)))));
        let out = Place::local(self.temp(Ty::Ptr));
        let live = Place::local(self.temp(Ty::Ptr));
        let key = self.cx.view_key(ty);
        self.array_view_get(
            hooks::Construct::TupleView,
            data.clone(),
            key.clone(),
            live.clone(),
        );
        let has = self.non_null(Operand::Copy(live.clone()));
        let (hit, miss, join) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(has, hit, miss);
        self.switch_to(hit);
        if self.keeps_members && !lazy && self.builds_integers(ty) {
            self.tuple_parts_fit(&live, ty);
        }
        let kept = self.share_value(Operand::Copy(live), ty);
        let any = self.cx.any_ty();
        self.drop_glue(p.clone(), any);
        let kept = match lazy {
            true => kept,
            false => self.all_parts_read(kept, ty),
        };
        self.assign(out.clone(), Rvalue::Use(kept));
        self.goto(join);
        self.switch_to(miss);
        let arg = self.addr(p.clone());
        let r = self.temp(Ty::Ptr);
        hooks::tuple_view_new(self, hooks::Construct::TupleView, ty::Any::moved(arg))
            .emit_to(self, Place::local(r));
        let v = Operand::Copy(Place::local(r));
        // Until the view is built, an element's failure drops what the conversion holds on its
        // way out: the view object, which has taken the `any`, and the elements converted so far
        // (#5300). As a fill of an object does (any_object_fill.rs): a site and a scope of its own.
        self.push_scope(super::ScopeKind::Block);
        let site = (self.cast_fail.site).replace((self.scopes.len() - 1, None, None));
        let held = (self.cast_fail.drop).take_if(|(q, _)| q == p);
        let class = self.tuple_view_class();
        let mut owed = vec![self.owe_drop(Place::local(r), class)];
        let mut parts = vec![self.proxy_tag(v.clone())];
        for (i, e) in self.tuple_elems(ty).into_iter().enumerate() {
            if lazy {
                if !self.cx.is_unit(e) {
                    let et = self.cx.ty(e);
                    let none = Place::local(self.temp(et));
                    self.zero_slot(&none, et);
                    parts.push(Operand::Copy(none));
                }
                continue;
            }
            let cur = self.tuple_view_at(&v, i);
            // An object is built as the write's, which its numbers stop here. The others are
            // converted as a cast's: they are noted after (any_kept.rs), read again then.
            let x = match self.keeps_members && self.builds_integers(e) {
                true => self.any_unbox_view_kept(&cur, e),
                false => self.any_unbox_cut(&cur, e),
            };
            if !self.cx.is_unit(e) {
                parts.push(self.owe_value(x, e, &mut owed));
            }
        }
        if !lazy {
            self.note_all_read(&v);
        }
        for key in owed {
            self.take_run(key);
        }
        self.pop_scope();
        self.cast_fail.drop = held.or(self.cast_fail.drop.take());
        self.cast_fail.site = site;
        let Ty::Agg(a) = self.cx.payload_ty(ty) else {
            ice("a tuple view's payload is no aggregate")
        };
        let agg = self.rvalue_temp(Ty::Agg(a), Rvalue::Aggregate(a, parts));
        let bx = self.box_value(agg, ty);
        let bx = self.rvalue_temp(Ty::Ptr, Rvalue::Use(bx));
        self.array_view_put(hooks::Construct::TupleView, data, key, bx.clone());
        self.assign(out.clone(), Rvalue::Use(bx));
        self.goto(join);
        self.switch_to(join);
        Operand::Copy(out)
    }

    /// Where a write passes a value that has a live view, the box at `live`: one a cast made may have
    /// cut the numbers of its objects. Each is built once more, as the write's, unless a write did so
    /// before. (A tuple held by one of its own objects: that is met once, any_memo.velt.)
    fn tuple_parts_fit(&mut self, live: &Place, ty: TyId) {
        let elems = self.tuple_elems(ty);
        let hdr = proj(live, Proj::Deref(self.cx.payload_ty(ty)));
        let (_, v) = self.tuple_view_word(&hdr);
        let kept = self.tuple_view_kept(&v);
        let (first, done) = (self.new_block(), self.new_block());
        self.branch(Operand::Copy(kept), done, first);
        self.switch_to(first);
        for (i, e) in elems.into_iter().enumerate() {
            if !self.builds_integers(e) {
                continue;
            }
            let cur = self.tuple_view_at(&v, i);
            let x = self.any_unbox_view_kept(&cur, e);
            let vt = self.cx.ty(e);
            let x = Place::local(self.copy_to_temp(x, vt));
            self.drop_glue(x, e);
        }
        self.goto(done);
        self.switch_to(done);
    }

    /// The element at `p`, an `any`, as its type `e`, as a cast converts it.
    fn any_unbox_cut(&mut self, p: &Place, e: TyId) -> Operand {
        let any = self.cx.any_ty();
        let members = std::mem::take(&mut self.keeps_members);
        let x = self.any_unbox_view(p, any, e);
        self.keeps_members = members;
        x
    }

    /// Element `i` of the original of the view object `v` (untagged), an owned `any`.
    pub(super) fn tuple_view_at(&mut self, v: &Operand, i: usize) -> Place {
        let any = self.cx.any_ty();
        let avt = self.cx.ty(any);
        let cur = Place::local(self.temp(avt));
        let at = cint(i as i128, Ty::U64);
        hooks::tuple_view_at(
            self,
            hooks::Construct::TupleView,
            ty::TupleView::arg(v.clone()),
            ty::USize::arg(at),
        )
        .emit_to(self, cur.clone());
        cur
    }

    /// The contents of the struct or tuple value at `base` of type `t` for an access to its
    /// field `index`: of a tuple view type, only that element is brought up to date.
    pub(super) fn field_content(&mut self, base: &Place, t: TyId, index: u32) -> Place {
        if !self.cx.tuple_view(t) {
            return self.content(base, t);
        }
        let at = cint(i128::from(index), Ty::U64);
        self.content_with(base, t, ViewSync::Slots(vec![at]))
    }

    /// The inline value `hdr` of the view type `t` to operate on: for a view, its elements in
    /// `sync` brought up to date with the original first (`Slots` of constant indices; `All`
    /// every element; anything else none).
    pub(super) fn tuple_view_inline(&mut self, hdr: Place, t: TyId, sync: &ViewSync) -> Place {
        let n = self.tuple_elems(t).len();
        let slots: Vec<usize> = match sync {
            ViewSync::All => (0..n).collect(),
            ViewSync::Slots(at) => at
                .iter()
                .filter_map(|o| match o {
                    Operand::Const(Const::Int(i), _) => Some(i.get() as usize),
                    _ => None,
                })
                .filter(|&i| i < n)
                .collect(),
            _ => vec![],
        };
        if slots.is_empty() {
            return hdr;
        }
        let (is, v) = self.tuple_view_word(&hdr);
        self.note_tuple_view_test(&is);
        let (yes, join) = (self.new_block(), self.new_block());
        self.branch(is, yes, join);
        self.switch_to(yes);
        // An element converted (a `T | null`) is held in a temporary on the way, for which the glue
        // that copies or transfers a tuple has no scope.
        let glue = self.scopes.is_empty();
        if glue {
            self.push_scope(super::ScopeKind::Temps);
        }
        for i in slots {
            self.tuple_view_sync_at(&hdr, t, &v, i);
        }
        if glue {
            self.pop_scope();
        }
        self.goto(join);
        self.switch_to(join);
        hdr
    }

    /// Element `i` of the view `hdr` (its view object `v`) brought up to date with the
    /// original's: kept when it is the same value, else the original's converted.
    fn tuple_view_sync_at(&mut self, hdr: &Place, t: TyId, v: &Operand, i: usize) {
        let e = self.tuple_elems(t)[i];
        if self.cx.is_unit(e) {
            return;
        }
        let any = self.cx.any_ty();
        let cur = self.tuple_view_at(v, i);
        let fp = proj(hdr, Proj::Field(self.cx.vir_field(t, i as u32)));
        let keeps = Place::local(self.temp(Ty::Bool));
        let (test, keep, take, join) = (
            self.new_block(),
            self.new_block(),
            self.new_block(),
            self.new_block(),
        );
        // Nothing is there yet to keep.
        let read = self.part_read(v, i);
        self.branch(read, test, take);
        self.switch_to(test);
        let cur_at = self.addr(cur.clone());
        hooks::tuple_view_keeps(
            self,
            hooks::Construct::TupleView,
            [e],
            ty::Gen::shared(fp.clone()),
            ty::Any::arg(cur_at),
        )
        .emit_to(self, keeps.clone());
        self.branch(Operand::Copy(keeps), keep, take);
        self.switch_to(keep);
        self.drop_glue(cur.clone(), any);
        self.goto(join);
        self.switch_to(take);
        let x = self.any_unbox_kept_if(&cur, e, |lw| {
            let kept = lw.tuple_view_kept(v);
            Operand::Copy(kept)
        });
        let et = self.cx.ty(e);
        let x = Place::local(self.copy_to_temp(x, et));
        self.drop_glue(fp.clone(), e);
        self.assign(fp, Rvalue::Use(Operand::Copy(x)));
        self.note_part_read(v, i);
        self.goto(join);
        self.switch_to(join);
    }

    /// After a change through the box `bx` (a pointer) of the view type `t`: for a view, the
    /// elements `what` names written back to the original.
    pub(super) fn tuple_view_flush(&mut self, bx: Operand, t: TyId, what: &ViewFlush) {
        let n = self.tuple_elems(t).len();
        let slots: Vec<usize> = match what {
            ViewFlush::Slots(at) | ViewFlush::Stored(at) => at
                .iter()
                .filter_map(|o| match o {
                    Operand::Const(Const::Int(i), _) => Some(i.get() as usize),
                    _ => None,
                })
                .filter(|&i| i < n)
                .collect(),
            _ => (0..n).collect(),
        };
        let payload = self.cx.payload_ty(t);
        let pp = self.operand_place(bx, Ty::Ptr);
        let hdr = proj(&pp, Proj::Deref(payload));
        let (is, v) = self.tuple_view_word(&hdr);
        self.note_tuple_view_test(&is);
        let (yes, join) = (self.new_block(), self.new_block());
        self.branch(is, yes, join);
        self.switch_to(yes);
        let es = self.tuple_elems(t);
        for i in slots {
            let e = es[i];
            if self.cx.is_unit(e) {
                continue;
            }
            let fp = proj(&hdr, Proj::Field(self.cx.vir_field(t, i as u32)));
            let shared = self.share_value(Operand::Copy(fp), e);
            let any = self.cx.any_ty();
            let avt = self.cx.ty(any);
            let x = Place::local(self.temp(avt));
            self.any_box_into(shared, e, &x);
            let at = cint(i as i128, Ty::U64);
            let xa = self.addr(x);
            _ = hooks::tuple_view_set(
                self,
                hooks::Construct::TupleView,
                ty::TupleView::arg(v.clone()),
                ty::USize::arg(at),
                ty::Any::moved(xa),
            )
            .emit(self);
        }
        self.goto(join);
        self.switch_to(join);
    }

    /// The `(data, table)` of the `any` for the box `data` (owned) of the view type `t`, whose
    /// own table is `table`: for a view, the original (a new reference; the view is released).
    pub(super) fn tuple_view_any_parts(
        &mut self,
        data: Operand,
        table: Operand,
        t: TyId,
    ) -> (Operand, Operand) {
        let payload = self.cx.payload_ty(t);
        let bx = Place::local(self.copy_to_temp(data, Ty::Ptr));
        let (d, tb) = (self.temp(Ty::Ptr), self.temp(Ty::Ptr));
        self.assign(Place::local(d), Rvalue::Use(Operand::Copy(bx.clone())));
        self.assign(Place::local(tb), Rvalue::Use(table));
        let pp = self.operand_place(Operand::Copy(bx.clone()), Ty::Ptr);
        let (is, v) = self.tuple_view_word(&proj(&pp, Proj::Deref(payload)));
        self.note_tuple_view_test(&is);
        let (yes, join) = (self.new_block(), self.new_block());
        self.branch(is, yes, join);
        self.switch_to(yes);
        let target = self.tuple_view_target(&v);
        let any = self.cx.any_ty();
        let shared = self.share_value(Operand::Copy(target), any);
        let avt = self.cx.ty(any);
        let held = Place::local(self.copy_to_temp(shared, avt));
        self.assign(
            Place::local(d),
            Rvalue::Use(Operand::Copy(proj(&held, Proj::Field(0)))),
        );
        self.assign(
            Place::local(tb),
            Rvalue::Use(Operand::Copy(proj(&held, Proj::Field(1)))),
        );
        self.drop_glue(bx, t);
        self.goto(join);
        self.switch_to(join);
        (
            Operand::Copy(Place::local(d)),
            Operand::Copy(Place::local(tb)),
        )
    }

    /// The inline value `hdr` of the view type `t` made a plain tuple (a transfer to another
    /// thread): for a view, its elements brought up to date, then the view leaves the table,
    /// its object is released, and the word is 0.
    pub(super) fn tuple_view_materialize(&mut self, hdr: &Place, t: TyId) {
        self.tuple_view_inline(hdr.clone(), t, &ViewSync::All);
        self.tuple_view_drop(hdr, t);
        self.assign(proj(hdr, Proj::Field(0)), Rvalue::Use(cint(0, Ty::Ptr)));
    }

    /// In the drop of the inline value `hdr` of the view type `t`: a view leaves the runtime's
    /// table and releases its view object.
    pub(super) fn tuple_view_drop(&mut self, hdr: &Place, t: TyId) {
        // Out of line (`Glue::ViewDrop`), so that the drop of a plain tuple stays as small as in
        // a program without views.
        let w = self.rvalue_temp(
            Ty::Ptr,
            Rvalue::Use(Operand::Copy(proj(hdr, Proj::Field(0)))),
        );
        let is = self.proxy_tagged(w);
        let (yes, join) = (self.new_block(), self.new_block());
        self.branch(is, yes, join);
        self.switch_to(yes);
        let at = self.addr(hdr.clone());
        self.call_glue(super::Glue::ViewDrop, t, vec![at]);
        self.goto(join);
        self.switch_to(join);
    }

    /// The body of `Glue::ViewDrop` for the tuple view type `t`: the view whose inline value
    /// `p` points at leaves std's table of views, and its view object is released.
    pub(super) fn tuple_view_drop_body(&mut self, p: vir::Local, t: TyId) {
        let payload = self.cx.payload_ty(t);
        let hdr = Place {
            local: p,
            proj: [Proj::Deref(payload)].into(),
        };
        let (_, v) = self.tuple_view_word(&hdr);
        let target = self.tuple_view_target(&v);
        let data = Operand::Copy(proj(&target, Proj::Field(0)));
        let key = self.cx.view_key(t);
        self.array_view_remove(hooks::Construct::TupleView, data, key, v.clone());
        let cls = self.tuple_view_class();
        let vp = Place::local(self.copy_to_temp(v, Ty::Ptr));
        self.drop_glue(vp, cls);
        self.terminate(vir::Terminator::Return(super::unit()));
    }
}
