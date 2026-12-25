//! The `undefined` of an array a constructor leaves unset (#4320). Where a constructor lets `this`
//! escape before it assigns an array field (`Program::unset_fields`), JavaScript reads
//! `undefined` there, passes it on and throws a `TypeError` where it is used as an object. A
//! boxed array's slot holds one immortal box instead of a null pointer: an empty array whose
//! count never reaches zero (`IMMORTAL`). Copies, stores and drops of it need no test; a use
//! of it as an object compares the array with it and stops with Node's `TypeError` there.
//!
//! The box (told by its data pointer, `MARK`) is allocated first thing in `velt_main`
//! (`init_undefined_array`) and its address kept
//! in one writable word (`Cx::undefined_array_word`, a mutable static read through the
//! `velt_atomic_*` externs; a VIR static is read-only otherwise). The exit's statics drop frees
//! it (`free_undefined_array`). A program without such a field gets none of this.

use velt_sema::hir::{self, TyId, TyKind};

use super::hook_calls::{self as hooks, ty, Construct, HookTy};
use super::operand::proj;
use super::{cint, unit, Cx, FnLower, ScopeKind, Work};
use crate::atomic::{AtomicCall, Order};
use crate::vir::{
    self, BinOp, Const, Function, Operand, Place, Proj, Rvalue, StaticData, StaticId, Ty, STR_AGG,
};

/// The count of the `undefined` box: far from 0 and from every flag bit of a count word (the
/// highest is `FROZEN`, 1 << 60), so no release takes it as the last and no test as unique.
const IMMORTAL: i128 = 1 << 40;

/// The `undefined` box's data pointer, which tells it from every array: all bits but the lowest,
/// at the target's pointer width (`0xFFFF_FFFE` on wasm32), so no target truncates it to the null
/// data pointer of an empty array. No allocation has it (it is not 4-aligned, and on 64-bit hosts
/// it is outside the user half), and it is even, so a view type doesn't read it as a view (whose
/// data pointer is odd, array_view.rs); with no length and no capacity nothing reads or frees it.
/// Telling it by its own header (in the cache line its length is in) needs no load of the word,
/// and LLVM may hoist the test out of a loop that doesn't change the array.
const MARK: i128 = -2;

/// Node's `TypeError` of destructuring `undefined` by elements.
pub(super) const NOT_ITERABLE: &str =
    "TypeError: undefined is not iterable (cannot read property Symbol(Symbol.iterator))";

impl Cx<'_> {
    /// Does the program have an array field a constructor may leave unset? Its slot then starts
    /// as the `undefined` box where the array is boxed.
    pub(super) fn undefined_arrays(&mut self) -> bool {
        !self.undefined_array_types().is_empty()
    }

    /// The array types (without type parameters) of the fields a constructor may leave unset:
    /// only their values may be the box (a `u8[]` in a program whose unset field is a `number[]`
    /// is never tested).
    pub(super) fn undefined_array_types(&mut self) -> Vec<TyId> {
        let hir = self.hir;
        let mut out = vec![];
        for &(d, i) in hir.unset_fields().all() {
            let velt_sema::hir::Def::Adt(a) = hir.def(d) else {
                continue;
            };
            let Some(f) = a.fields.get(i as usize) else {
                continue;
            };
            if matches!(self.kind(f.ty), TyKind::Array(_))
                && !self.mentions_params(f.ty)
                && !out.contains(&f.ty)
            {
                out.push(f.ty);
            }
        }
        out
    }

    /// The writable word holding the `undefined` box's address, made on first use. Memoized
    /// under a key no content has (alignment 0).
    pub(super) fn undefined_array_word(&mut self) -> StaticId {
        let key = (b"undefined array".to_vec(), 0);
        if let Some(&id) = self.static_map.get(&key) {
            return id;
        }
        let id = StaticId(self.statics.len() as u32);
        self.statics.push(StaticData {
            bytes: vec![0; 8],
            align: 8,
            relocs: vec![],
            mutable: Some(crate::tls::stable_id("velt.lower.undefined_array")),
            ..Default::default()
        });
        self.static_map.insert(key, id);
        id
    }

    /// Is `t` an array whose values may be the `undefined` box: a boxed array (a view type too) of
    /// an unset field's type?
    pub(super) fn may_be_undefined_array(&mut self, t: TyId) -> bool {
        !self.hir.unset_fields().is_empty()
            && matches!(self.kind(t), TyKind::Array(_))
            && self.boxed(t)
            && self.undefined_array_types().contains(&t)
    }
}

impl FnLower<'_, '_> {
    /// The `undefined` box's address. The word is written once, first thing in `velt_main`,
    /// before the program can start a thread (a thread's start orders it after), and never again:
    /// relaxed loads see it.
    pub(super) fn undefined_array(&mut self) -> Operand {
        let word = Operand::Const(Const::Static(self.cx.undefined_array_word()), Ty::Ptr);
        let load = AtomicCall::Load {
            bits: 64,
            order: Order::Relaxed,
        };
        let w = self.atomic_call(load, vec![word]);
        self.cast_to(w, Ty::U64, Ty::Ptr)
    }

    /// In `velt_main`: allocates the `undefined` box (an empty array) and keeps its address.
    pub(super) fn init_undefined_array(&mut self) {
        if !self.cx.undefined_arrays() {
            return;
        }
        let payload = Ty::Agg(self.cx.array_agg());
        let p = self.counted_alloc(payload);
        let pp = self.operand_place(p.clone(), Ty::Ptr);
        let empty = self.zero_value(payload);
        let hdr = proj(&pp, Proj::Deref(payload));
        self.assign(hdr.clone(), Rvalue::Use(empty));
        self.assign(proj(&hdr, Proj::Field(0)), Rvalue::Use(cint(MARK, Ty::Ptr)));
        let c = self.count_place(p.clone());
        self.assign(c, Rvalue::Use(cint(IMMORTAL, Ty::U64)));
        let word = Operand::Const(Const::Static(self.cx.undefined_array_word()), Ty::Ptr);
        let w = self.cast_to(p, Ty::Ptr, Ty::U64);
        let store = AtomicCall::Store {
            bits: 64,
            order: Order::Relaxed,
        };
        self.atomic_call(store, vec![word, w]);
    }

    /// In the exit's statics drop: frees the `undefined` box (for the leak counters).
    pub(super) fn free_undefined_array(&mut self) {
        if !self.cx.undefined_arrays() {
            return;
        }
        let p = self.undefined_array();
        let payload = Ty::Agg(self.cx.array_agg());
        self.counted_free(p, payload);
    }

    /// `Intrinsic::MayBeUndefined` of the path `e`: whether it is the `undefined` box, or the
    /// `undefined` of a union (undefined_union.rs), also of the one `e` is a member of. `false`
    /// for a type that never holds either (`never_undefined`).
    pub(super) fn maybe_undefined(&mut self, e: &hir::Expr) -> Operand {
        if self.never_undefined(e) {
            return Operand::Const(Const::Bool(false), Ty::Bool);
        }
        if self.undefined_union_of(e).is_none() {
            let (p, t) = (self.place_expr(e), self.sub(e.ty));
            return self.slot_empty(p, t);
        }
        let out = Place::local(self.temp(Ty::Bool));
        let no = || Rvalue::Use(Operand::Const(Const::Bool(false), Ty::Bool));
        let mut after = None;
        if let Some((union, t)) = self.undefined_union_of(e) {
            let p = self.place_expr(union);
            after = Some(self.when_slot_empty(&p, t, |lw| {
                let yes = Operand::Const(Const::Bool(true), Ty::Bool);
                lw.assign(out.clone(), Rvalue::Use(yes));
            }));
        }
        let t = self.sub(e.ty);
        let is = match self.may_be_undefined(t) {
            true => {
                let p = self.place_expr(e);
                Rvalue::Use(self.slot_empty(p, t))
            }
            false => no(),
        };
        self.assign(out.clone(), is);
        self.unset_join(after);
        Operand::Copy(out)
    }

    /// The union the member read `e` is of and its type, where that may be `undefined`.
    fn undefined_union_of<'a>(&mut self, e: &'a hir::Expr) -> Option<(&'a hir::Expr, TyId)> {
        let hir::ExprKind::UnwrapVariant { expr, .. } = &e.kind else {
            return None;
        };
        let t = self.sub(expr.ty);
        self.may_be_undefined(t).then_some((&**expr, t))
    }

    /// Whether `e`'s type never holds the `undefined` box: `MayBeUndefined(e)` is `false`, and
    /// sema's `If` on it lowers only its other branch, the code of a program without the box.
    pub(super) fn never_undefined(&mut self, e: &hir::Expr) -> bool {
        let t = self.sub(e.ty);
        !self.may_be_undefined(t) && self.undefined_union_of(e).is_none()
    }

    /// Whether the array pointer `p` is the `undefined` box.
    pub(super) fn is_undefined_array(&mut self, p: Operand) -> Operand {
        let payload = Ty::Agg(self.cx.array_agg());
        let pp = self.operand_place(p, Ty::Ptr);
        let data = Operand::Copy(proj(&proj(&pp, Proj::Deref(payload)), Proj::Field(0)));
        self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Eq, data, cint(MARK, Ty::Ptr)),
        )
    }

    /// In a transfer of the array `p` of type `ty` to another task: goes to `done`, keeping it,
    /// where it is the `undefined` box, which is immortal and never written (a copy would be a
    /// real empty array).
    pub(super) fn keep_undefined_array(&mut self, p: Operand, ty: TyId, done: vir::BlockId) {
        if !self.cx.may_be_undefined_array(ty) {
            return;
        }
        let u = self.is_undefined_array(p);
        let go = self.new_block();
        self.branch(u, done, go);
        self.switch_to(go);
    }

    /// Before element `i` (of int type `ity`) of the array at `hdr` (its header) of type `t` is
    /// written past its length: Node's `Cannot set properties of undefined (setting '{i}')`
    /// where it is the `undefined` box (a view's write path, which reaches the bounds check as
    /// a read).
    pub(super) fn undefined_set_at(&mut self, hdr: &Place, t: TyId, i: Operand, ity: Ty) {
        if !self.cx.may_be_undefined_array(t) {
            return;
        }
        let p = self.addr(hdr.clone());
        let u = self.is_undefined_array(p.clone());
        let (stop, go) = (self.new_block(), self.new_block());
        self.branch(u, stop, go);
        self.switch_to(stop);
        let signed = ity.is_signed();
        let shown = match signed {
            true => self.cast_to(i, ity, Ty::I64),
            false => self.cast_to(i, ity, Ty::U64),
        };
        let f = self.cx.func(Work::UndefinedIndex(signed, true));
        let at = self.panic_at();
        self.call(
            vir::Callee::Func(f),
            vec![p, cint(0, Ty::U64), shown, at],
            None,
            false,
        );
        self.terminate(vir::Terminator::Unreachable);
        self.switch_to(go);
    }

    /// Stops with `msg` where the array pointer `p` is the `undefined` box.
    pub(super) fn stop_if_undefined_array(&mut self, p: Operand, msg: &str) {
        let u = self.is_undefined_array(p);
        let (stop, go) = (self.new_block(), self.new_block());
        self.branch(u, stop, go);
        self.switch_to(stop);
        let a = self.panic_text(msg);
        self.panic_call(a);
        self.switch_to(go);
    }

    /// Before array intrinsic `i` on the array at `arr` (its inline header): stops where the
    /// array is the `undefined` box and `i` would read it as an empty array or change it, with
    /// the `TypeError` of a member of `undefined` (named as `note_intrinsic_use` names it).
    pub(super) fn undefined_array_op(&mut self, i: hir::Intrinsic, arr: &Place) {
        use hir::Intrinsic as I;
        let name = match i {
            I::ArrayLen => "length",
            I::ArrayPop => "pop",
            I::ArraySwap
            | I::ArrayRemove
            | I::ArrayTruncate
            | I::ArrayClearPair
            | I::ArrayMove
            | I::ArraySetLen
            | I::ArrayReserve
            | I::ArrayRotateRight
            | I::ArrayRotateLeft
            | I::ArraySwapNested => "length",
            _ => return,
        };
        let msg = format!("TypeError: Cannot read properties of undefined (reading '{name}')");
        // The box is empty: a length that isn't 0 tests nothing more.
        let len = Operand::Copy(proj(arr, Proj::Field(1)));
        let empty = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, len, cint(0, Ty::U64)));
        let (test, go) = (self.new_block(), self.new_block());
        self.branch(empty, test, go);
        self.switch_to(test);
        let p = self.addr(arr.clone());
        self.stop_if_undefined_array(p, &msg);
        self.goto(go);
        self.switch_to(go);
    }

    /// Before array intrinsic `i` on the array of view type `aty` whose box pointer `bxp` holds
    /// (array_view.rs): `undefined_array_op` on its header, read without syncing a view, and
    /// `push` (a view's push has no full path of its own).
    pub(super) fn undefined_view_op(&mut self, i: hir::Intrinsic, bxp: &Place, aty: TyId) {
        if !self.cx.may_be_undefined_array(aty) {
            return;
        }
        if i == hir::Intrinsic::ArrayPush {
            let msg = "TypeError: Cannot read properties of undefined (reading 'push')";
            return self.stop_if_undefined_array(Operand::Copy(bxp.clone()), msg);
        }
        let payload = Ty::Agg(self.cx.array_agg());
        let bx = self.operand_place(Operand::Copy(bxp.clone()), Ty::Ptr);
        self.undefined_array_op(i, &proj(&bx, Proj::Deref(payload)));
    }

    /// `push(x)` on an array that may be the `undefined` box: tested where the array is full,
    /// as the box always is (its capacity is 0), so a push with room tests nothing.
    pub(super) fn push_maybe_undefined(
        &mut self,
        arr: &Place,
        elem: TyId,
        x: &hir::Expr,
    ) -> Operand {
        let v = self.consume(x);
        let a = arr.clone();
        self.push_value_full(arr, elem, v, move |lw, _| {
            let p = lw.addr(a);
            let msg = "TypeError: Cannot read properties of undefined (reading 'push')";
            lw.stop_if_undefined_array(p, msg);
        });
        unit()
    }
}

impl FnLower<'_, '_> {
    /// Before `e` is used as an object where using the `undefined` box would read it as an empty
    /// array (iterated, destructured, a std method called on it): stops with `msg(name)` where
    /// `e`, an array that may be the box, is it. Only where `e` is a path (a variable, a field of
    /// one: `narrowed_path_name`), which reading again changes nothing; elsewhere the use goes
    /// on as on an empty array.
    pub(super) fn check_undefined_path(&mut self, e: &hir::Expr, msg: impl FnOnce(&str) -> String) {
        let t = self.sub(e.ty);
        if !self.cx.may_be_undefined_array(t) {
            return;
        }
        let Some(name) = self.narrowed_path_name(e) else {
            return;
        };
        let p = self.place_expr(e);
        self.stop_if_undefined_array(Operand::Copy(p), &msg(&name));
    }

    /// Before a spread's source `e` is read (`Intrinsic::SpreadLen`): Node's `e is not iterable`
    /// where it is the `undefined` box, or the text sema gives (`text`, a string literal: a call's
    /// source, a spread into a rest parameter, `Array.from`); a temporary without one is
    /// `undefined`.
    pub(super) fn check_undefined_spread(&mut self, e: &hir::Expr, text: Option<&hir::Expr>) {
        let text = match text.map(|c| &c.kind) {
            Some(hir::ExprKind::Lit(hir::Lit::Str(s))) => Some(s.clone()),
            _ => None,
        };
        let synthetic = match &e.kind {
            hir::ExprKind::Local(l, _) => {
                let info = self.info.get(l.0 as usize).and_then(|i| i.vir);
                let name = info.and_then(|v| self.locals.get(v.0 as usize)?.name.clone());
                // Sema names its temporaries `<spread>`, never a name a program can write.
                name.is_none_or(|n| n.starts_with('<'))
            }
            _ => false,
        };
        self.check_undefined_path(e, |name| match (text, synthetic) {
            (Some(t), _) => format!("TypeError: {t}"),
            (None, true) => NOT_ITERABLE.to_string(),
            (None, false) => format!("TypeError: {name} is not iterable"),
        });
    }

    /// Before a call of std method `def` on `args[0]`, an array that may be the `undefined` box:
    /// Node's `TypeError` naming the method (`check_undefined_path`).
    pub(super) fn check_undefined_receiver(&mut self, def: hir::DefId, args: &[hir::Expr]) {
        let hir::Def::Fn(f) = self.cx.hir.def(def) else {
            return;
        };
        let Some(recv) = args.first().filter(|_| f.self_ty.is_some()) else {
            return;
        };
        let name = f.name.rsplit(['.', ':']).next().unwrap_or("").to_string();
        // A setter (`x.a.length = 0`) sets, a getter reads.
        let msg = match (name.strip_prefix("set "), name.strip_prefix("get ")) {
            (Some(p), _) => {
                format!("TypeError: Cannot set properties of undefined (setting '{p}')")
            }
            (_, Some(p)) => {
                format!("TypeError: Cannot read properties of undefined (reading '{p}')")
            }
            _ => format!("TypeError: Cannot read properties of undefined (reading '{name}')"),
        };
        self.check_undefined_path(recv, |_| msg);
        // `xs.concat(ys)` with `ys` the box: Node appends `undefined` as an element, which a typed
        // array can't hold, so it stops, naming what is undefined.
        if name == "concat" {
            for a in &args[1..] {
                self.check_undefined_path(a, |n| format!("TypeError: {n} is undefined"));
            }
        }
    }

    /// The owned array `v` of type `cty` as `any` / `unknown` `ty` (through `impl_index`):
    /// `undefined` where it is the `undefined` box.
    pub(super) fn undefined_array_to_dyn(
        &mut self,
        v: Operand,
        cty: TyId,
        (ty, impl_index): (TyId, u32),
    ) -> Operand {
        let vt = self.cx.ty(ty);
        let out_local = self.temp(vt);
        let out = Place::local(out_local);
        let p = self.place_of(v, cty);
        let after = self.when_slot_empty(&p, cty, |lw| {
            lw.any_nothing_into(hir::Nothing::Undefined, &out)
        });
        let r = self.value_to_dyn(Operand::Copy(p), cty, ty, impl_index);
        // The value made here is the joined one's, which owns it (the `undefined` frees nothing).
        let owned = matches!(&r, Operand::Copy(rp) if self.take_temp(rp));
        self.assign(out.clone(), Rvalue::Use(r));
        self.unset_join(Some(after));
        if owned {
            self.own_temp(out_local, ty);
        }
        Operand::Copy(out)
    }
}

impl<'c, 'h> FnLower<'c, 'h> {
    /// `(arr: ptr, len: u64, index: i64|u64, at: ptr)`: the out-of-bounds stop of an array that
    /// may be the `undefined` box. Where `arr` (its header) is the box: `panic("TypeError: Cannot
    /// read properties of undefined (reading '{index}')")`, or `set` / `setting` for a write,
    /// with the ` at <location>` suffix `*at`; else `build_oob`'s panic. Out of line, so the
    /// in-bounds path of an access is as it is without the box.
    pub(super) fn build_undefined_index(cx: &'c mut Cx<'h>, signed: bool, set: bool) -> Function {
        let mut lw = FnLower::bare(cx, vec![]);
        let ity = if signed { Ty::I64 } else { Ty::U64 };
        let arr = lw.new_local(Ty::Ptr, Some("arr".into()));
        let len = lw.new_local(Ty::U64, Some("len".into()));
        let idx = lw.new_local(ity, Some("index".into()));
        let at = lw.new_local(Ty::Ptr, Some("at".into()));
        lw.push_scope(ScopeKind::Block);
        let u = lw.is_undefined_array(Operand::Copy(Place::local(arr)));
        let (stop, oob) = (lw.new_block(), lw.new_block());
        lw.branch(u, stop, oob);
        lw.switch_to(oob);
        let f = lw.cx.func(Work::Oob(signed));
        let args = [len, idx, at]
            .map(|l| Operand::Copy(Place::local(l)))
            .to_vec();
        lw.call(vir::Callee::Func(f), args, None, false);
        lw.terminate(vir::Terminator::Unreachable);
        lw.switch_to(stop);
        let str_ty = lw.cx.str_ty();
        let str_vt = Ty::Agg(STR_AGG);
        let head = match set {
            true => "TypeError: Cannot set properties of undefined (setting '",
            false => "TypeError: Cannot read properties of undefined (reading '",
        };
        let n = Operand::Copy(Place::local(idx));
        let s = lw.temp(str_vt);
        let call = match signed {
            true => hooks::int_text(&mut lw, Construct::IndexCheck, ty::I64::arg(n)),
            false => hooks::uint_text(&mut lw, Construct::IndexCheck, ty::U64::arg(n)),
        };
        call.emit_to(&mut lw, Place::local(s));
        let parts = vec![
            lw.str_lit(head),
            Operand::Copy(Place::local(s)),
            lw.str_lit("')"),
            Operand::Copy(proj(&Place::local(at), Proj::Deref(str_vt))),
        ];
        let mut acc = parts[0].clone();
        for p in parts.into_iter().skip(1) {
            let a = lw.operand_addr(acc, str_vt);
            let b = lw.operand_addr(p, str_vt);
            acc = lw.concat(a, b, str_ty);
        }
        let msg = lw.operand_addr(acc, str_vt);
        lw.panic_call(msg);
        lw.scopes.clear();
        let sym = match (signed, set) {
            (true, false) => "_Gundefined_index_i64",
            (false, false) => "_Gundefined_index_u64",
            (true, true) => "_Gundefined_set_i64",
            (false, true) => "_Gundefined_set_u64",
        };
        lw.finish(sym.into(), vec![Ty::Ptr, Ty::U64, ity, Ty::Ptr], Ty::Unit)
    }
}
