//! Shaped records (#379 records part 1; std/lang/hooks/record_shaped.velt, std/prelude/record.velt):
//! a record literal of the program's own code whose keys are names (sema `record_literal.rs`) is
//! `recordShapedNew(shape, slots)`: its keys are a static made here (`recordShapeOf`, the *shape*:
//! their number, then the strings, each a static string's three words), its values a slot array,
//! both in a `RecordShaped` object that the record's field 4 (`view`) holds with bit 0 set. Field
//! 0, the map, stays empty until the record turns into a plain one (`recordUnshape`).
//!
//! Only the *shaped types* can hold a shape: the record types `recordShapedPut` (in
//! `recordShapedNew`, which only such literals call) is lowered for, found as facts like the
//! record view types (record_view.rs); the first pass starts from the literals' types
//! (`Cx::shaped_literals`) and has to find each. In any other record type `recordShapedIs` is `false` and
//! the other intrinsics are no code, so a program without such literals compiles as before.
//!
//! A type can be a view type and a shaped type: field 4 then holds a view's source (an aligned
//! pointer, bit 0 clear), a shape (bit 0 set) or 0, and the view paths read it through
//! [`FnLower::view_word`], which is 0 for a shape. Glue that reads field 0 (a copy, a transfer,
//! formatting, reflection) and `recordViewSync` turn a shaped record into a plain one first; its
//! drop releases the `RecordShaped`.
//!
//! In a program where readers of an `RwLock` may be at a record of the type at once, no record of it
//! stays shaped: a literal's turns into a plain one as it is made (`Cx::plain_literals`), so that no
//! read does it.

use velt_sema::hir::{self, Intrinsic, TyId, TyKind};

use super::hook_calls::{self as hooks, ty, HookTy};
use super::late_answers::No;
use super::module_state::{walk_block_all, walk_expr_all};
use super::operand::proj;
use super::record_view::VIEW_FIELD;
use super::{cint, unit, Cx, FnLower};
use crate::vir::{self, BinOp, Const, Operand, Place, Proj, Rvalue, Ty, STR_AGG};

/// The hook class a shaped record's field 4 points at (tagged).
const SHAPED: &str = velt_common::std_hook!(record_shaped);
/// The hook a shaped literal calls.
const SHAPED_NEW: &str = velt_common::std_hook!(record_shaped_new);
/// The tag of a shape in field 4 (a view's source, an object's address, has bit 0 clear).
const SHAPE_TAG: i128 = 1;
/// The bytes of one key in a shape: a static string's three words.
const KEY_BYTES: u64 = 24;

impl Cx<'_> {
    /// May a value of the record type `t` be shaped?
    pub(super) fn record_shaped(&self, t: TyId) -> bool {
        let yes = self.boxing.record_shaped.has(|| self.ph_rep(t));
        if !yes {
            self.late.note(|| No::Shaped(t));
        }
        yes
    }

    /// May any record of the program be shaped?
    pub(super) fn has_record_shapes(&self) -> bool {
        !self.boxing.record_shaped.is_empty()
    }

    /// The shaped types implied by this pass's facts.
    pub(super) fn close_record_shaped(&mut self, next: &mut super::boxing::Boxing) {
        let targets = self.facts.record_shaped_targets.iter().copied();
        next.record_shaped.extend(targets);
    }

    /// The shaped types that show before anything is lowered: those of the literals in the
    /// program's own functions, but for a generic function's of its type parameters. The first pass
    /// starts from them, so that it lowers what std does with a shaped record and finds what that
    /// shares: found by the pass as facts, they would cost a pass more.
    ///
    /// Only functions the entry reaches by calls, references, closures, constructors and module
    /// constants count: a package brings many that a program never calls, and a type taken for a shaped one that
    /// the pass doesn't find ([`Self::shaped_found`]) costs a pass itself.
    pub(super) fn shaped_literals(&self) -> Vec<TyId> {
        let Some(new) = self.std_hook_if_loaded(SHAPED_NEW) else {
            return vec![];
        };
        let mut found = vec![];
        let mut todo: Vec<hir::DefId> = self.hir.entry().into_iter().collect();
        let mut seen: rustc_hash::FxHashSet<hir::DefId> = todo.iter().copied().collect();
        while let Some(d) = todo.pop() {
            let mut note = |e: &hir::Expr| {
                let used = match &e.kind {
                    hir::ExprKind::Call {
                        callee: hir::Callee::Def(d, _),
                        ..
                    } => {
                        if *d == new && !found.contains(&e.ty) {
                            found.push(e.ty);
                        }
                        Some(*d)
                    }
                    hir::ExprKind::FnRef(d, _)
                    | hir::ExprKind::Closure(d)
                    | hir::ExprKind::Global(d) => Some(*d),
                    hir::ExprKind::New { def, .. } => match self.hir.def(*def) {
                        hir::Def::Adt(a) => a.ctor,
                        _ => None,
                    },
                    _ => None,
                };
                todo.extend(used.filter(|d| seen.insert(*d)));
            };
            match self.hir.def(d) {
                hir::Def::Fn(f) if !self.in_std(f) => walk_block_all(&f.body.block, &mut note),
                hir::Def::Global(g) => walk_expr_all(&g.init, &mut note),
                _ => {}
            }
        }
        found.retain(|t| !self.mentions_params(*t));
        found
    }

    /// Did this pass lower a literal of each of `types` ([`Self::shaped_literals`])?
    pub(super) fn shaped_found(&self, types: &[TyId]) -> bool {
        types
            .iter()
            .all(|t| self.facts.record_shaped_targets.contains(t))
    }

    /// Is `t` a `RecordShaped`?
    pub(super) fn is_record_shaped(&mut self, t: TyId) -> bool {
        matches!(self.kind(t), TyKind::Adt(d, _)
            if matches!(self.hir.def(d), hir::Def::Adt(a) if a.name == SHAPED))
    }

    /// `RecordShaped<V>` for the record type `t` (`Record<K, V>`).
    fn shaped_ty(&mut self, t: TyId) -> Option<TyId> {
        let d = self.std_hook_if_loaded(SHAPED)?;
        let TyKind::Adt(_, args) = self.raw_kind(t).clone() else {
            return None;
        };
        let v = *args.get(1)?;
        Some(self.intern(TyKind::Adt(d, vec![v])))
    }

    /// The static shape of the keys `keys`: their number, each one's tag ([`shape_tag`]), then
    /// each as a static string's three words (`{ptr, units << 32 | len, 0}`, strings.rs).
    /// Memoized.
    fn shape_static(&mut self, keys: Vec<String>) -> vir::StaticId {
        if let Some(&id) = self.shapes_made.get(&keys) {
            return id;
        }
        let n = keys.len();
        let mut bytes = vec![0u8; 8 + n * (8 + KEY_BYTES as usize)];
        bytes[..8].copy_from_slice(&(n as u64).to_le_bytes());
        let mut relocs = vec![];
        for (i, k) in keys.iter().enumerate() {
            bytes[8 + i * 8..16 + i * 8].copy_from_slice(&shape_tag(k.as_bytes()).to_le_bytes());
            let at = 8 + n * 8 + i * KEY_BYTES as usize;
            let mut text = k.as_bytes().to_vec();
            if text.is_empty() {
                text.push(0);
            }
            let text = self.static_bytes(text, 1);
            relocs.push((at as u32, Const::Static(text)));
            bytes[at + 8..at + 16].copy_from_slice(&super::strings::str_w1(k).to_le_bytes());
        }
        let id = vir::StaticId(self.statics.len() as u32);
        self.statics.push(vir::StaticData {
            bytes,
            align: 8,
            relocs,
            mutable: None,
            ..Default::default()
        });
        self.shapes_made.insert(keys, id);
        id
    }
}

/// A key's tag in a shape, as std's `shapeTag` computes it at run time: the byte length, then the
/// first, last and middle bytes (0 for the empty key). Two keys with different tags differ, so a
/// scan compares the strings only where the tags match.
fn shape_tag(b: &[u8]) -> u64 {
    match b {
        [] => 0,
        _ => {
            let n = b.len();
            n as u64 | u64::from(b[0]) << 32 | u64::from(b[n - 1]) << 40 | u64::from(b[n / 2]) << 48
        }
    }
}

impl FnLower<'_, '_> {
    /// Field 4 of the record of type `ty` at `r` as a view reads it: the word, or in a type that
    /// may also be shaped, 0 for a shape (`word & ((word & 1) - 1)`).
    pub(super) fn view_word(&mut self, r: &Place, ty: TyId) -> Operand {
        let word = Operand::Copy(self.field_place(r, ty, VIEW_FIELD));
        if !self.cx.record_shaped(ty) {
            return word;
        }
        let tag = self.u64_op(BinOp::BitAnd, word.clone(), cint(SHAPE_TAG, Ty::U64));
        let mask = self.u64_op(BinOp::Sub, tag, cint(1, Ty::U64));
        self.u64_op(BinOp::BitAnd, word, mask)
    }

    /// Whether the record of the shaped type `ty` at `r` is shaped (bit 0 of field 4).
    fn shaped_is(&mut self, r: &Place, ty: TyId) -> Operand {
        let word = Operand::Copy(self.field_place(r, ty, VIEW_FIELD));
        let tag = self.u64_op(BinOp::BitAnd, word, cint(SHAPE_TAG, Ty::U64));
        self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Ne, tag, cint(0, Ty::U64)))
    }

    /// The `RecordShaped` of the shaped record of type `ty` at `r` (borrowed: field 4's).
    fn shaped_ptr(&mut self, r: &Place, ty: TyId) -> Operand {
        let word = Operand::Copy(self.field_place(r, ty, VIEW_FIELD));
        let clear = self.u64_op(BinOp::BitAnd, word, cint(i128::from(!1u64), Ty::U64));
        self.rvalue_temp(Ty::Ptr, Rvalue::Cast(clear, Ty::Ptr))
    }

    /// For the record of type `ty` at `r`: `body` when it is shaped, on to the block after.
    fn when_shaped(&mut self, r: &Place, ty: TyId, body: impl FnOnce(&mut Self)) {
        let is = self.shaped_is(r, ty);
        let (yes, join) = (self.new_block(), self.new_block());
        self.branch(is, yes, join);
        self.switch_to(yes);
        body(self);
        self.goto(join);
        self.switch_to(join);
    }

    /// The record of type `ty` at `r` made a plain one if it is shaped (`recordUnshape`): before
    /// glue reads its map, or a record view's sync. Nothing in a type that is no shaped type.
    pub(super) fn record_unshape(&mut self, r: &Place, ty: TyId) {
        if !self.cx.record_shaped(ty) {
            return;
        }
        let TyKind::Adt(_, args) = self.cx.kind(ty).clone() else {
            return;
        };
        let [k, v] = args.as_slice() else {
            return;
        };
        let (k, v) = (*k, *v);
        let me = Operand::Copy(r.clone());
        self.when_shaped(r, ty, |lw| {
            hooks::record_unshape(lw, [k, v], ty::Record::arg(me)).emit_std(lw);
        });
    }

    /// The drop of the record of type `ty` at `r` (its object, about to be freed): a shaped
    /// record's `RecordShaped` is released.
    pub(super) fn record_shaped_drop(&mut self, r: &Place, ty: TyId) {
        if !self.cx.record_shaped(ty) {
            return;
        }
        let Some(sty) = self.cx.shaped_ty(ty) else {
            return;
        };
        let at = r.clone();
        self.when_shaped(r, ty, |lw| {
            let p = lw.shaped_ptr(&at, ty);
            let sp = lw.record_place(p);
            lw.drop_glue(sp, sty);
        });
    }

    /// The trace of the record of type `ty` at `r` (glue/trace.rs): the objects a shaped record's
    /// slots refer to, which its map doesn't hold.
    pub(super) fn record_shaped_trace(
        &mut self,
        r: &Place,
        ty: TyId,
        tv: (crate::vir::Local, crate::vir::Local),
    ) {
        if !self.cx.record_shaped(ty) {
            return;
        }
        let Some(sty) = self.cx.shaped_ty(ty) else {
            return;
        };
        let at = r.clone();
        self.when_shaped(r, ty, |lw| {
            let p = lw.shaped_ptr(&at, ty);
            let sp = lw.record_place(p);
            lw.trace_part(sp, sty, tv);
        });
    }

    /// The `recordShape*` and `recordShaped*` intrinsics (module docs).
    pub(super) fn record_shaped_intrinsic(
        &mut self,
        i: Intrinsic,
        args: &[hir::Expr],
        ty: TyId,
    ) -> Operand {
        match i {
            Intrinsic::RecordShapeOf => {
                let keys = args.iter().filter_map(literal_str).collect::<Vec<_>>();
                if keys.len() != args.len() {
                    super::ice("a record shape of a key that is no string literal");
                }
                let id = self.cx.shape_static(keys);
                let addr = Operand::Const(Const::Static(id), Ty::Ptr);
                self.rvalue_temp(Ty::U64, Rvalue::Cast(addr, Ty::U64))
            }
            Intrinsic::RecordShapeLen => {
                let shape = self.expr(&args[0]);
                self.shape_word(shape, cint(0, Ty::U64))
            }
            Intrinsic::RecordShapeTag => {
                let shape = self.expr(&args[0]);
                let i = self.expr(&args[1]);
                let w = self.u64_op(BinOp::Add, i, cint(1, Ty::U64));
                self.shape_word(shape, w)
            }
            Intrinsic::RecordShapeKeyStr => {
                let kt = self.sub(args[0].ty);
                if !matches!(self.cx.kind(kt), TyKind::Str) {
                    return self.str_lit("");
                }
                let v = self.projection_base(&args[0], super::async_fn::BoxHold::No);
                let p = self.operand_place(v, Ty::Agg(STR_AGG));
                // Borrowed: the key's own words.
                let out = self.temp(Ty::Agg(STR_AGG));
                self.assign(Place::local(out), Rvalue::Use(Operand::Copy(p)));
                Operand::Copy(Place::local(out))
            }
            Intrinsic::RecordShapeKey => {
                let st = self.sub(ty);
                if !matches!(self.cx.kind(st), TyKind::Str) {
                    let vt = self.cx.ty(st);
                    return self.zero_value(vt);
                }
                let shape = self.expr(&args[0]);
                let i = self.expr(&args[1]);
                // After the count and the count's tags.
                let n = self.shape_word(shape.clone(), cint(0, Ty::U64));
                let tags = self.u64_op(BinOp::Mul, n, cint(8, Ty::U64));
                let off = self.u64_op(BinOp::Mul, i, cint(i128::from(KEY_BYTES), Ty::U64));
                let off = self.u64_op(BinOp::Add, off, tags);
                let off = self.u64_op(BinOp::Add, off, cint(8, Ty::U64));
                let at = self.u64_op(BinOp::Add, shape, off);
                let p = self.rvalue_temp(Ty::Ptr, Rvalue::Cast(at, Ty::Ptr));
                let pp = self.record_place(p);
                // A static string: its words are the value, with nothing to count.
                let s = proj(&pp, Proj::Deref(Ty::Agg(STR_AGG)));
                let out = self.temp(Ty::Agg(STR_AGG));
                self.assign(Place::local(out), Rvalue::Use(Operand::Copy(s)));
                Operand::Copy(Place::local(out))
            }
            _ => self.record_shaped_op(i, args, ty),
        }
    }

    /// Word `w` of the shape at `shape` (word 0: the count; 1 to n: the keys' tags).
    fn shape_word(&mut self, shape: Operand, w: Operand) -> Operand {
        let off = self.u64_op(BinOp::Mul, w, cint(8, Ty::U64));
        let at = self.u64_op(BinOp::Add, shape, off);
        let p = self.rvalue_temp(Ty::Ptr, Rvalue::Cast(at, Ty::Ptr));
        let pp = self.record_place(p);
        self.rvalue_temp(
            Ty::U64,
            Rvalue::Use(Operand::Copy(proj(&pp, Proj::Deref(Ty::U64)))),
        )
    }

    /// The `recordShaped*` intrinsics on a record (their first argument).
    fn record_shaped_op(&mut self, i: Intrinsic, args: &[hir::Expr], ty: TyId) -> Operand {
        let Some(r) = args.first() else {
            return unit();
        };
        let rty = self.sub(r.ty);
        if i == Intrinsic::RecordShapedPut {
            let t = self.cx.ph_rep(rty);
            self.cx.facts.record_shaped_targets.insert(t);
        }
        if !self.cx.record_shaped(rty) {
            return match i {
                Intrinsic::RecordShapedIs => Operand::Const(Const::Bool(false), Ty::Bool),
                Intrinsic::RecordShapedOf => {
                    let st = self.sub(ty);
                    let vt = self.cx.ty(st);
                    self.zero_value(vt)
                }
                Intrinsic::RecordShapedPut => {
                    // Not a shaped type in this pass yet (the facts make it one in the next):
                    // the shape is a temporary, which its scope releases.
                    self.expr(&args[1]);
                    unit()
                }
                _ => unit(),
            };
        }
        let r = self.expr(r);
        let r = self.record_place(r);
        match i {
            Intrinsic::RecordShapedIs => self.shaped_is(&r, rty),
            // Borrowed, as sema treats an intrinsic's result: a `let` takes its own reference.
            Intrinsic::RecordShapedOf => self.shaped_ptr(&r, rty),
            Intrinsic::RecordShapedPut => {
                // The record is new: field 4 is 0. The shape's reference moves into it.
                let s = self.consume(&args[1]);
                let word = self.rvalue_temp(Ty::U64, Rvalue::Cast(s, Ty::U64));
                let tagged = self.u64_op(BinOp::BitOr, word, cint(SHAPE_TAG, Ty::U64));
                let slot = self.field_place(&r, rty, VIEW_FIELD);
                self.assign(slot, Rvalue::Use(tagged));
                if self.cx.plain_literals(rty) {
                    self.record_unshape(&r, rty);
                }
                unit()
            }
            _ => {
                let Some(sty) = self.cx.shaped_ty(rty) else {
                    return unit();
                };
                let at = r.clone();
                self.when_shaped(&r, rty, |lw| {
                    let p = lw.shaped_ptr(&at, rty);
                    let sp = lw.record_place(p);
                    lw.drop_glue(sp, sty);
                    let slot = lw.field_place(&at, rty, VIEW_FIELD);
                    lw.assign(slot, Rvalue::Use(cint(0, Ty::U64)));
                });
                unit()
            }
        }
    }
}

/// Whether `i` is one of the `recordShape*` / `recordShaped*` intrinsics lowered here.
pub(super) fn is_shaped_intrinsic(i: Intrinsic) -> bool {
    matches!(
        i,
        Intrinsic::RecordShapeOf
            | Intrinsic::RecordShapeLen
            | Intrinsic::RecordShapeKey
            | Intrinsic::RecordShapeTag
            | Intrinsic::RecordShapeKeyStr
            | Intrinsic::RecordShapedIs
            | Intrinsic::RecordShapedOf
            | Intrinsic::RecordShapedPut
            | Intrinsic::RecordShapedClear
    )
}

/// The text of a string literal expression.
fn literal_str(e: &hir::Expr) -> Option<String> {
    match &e.kind {
        hir::ExprKind::Lit(hir::Lit::Str(s)) => Some(s.to_string()),
        _ => None,
    }
}
