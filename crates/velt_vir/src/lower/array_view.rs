//! Array views (#1485; std/lang/hooks): an `any` holding an array of another
//! element type, converted to `U[]` (`kids as JSXChild[]`, also as a union member, and a cast
//! `xs as U[]` of an existing array, which sema writes through `any`), is a view of that one
//! array, as in Node, not a copy.
//!
//! Only the *view types* can hold a view: the array types an `any` is converted to in the
//! program's own code, and the arrays among their element types (nested arrays, a recursive
//! union such as `JSXChild`). They are boxed. A view is a box whose header is
//! `{ data: view | 1, len: 0, cap: 0 }`, `view` the hook `ArrayView<U>`: the original
//! array as an `any` (`__target`) and a mirror `U[]` of its elements (`__seen`). No pointer is
//! tagged, so retain and release are those of any box. A plain array's data pointer is never odd
//! (#1963): buffers come from the allocator, and empty arrays have an even dangling pointer
//! (Rust's own for bytes is 1). On a view type:
//!
//! | operation | `data & 1` clear | `data & 1` set (a view) |
//! |---|---|---|
//! | `length` | the header's | the original's (`arrayViewLen`) |
//! | a read or write of element `i` (an index, a `for...of` step) | the header | the mirror, element `i` synced with the original first (`arrayViewSyncAt`); a write goes back for element `i` only (`arrayViewFlushAt`) |
//! | `push`, `pop`, `truncate`, swaps | the change | the change on the mirror, synced for its length (and the elements swapped or popped), then the changed elements written back |
//! | any other access to the contents (`content`) | the header | the mirror, synced with the original first (`arrayViewSync`) |
//! | any other change | the change | the change on the mirror, then written back (`arrayViewFlush`) |
//! | the stable sort (`sort(cmp)`) | the sort | a sorted copy of the mirror as the mirror, written back (`arrayViewSort`) |
//! | to `any` | the array | the original (`__target`) |
//! | drop | the elements and buffer | the view object, and the view's entry in the table |
//! | deep copy, transfer | the elements | a plain array of the mirror's elements (no longer in the table) |
//!
//! So a loop over a view costs a plain loop plus a conversion of each element it reaches,
//! and a view reads and converts only the elements a read reaches.
//!
//! **Identity.** An array has at most one live view of each view type: std keeps a
//! table from (the original's data pointer, the view type) to the view's box (rt_abi.md
//! "Views"), which a conversion asks first, as #1491's object views do. So two conversions of
//! one array to `U[]` are one value (`===`, `indexOf`, `Set` and `Map` keys), sharing one
//! mirror. The view's drop removes its entry; a view that stops being one (a transfer to
//! another thread makes it a plain array) leaves the table first.
//!
//! A program without such a conversion has no view types and compiles as before.

use rustc_hash::FxHashSet;
use velt_sema::hir::{self, TyId, TyKind};

use super::boxing::Boxing;
use super::glue::Glue;
use super::hook_calls::{self as hooks, ty, HookTy};
use super::operand::proj;
use super::{cint, ice, Cx, FnLower};
use crate::vir::{self, BinOp, Const, Operand, Place, Proj, Rvalue, Ty};

pub(super) const VIEW_CLASS: &str = velt_common::std_hook!(array_view);
/// Whether the program has views at all (its calls: `hook_calls.rs`).
const VIEW_NEW: &str = velt_common::std_hook!(array_view_new);

/// What an access to a view's contents needs of the mirror (`content_with`).
pub(super) enum ViewSync {
    /// Every element (`arrayViewSync`).
    All,
    /// The original's length, the new elements converted (`arrayViewSyncLen`).
    Len,
    /// That, and the last element up to date (a `pop`).
    Last,
    /// The elements at these indices (`u64` operands) up to date (`arrayViewSyncAt`).
    Slots(Vec<Operand>),
    /// A place for the element at this index, which a store replaces unread (`arrayViewSyncSet`).
    Store(Operand),
}

/// What a change through a view writes back to the original (`view_flush`).
pub(super) enum ViewFlush {
    /// Every element, and the length (`arrayViewFlush`).
    All,
    /// The elements from this index (`u64`) on, and the length (`arrayViewFlushFrom`).
    From(Operand),
    /// The elements at these indices (`u64` operands) (`arrayViewFlushAt`), written into (`v[i].x = 1`)
    /// or replaced (`x += 1`).
    Slots(Vec<Operand>),
    /// The same, each given a value: it goes back also when it is the one the original has, since a
    /// proxy's `set` trap sees that (#6772).
    Stored(Vec<Operand>),
    /// The elements a write by address changed since [`FnLower::view_keep`]
    /// (`arrayViewFlushKept`).
    Kept,
}

impl Cx<'_> {
    /// The number std's table of array views keys the view type `t` by: one per type, in
    /// the order lowering meets them, so that the VIR does not depend on how sema numbers types
    /// (std modules loaded up front or during the check: lazy-std.md "Loading on demand").
    pub(super) fn view_key(&mut self, t: TyId) -> Operand {
        cint(
            self.number_of(super::program::Numbered::Type, t.0) as i128,
            Ty::U64,
        )
    }

    /// May a value of the array type `t` be a view?
    pub(super) fn array_view(&self, t: TyId) -> bool {
        !self.boxing.array_views.is_empty() && self.boxing.array_views.contains(&self.ph_rep(t))
    }

    /// May an array of elements `e` be a view?
    pub(super) fn array_view_of(&mut self, e: TyId) -> bool {
        if self.boxing.array_views.is_empty() {
            return false;
        }
        let t = self.intern(TyKind::Array(e));
        self.array_view(t)
    }

    /// Record an `AnyTo` to the array type `t` (not counted in the standard library).
    pub(super) fn note_array_view(&mut self, t: TyId) {
        // The conversions of a shared std body's glue are the std body's (shape/glue.rs).
        let std = self.shapes.std_glue
            || self.cur_def.is_some_and(|d| match self.hir.def(d) {
                hir::Def::Fn(f) => f
                    .name
                    .starts_with(velt_common::std_modules::CANONICAL_PREFIX),
                _ => false,
            });
        let TyKind::Array(mut e) = self.raw_kind(t).clone() else {
            return;
        };
        if std {
            return;
        }
        self.facts.array_view_targets.insert(t);
        // Its elements' record members convert in std (union_record_view.rs).
        self.note_inner_records(e);
        // The view converts its elements out of `any` (`arrayViewSyncAt`, in the prelude):
        // an object among them may be a view too (any_view.rs), as when the program converts
        // one itself.
        while let TyKind::Array(x) = self.raw_kind(e).clone() {
            e = x;
        }
        if matches!(self.raw_kind(e), TyKind::Adt(..)) {
            self.note_proxy_target(e);
        }
    }

    /// The view types implied by this pass's facts: the targets and the arrays their elements
    /// hold, each boxed.
    pub(super) fn close_array_views(&mut self, next: &mut Boxing) {
        let mut work: Vec<TyId> = self.facts.array_view_targets.iter().copied().collect();
        if work.is_empty() || !self.views_demanded(VIEW_NEW) {
            return;
        }
        let mut seen = FxHashSet::default();
        while let Some(t) = work.pop() {
            let TyKind::Array(e) = self.raw_kind(t).clone() else {
                continue;
            };
            // Atomics are used where they are, and an array of anything else holds none: an
            // `any` holds the array itself or a `TypeError` says so (#5986).
            if self.is_atomic(e) {
                continue;
            }
            if next.array_views.insert(t) {
                next.boxes.insert(t);
                self.inner_arrays(e, &mut work, &mut seen);
            }
        }
    }

    /// The array types a value of `t` holds as itself, an option's payload or a union member.
    fn inner_arrays(&mut self, t: TyId, out: &mut Vec<TyId>, seen: &mut FxHashSet<TyId>) {
        if !seen.insert(t) {
            return;
        }
        match self.raw_kind(t).clone() {
            TyKind::Array(_) => out.push(t),
            TyKind::Option(x, _) => self.inner_arrays(x, out, seen),
            TyKind::Adt(d, _) if self.is_union(t) => {
                let n = self.enum_def(d).variants.len() as u32;
                for v in 0..n {
                    for p in self.variant_tys(t, v) {
                        self.inner_arrays(p, out, seen);
                    }
                }
            }
            _ => {}
        }
    }
}

impl FnLower<'_, '_> {
    /// The type `ArrayView<e>`.
    fn view_class(&mut self, e: TyId) -> TyId {
        let d = self.cx.std_hook(VIEW_CLASS);
        self.cx.intern(TyKind::Adt(d, vec![e]))
    }

    /// The place of field `name` of the `ArrayView<e>` object `v` (untagged).
    pub(super) fn view_field(&mut self, v: &Operand, e: TyId, name: &str) -> Place {
        let cls = self.view_class(e);
        let TyKind::Adt(d, _) = self.cx.kind(cls) else {
            ice("`ArrayView` is not a class")
        };
        let fields = &self.cx.adt_def(d).fields;
        let Some(i) = fields.iter().position(|f| f.name == name) else {
            ice(format_args!("`ArrayView` without `{name}`"))
        };
        self.proxy_hot_place(v, cls, i as u32)
    }

    /// Is the header at `hdr` a view's?
    pub(super) fn view_tagged(&mut self, hdr: &Place) -> Operand {
        let d = Operand::Copy(proj(hdr, Proj::Field(0)));
        self.view_test(hdr, d)
    }

    /// The view object of the header at `hdr` when it is a view: `(is_view, untagged)`.
    pub(super) fn array_view_of_hdr(&mut self, hdr: &Place) -> (Operand, Operand) {
        let d = self.rvalue_temp(
            Ty::Ptr,
            Rvalue::Use(Operand::Copy(proj(hdr, Proj::Field(0)))),
        );
        let is = self.view_test(hdr, d.clone());
        (is, self.proxy_untag(d))
    }

    /// Whether the header at `hdr`, whose data pointer is `d`, is a view's: a view's header is
    /// its tagged view object (bit 0 set) with length and capacity 0 (`array_view_new`). Bit 0
    /// alone is not enough: an array over memory it doesn't own (`addressArray`, a constant
    /// table) starts where that memory does, at an odd address for a string's bytes (an inline
    /// string's, a literal's the linker packs byte by byte), and has elements; an empty one at an
    /// odd address has its bit 0 cleared where it is made (`addressArray`'s lowering), and an
    /// owned one has a capacity (`addressArrayOwned`'s owner).
    fn view_test(&mut self, hdr: &Place, d: Operand) -> Operand {
        let tagged = self.proxy_tagged(d);
        let len = Operand::Copy(proj(hdr, Proj::Field(1)));
        let cap = Operand::Copy(proj(hdr, Proj::Field(2)));
        let both = self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::BitOr, len, cap));
        let empty = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, both, cint(0, Ty::U64)));
        let is = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::BitAnd, tagged, empty));
        self.note_view_test(hdr, &is);
        is
    }

    /// In `AnyTo` to the view type `ty`, of the `any` at `p` (owned) holding no `ty`: when it
    /// holds an array (or a tuple, or a proxy of one), a view of it, moved into `out`, and on to `done`;
    /// anything else goes on in the current block.
    pub(super) fn array_view_make(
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
        let v = self.array_view_new(p, ty);
        if self.cast_error_caught() {
            self.array_view_checked(&v, p, ty);
        }
        self.assign(out.clone(), Rvalue::Use(v));
        self.goto(done);
        self.switch_to(no);
    }

    /// After the view `v` (a box of the view type `ty`, which took the `any` at `p`) is made by
    /// a conversion whose `TypeError` a `catch` takes (any_errors.rs `cast_error_caught`): its
    /// elements converted now (`arrayViewCheck`), and the first that is not an element its
    /// conversion's `TypeError` (#5294). Converted when a read reached it, an element's
    /// `TypeError` came from std's view code, which stops the program, past that `catch`.
    fn array_view_checked(&mut self, v: &Operand, p: &Place, ty: TyId) {
        let e = self.elem_ty(ty);
        let payload = self.cx.payload_ty(ty);
        let pp = self.operand_place(v.clone(), Ty::Ptr);
        let (_, obj) = self.array_view_of_hdr(&proj(&pp, Proj::Deref(payload)));
        let msg = hooks::array_view_check(self, [e], ty::ArrayView::arg(obj))
            .emit(self)
            .place();
        let tag = self.any_tag_of(Operand::Copy(proj(&msg, Proj::Field(1))));
        let undef = cint(super::any::TAG_UNDEFINED as i128, Ty::U64);
        let ok = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, tag, undef));
        let (fine, failed) = (self.new_block(), self.new_block());
        self.branch(ok, fine, failed);
        self.switch_to(failed);
        // The view holds the `any` it took: it goes with the view, not as the conversion's.
        let held = (self.cast_fail.drop).take_if(|(q, _)| q == p);
        let vp = self.operand_place(v.clone(), Ty::Ptr);
        self.drop_glue(vp, ty);
        self.cast_failed_with(msg.clone());
        self.cast_fail.drop = held.or(self.cast_fail.drop.take());
        self.switch_to(fine);
        // An `undefined` given back as `any` may still hold a block of its own.
        let any = self.cx.any_ty();
        self.drop_glue(msg, any);
    }

    /// The view of type `ty` of the array the `any` at `p` holds (moved in): the array's live
    /// view of that type (a new reference to it; the `any` is released), or a new one, which
    /// becomes its live view.
    pub(super) fn array_view_new(&mut self, p: &Place, ty: TyId) -> Operand {
        let e = self.elem_ty(ty);
        let data = self.rvalue_temp(Ty::Ptr, Rvalue::Use(Operand::Copy(proj(p, Proj::Field(0)))));
        let out = Place::local(self.temp(Ty::Ptr));
        let live = Place::local(self.temp(Ty::Ptr));
        let key = self.cx.view_key(ty);
        self.array_view_get(
            hooks::Construct::View,
            data.clone(),
            key.clone(),
            live.clone(),
        );
        let has = self.non_null(Operand::Copy(live.clone()));
        let (hit, miss, join) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(has, hit, miss);
        self.switch_to(hit);
        let kept = self.share_value(Operand::Copy(live), ty);
        let any = self.cx.any_ty();
        self.drop_glue(p.clone(), any);
        self.assign(out.clone(), Rvalue::Use(kept));
        self.goto(join);
        self.switch_to(miss);
        let arg = self.addr(p.clone());
        let r = self.temp(Ty::Ptr);
        hooks::array_view_new(self, [e], ty::Any::moved(arg)).emit_to(self, Place::local(r));
        let tagged = self.proxy_tag(Operand::Copy(Place::local(r)));
        let a = self.cx.array_agg();
        let parts = vec![tagged, cint(0, Ty::U64), cint(0, Ty::U64)];
        let hdr = self.rvalue_temp(Ty::Agg(a), Rvalue::Aggregate(a, parts));
        let bx = self.box_value(hdr, ty);
        let bx = self.rvalue_temp(Ty::Ptr, Rvalue::Use(bx));
        self.array_view_put(hooks::Construct::View, data, key, bx.clone());
        self.assign(out.clone(), Rvalue::Use(bx));
        self.goto(join);
        self.switch_to(join);
        Operand::Copy(out)
    }

    /// The view of an array of `e` whose view object is `v` (untagged) leaves the table of
    /// views (it is dropped, or stops being a view). The table is given the view object, not
    /// the view's box: a box address passed to it would make the backend assume that any call
    /// may change a box of this type in the function, a plain array's in its loops too.
    fn view_unlist(&mut self, e: TyId, v: &Operand) {
        let t = self.cx.intern(TyKind::Array(e));
        let target = self.view_field(v, e, "target");
        let data = Operand::Copy(proj(&target, Proj::Field(0)));
        let key = self.cx.view_key(t);
        self.array_view_remove(hooks::Construct::View, data, key, v.clone());
    }

    /// The header to operate on for the inline value `hdr` of the view type `t`: the header
    /// itself, or for a view its mirror, brought up to date with the original as `sync` needs.
    pub(super) fn view_inline(&mut self, hdr: Place, t: TyId, sync: ViewSync) -> Place {
        let e = self.elem_ty(t);
        let (is, v) = self.array_view_of_hdr(&hdr);
        let at = Place::local(self.temp(Ty::Ptr));
        let len = Operand::Copy(proj(&hdr, Proj::Field(1)));
        let here = self.addr(hdr);
        self.assign(at.clone(), Rvalue::Use(here));
        let (yes, join) = (self.new_block(), self.new_block());
        if let Some(i) = sync.one() {
            // A view's own header has length 0: an index below the header's length is
            // a plain array's element, read with no test of the view bit.
            let inb = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Lt, i.clone(), len));
            let test = self.new_block();
            self.branch(inb, join, test);
            self.switch_to(test);
        }
        self.branch(is, yes, join);
        self.switch_to(yes);
        let flag = |b| ty::Bool::arg(Operand::Const(Const::Bool(b), Ty::Bool));
        let view = || ty::ArrayView::arg(v.clone());
        // Where a `catch` of this function takes a `TypeError`, an element that is not of the
        // view's type throws it here (#5314); converted in std's code it would stop the program.
        let caught = self.user_body && self.cast_error_caught();
        match sync {
            ViewSync::Store(i) => self.view_store_sync(v.clone(), e, i, caught),
            ViewSync::All if caught => {
                let msg = hooks::array_view_check(self, [e], view())
                    .emit(self)
                    .place();
                self.view_check_failed(msg);
            }
            ViewSync::Len | ViewSync::Last if caught => {
                let last = flag(matches!(sync, ViewSync::Last));
                let ok = hooks::array_view_check_len(self, [e], view(), last);
                let ok = ok.emit(self).op();
                self.view_checked(v.clone(), e, ok, |_| {});
            }
            ViewSync::Slots(at) if caught => {
                for i in at {
                    self.view_check_at(v.clone(), e, i);
                }
            }
            ViewSync::All => _ = hooks::array_view_sync(self, [e], view()).emit(self),
            ViewSync::Len => {
                _ = hooks::array_view_sync_len(self, [e], view(), flag(false)).emit(self);
            }
            ViewSync::Last => {
                _ = hooks::array_view_sync_len(self, [e], view(), flag(true)).emit(self);
            }
            ViewSync::Slots(at) => {
                for i in at {
                    let i = ty::USize::arg(i);
                    _ = hooks::array_view_sync_at(self, [e], view(), i).emit(self);
                }
            }
        }
        let seen = self.view_field(&v, e, "seen");
        self.assign(at.clone(), Rvalue::Use(Operand::Copy(seen)));
        self.goto(join);
        self.switch_to(join);
        let payload = self.cx.payload_ty(t);
        proj(&at, Proj::Deref(payload))
    }

    /// Element `i` of the view object `v` of elements `e` up to date, in a function whose `catch`
    /// takes a `TypeError`: thrown there where the element is not an `e` (`arrayViewCheckAt`).
    pub(super) fn view_check_at(&mut self, v: Operand, e: TyId, i: Operand) {
        let (view, i) = (ty::ArrayView::arg(v.clone()), ty::USize::arg(i));
        let ok = hooks::array_view_check_at(self, [e], view, i)
            .emit(self)
            .op();
        self.view_checked(v, e, ok, |_| {});
    }

    /// After a check of the view object `v` of elements `e`: where not `ok`, the `TypeError` of
    /// the element that failed is thrown here. (A read tests one flag, not a message.)
    /// `before` releases what the access owns.
    pub(super) fn view_checked(
        &mut self,
        v: Operand,
        e: TyId,
        ok: Operand,
        before: impl FnOnce(&mut Self),
    ) {
        let (fine, failed) = (self.new_block(), self.new_block());
        self.branch(ok, fine, failed);
        self.switch_to(failed);
        before(self);
        let msg = hooks::array_view_fault(self, [e], ty::ArrayView::arg(v))
            .emit(self)
            .place();
        self.cast_failed_with(msg);
        self.switch_to(fine);
    }

    /// After a check of a view gave `msg` (an `any`, owned): `undefined`, or the message of the
    /// `TypeError` to throw here.
    fn view_check_failed(&mut self, msg: Place) {
        let tag = self.any_tag_of(Operand::Copy(proj(&msg, Proj::Field(1))));
        let undef = cint(super::any::TAG_UNDEFINED as i128, Ty::U64);
        let ok = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, tag, undef));
        let (fine, failed) = (self.new_block(), self.new_block());
        self.branch(ok, fine, failed);
        self.switch_to(failed);
        self.cast_failed_with(msg.clone());
        self.switch_to(fine);
        let any = self.cx.any_ty();
        self.drop_glue(msg, any);
    }

    /// Before code outside Velt writes by address into the array of the view type `t` whose box
    /// pointer is `bx` (its mirror, synced): a view keeps the mirror as it is, so
    /// [`ViewFlush::Kept`] writes back only what that write changed.
    pub(super) fn view_keep(&mut self, bx: Operand, t: TyId) {
        if self.dead() {
            return;
        }
        let e = self.elem_ty(t);
        let payload = self.cx.payload_ty(t);
        let pp = self.operand_place(bx, Ty::Ptr);
        let (is, v) = self.array_view_of_hdr(&proj(&pp, Proj::Deref(payload)));
        let (yes, join) = (self.new_block(), self.new_block());
        self.branch(is, yes, join);
        self.switch_to(yes);
        _ = hooks::array_view_keep(self, [e], ty::ArrayView::arg(v)).emit(self);
        self.goto(join);
        self.switch_to(join);
    }

    /// After a change through the array of the view type `t` whose box pointer is `bx`: a
    /// view writes its mirror back to the original, as much of it as `what` says changed.
    pub(super) fn view_flush(&mut self, bx: Operand, t: TyId, what: ViewFlush) {
        if self.dead() {
            return;
        }
        let e = self.elem_ty(t);
        let payload = self.cx.payload_ty(t);
        let pp = self.operand_place(bx, Ty::Ptr);
        let (is, v) = self.array_view_of_hdr(&proj(&pp, Proj::Deref(payload)));
        let (yes, join) = (self.new_block(), self.new_block());
        self.branch(is, yes, join);
        self.switch_to(yes);
        let view = || ty::ArrayView::arg(v.clone());
        let stored = matches!(what, ViewFlush::Stored(_));
        match what {
            ViewFlush::All => _ = hooks::array_view_flush(self, [e], view()).emit(self),
            ViewFlush::Kept => _ = hooks::array_view_flush_kept(self, [e], view()).emit(self),
            ViewFlush::From(i) => {
                let i = ty::USize::arg(i);
                _ = hooks::array_view_flush_from(self, [e], view(), i).emit(self);
            }
            ViewFlush::Slots(at) | ViewFlush::Stored(at) => {
                for i in at {
                    let seen = self.view_field(&v, e, "seen");
                    let kept = self.extras_aside((&seen, t), &i, e);
                    let i = ty::USize::arg(i);
                    let stored = ty::Bool::arg(cint(i128::from(stored), Ty::Bool));
                    _ = hooks::array_view_flush_at(self, [e], view(), i, stored).emit(self);
                    self.extras_restore(kept);
                }
            }
        }
        self.goto(join);
        self.switch_to(join);
    }

    /// Before element `i` of the array at `seen` (of type `arr`, elements `e`), a view's mirror of
    /// another array, is written back into that one after a write into it: its extra keys are set
    /// aside, so that it goes back as the type's fields alone. With them it would replace the
    /// original's element, the object they are read in, by a copy of it. What
    /// [`Self::extras_restore`] takes: where they were, and the field's content.
    fn extras_aside(
        &mut self,
        (seen, arr): (&Place, TyId),
        i: &Operand,
        e: TyId,
    ) -> Option<(Place, Place)> {
        // In code shared by element types nothing writes into an element, only over it.
        if self.cx.is_ph(e) || self.cx.extras_slot(e).is_none() || self.cx.ty(e) != Ty::Ptr {
            return None;
        }
        // The address of the field, `null` for no such element.
        let at = Place::local(self.temp(Ty::Ptr));
        let held = Place::local(self.temp(Ty::Ptr));
        let null = || Rvalue::Use(cint(0, Ty::Ptr));
        self.assign(at.clone(), null());
        self.assign(held.clone(), null());
        let content = self.content(seen, arr);
        let len = Operand::Copy(proj(&content, Proj::Field(1)));
        let inside = Rvalue::Binary(BinOp::Lt, i.clone(), len);
        let inside = self.rvalue_temp(Ty::Bool, inside);
        let (there, done) = (self.new_block(), self.new_block());
        self.branch(inside, there, done);
        self.switch_to(there);
        let ep = self.elem_place(&content, i.clone(), e);
        let p = Place::local(self.copy_to_temp(Operand::Copy(ep), Ty::Ptr));
        // An element that is a view of the original's (#5879): the write went to that object.
        if self.cx.proxiable(e) {
            let tagged = self.proxy_tagged(Operand::Copy(p.clone()));
            let own = self.new_block();
            self.branch(tagged, done, own);
            self.switch_to(own);
        }
        if let Some(slot) = self.extras_place(&p, e) {
            let a = self.addr(slot.clone());
            self.assign(at.clone(), Rvalue::Use(a));
            self.assign(held.clone(), Rvalue::Use(Operand::Copy(slot.clone())));
            self.assign(slot, null());
        }
        self.goto(done);
        self.switch_to(done);
        Some((at, held))
    }

    /// The extra keys [`Self::extras_aside`] set aside, back where they were.
    fn extras_restore(&mut self, kept: Option<(Place, Place)>) {
        let Some((at, held)) = kept.filter(|_| !self.dead()) else {
            return;
        };
        let some = Rvalue::Binary(BinOp::Ne, Operand::Copy(at.clone()), cint(0, Ty::Ptr));
        let some = self.rvalue_temp(Ty::Bool, some);
        let (there, done) = (self.new_block(), self.new_block());
        self.branch(some, there, done);
        self.switch_to(there);
        self.assign(
            proj(&at, Proj::Deref(Ty::Ptr)),
            Rvalue::Use(Operand::Copy(held)),
        );
        self.goto(done);
        self.switch_to(done);
    }

    /// About to write into the counted object of type `ty` whose pointer `p` holds, as part of
    /// an assignment target (rc.rs `write_barrier`, the lock set; a view's write-back).
    pub(super) fn target_barrier(&mut self, p: &Place, ty: TyId) {
        let view = self.cx.array_view(ty) || self.cx.tuple_view(ty);
        if view && !self.read_target && !self.dead() {
            let bx = self.rvalue_temp(Ty::Ptr, Rvalue::Use(Operand::Copy(p.clone())));
            if let Some(w) = &mut self.view_writes {
                w.push((bx, ty, ViewFlush::All));
            }
        }
        if !self.read_target && self.cx.lock_counted(ty) && !self.dead() {
            self.write_barrier(Operand::Copy(p.clone()), ty);
        }
    }

    /// `f` (an assignment), with the views its target goes through written back after it.
    pub(super) fn with_view_writes(&mut self, f: impl FnOnce(&mut Self) -> Operand) -> Operand {
        if self.cx.boxing.array_views.is_empty() && self.cx.boxing.tuple_views.is_empty() {
            return f(self);
        }
        let outer = self.view_writes.replace(vec![]);
        let r = f(self);
        let ws = std::mem::replace(&mut self.view_writes, outer).unwrap_or_default();
        for (bx, t, what) in ws {
            match self.cx.tuple_view(t) {
                true => self.tuple_view_flush(bx, t, &what),
                false => self.view_flush(bx, t, what),
            }
        }
        r
    }

    /// The `(data, table)` of the `any` for the box `data` (owned) of the view type `t`, whose
    /// own table is `table`: for a view, the original array (a new reference; the view is
    /// released).
    pub(super) fn view_any_parts(
        &mut self,
        data: Operand,
        table: Operand,
        t: TyId,
    ) -> (Operand, Operand) {
        let e = self.elem_ty(t);
        let payload = self.cx.payload_ty(t);
        let bx = Place::local(self.copy_to_temp(data, Ty::Ptr));
        let (d, tb) = (self.temp(Ty::Ptr), self.temp(Ty::Ptr));
        self.assign(Place::local(d), Rvalue::Use(Operand::Copy(bx.clone())));
        self.assign(Place::local(tb), Rvalue::Use(table));
        let pp = self.operand_place(Operand::Copy(bx.clone()), Ty::Ptr);
        let (is, v) = self.array_view_of_hdr(&proj(&pp, Proj::Deref(payload)));
        let (yes, join) = (self.new_block(), self.new_block());
        self.branch(is, yes, join);
        self.switch_to(yes);
        let target = self.view_field(&v, e, "target");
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

    /// In the drop of the inline value `arr` of an array of `e`: a view releases its view
    /// object (`Glue::ViewDrop`, out of line, so the drop of a plain array stays as small as
    /// in a program without views and is inlined as there); anything else runs `rest`. The
    /// current block then continues after the drop on both paths.
    pub(super) fn view_drop(&mut self, arr: &Place, e: TyId, rest: impl FnOnce(&mut Self)) {
        // A mirror is a plain array (only the outermost one: its elements may be views).
        if std::mem::take(&mut self.mirror_drop) || !self.cx.array_view_of(e) {
            return rest(self);
        }
        let is = self.view_tagged(arr);
        let (yes, no, join) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(is, yes, no);
        self.switch_to(yes);
        let t = self.cx.intern(TyKind::Array(e));
        let at = self.addr(arr.clone());
        self.call_glue(Glue::ViewDrop, t, vec![at]);
        self.goto(join);
        self.switch_to(no);
        rest(self);
        self.goto(join);
        self.switch_to(join);
    }

    /// The body of `Glue::ViewDrop` for the view type `t`: the view whose header `p` points at
    /// leaves the table of views, and its view object is released. The view object's drop
    /// drops its mirror by `Glue::MirrorDrop` (`drop_field`), not by the view type's drop, so
    /// that drop (which calls this) is not recursive and is inlined as a plain array's is.
    pub(super) fn view_drop_body(&mut self, p: vir::Local, t: TyId) {
        if self.cx.tuple_view(t) {
            return self.tuple_view_drop_body(p, t);
        }
        let e = self.elem_ty(t);
        let payload = self.cx.payload_ty(t);
        let arr = Place {
            local: p,
            proj: vec![Proj::Deref(payload)],
        };
        let (_, v) = self.array_view_of_hdr(&arr);
        self.view_unlist(e, &v);
        let cls = self.view_class(e);
        let vp = Place::local(self.copy_to_temp(v, Ty::Ptr));
        self.drop_glue(vp, cls);
        self.terminate(vir::Terminator::Return(super::unit()));
    }

    /// Is field `f` of the class type `ty` a view's mirror (`ArrayView.__seen`)?
    pub(super) fn view_mirror_field(&mut self, ty: TyId, f: u32) -> bool {
        if self.cx.boxing.array_views.is_empty() {
            return false;
        }
        let TyKind::Adt(d, _) = self.cx.kind(ty) else {
            return false;
        };
        let def = self.cx.adt_def(d);
        def.name == VIEW_CLASS && def.fields.get(f as usize).is_some_and(|x| x.name == "seen")
    }

    /// Before a deep copy or transfer of the inline value at `arr` of an array of `e`: a view
    /// becomes a plain array of its mirror's elements (deep-copied), and the view is released.
    pub(super) fn view_materialize(&mut self, arr: &Place, e: TyId) {
        if !self.cx.array_view_of(e) {
            return;
        }
        let t = self.cx.intern(TyKind::Array(e));
        let (is, v) = self.array_view_of_hdr(arr);
        let (yes, join) = (self.new_block(), self.new_block());
        self.branch(is, yes, join);
        self.switch_to(yes);
        let m = self.view_inline(arr.clone(), t, ViewSync::All);
        let a = self.cx.array_agg();
        let fresh = Place::local(self.temp(Ty::Agg(a)));
        self.clone_array(&m, &fresh, e);
        self.view_unlist(e, &v);
        let cls = self.view_class(e);
        let vp = Place::local(self.copy_to_temp(v, Ty::Ptr));
        self.drop_glue(vp, cls);
        self.assign(arr.clone(), Rvalue::Use(Operand::Copy(fresh)));
        self.goto(join);
        self.switch_to(join);
    }
}

impl FnLower<'_, '_> {
    /// Before an operation that moves elements' bits between arrays (the stable sort's
    /// `ArrayMove` / `ArraySetLen`) on the array of type `t` whose box pointer `bx` holds: a view
    /// stops with a `TypeError`, since its mirror must stay whole between write-backs.
    pub(super) fn view_unsupported(&mut self, bx: &Place, t: TyId, what: &str) {
        if !self.cx.array_view(t) || self.dead() {
            return;
        }
        let payload = self.cx.payload_ty(t);
        let pp = self.operand_place(Operand::Copy(bx.clone()), Ty::Ptr);
        let (is, _) = self.array_view_of_hdr(&proj(&pp, Proj::Deref(payload)));
        let (yes, join) = (self.new_block(), self.new_block());
        self.branch(is, yes, join);
        self.switch_to(yes);
        self.panic_msg(&format!(
            "TypeError: {what} on an array view (an array converted to another element type) is not supported yet (#1485)"
        ));
        self.terminate(crate::vir::Terminator::Unreachable);
        self.switch_to(join);
    }
}

impl FnLower<'_, '_> {
    /// In `AnyTo` to the union `ty` (`n` variants) of the `any` at `p` (owned) that holds none
    /// of its members: when the union has an array member that is a view type and the `any`
    /// holds an array, a view of it as that member, into `out`, and on to `done`.
    pub(super) fn union_array_view(
        &mut self,
        p: &Place,
        desc: Operand,
        ty: TyId,
        n: u32,
        out: &Place,
        done: vir::BlockId,
    ) {
        for v in 0..n {
            let [pt] = self.cx.variant_tys(ty, v)[..] else {
                continue;
            };
            if matches!(self.cx.kind(pt), TyKind::Array(_)) {
                self.cx.note_array_view(pt);
            }
            if !self.cx.array_view(pt) {
                continue;
            }
            let is = self.holds_array(p, desc);
            let (yes, no) = (self.new_block(), self.new_block());
            self.branch(is, yes, no);
            self.switch_to(yes);
            let val = self.array_view_new(p, pt);
            let view = self.cx.view(ty, v);
            let vp = proj(out, Proj::Cast(view));
            self.assign(
                proj(&vp, Proj::Field(0)),
                Rvalue::Use(cint(v as i128, Ty::U32)),
            );
            self.assign(proj(&vp, Proj::Field(1)), Rvalue::Use(val));
            self.goto(done);
            self.switch_to(no);
            return;
        }
    }
}
