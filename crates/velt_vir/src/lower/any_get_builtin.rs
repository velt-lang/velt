//! `x.k` through `any` on an array, a string, a number, a boolean or a promise
//! (`Intrinsic::AnyGet`, any_glue.rs): a key that names none of the value's properties is
//! `undefined`, as in Node (`[1, 2].type`, `"s".kind`, `p.foo`). A promise's
//! `[Symbol.toStringTag]` is `"Promise"`; its `then`, `catch` and `finally` are read through
//! sema (`any_promise_members.rs`). An array's element is read by its canonical index key
//! (`a["0"]`, `a["12"]`; `undefined` past the end and for another key of digits, `"01"` or
//! `"1.0"`, as Node: [`FnLower::array_index_key`]). A member of the prototype (a method,
//! `[Symbol.iterator]`), one of `Object.prototype`'s and a string's index stay `ST_UNSUPPORTED`: a
//! method read through `any` comes later (#924). The tables are Node's
//! `Reflect.ownKeys(String.prototype)` and so on, without `length` and `Object.prototype`'s
//! names (`scripts/any-has-tables.mjs` checks them).

use velt_sema::hir::{Nothing, TyId, TyKind};

use super::any_has_builtin::PROMISE_PROTO;
use super::any_member::{ST_OK, ST_UNSUPPORTED};
use super::operand::proj;
use super::{cint, FnLower};
use crate::vir::{self, BinOp, Operand, Place, Proj, Rvalue, Ty, STR_AGG};
use velt_sema::js_protos::{ARRAY_PROTO, NUMBER_PROTO, OBJECT_PROTO, STRING_PROTO};

/// The key text of `[Symbol.toStringTag]`.
const TO_STRING_TAG: &str = "[Symbol.toStringTag]";

/// The names of an array, string, number, boolean or promise of type `ty` that a read through
/// `any` does not reach yet (a promise's tag is read: module docs), and whether its element
/// indexes are among them; `None` for other types.
fn builtin_names(kind: &TyKind) -> Option<(&'static [&'static str], bool)> {
    Some(match kind {
        TyKind::Array(_) => (ARRAY_PROTO, true),
        TyKind::Str => (STRING_PROTO, true),
        TyKind::Int(_) | TyKind::Float(_) => (NUMBER_PROTO, false),
        // `Boolean.prototype` has only `Object.prototype`'s names.
        TyKind::Bool => (&[], false),
        TyKind::Promise(..) => (PROMISE_PROTO, false),
        _ => return None,
    })
}

/// The largest array index, 2^32 - 2: a canonical key above it is no element of an array.
pub(in crate::lower) const ARRAY_INDEX_MAX: u64 = 4_294_967_294;

/// The largest integer index of a typed array, 2^53 - 1 (JavaScript's `CanonicalNumericIndexString`
/// up to the safe integers): std's typed arrays can hold more than 2^32 elements.
pub(in crate::lower) const TYPED_INDEX_MAX: u64 = 9_007_199_254_740_991;

impl FnLower<'_, '_> {
    /// For a `ty` that [`builtin_names`] knows: `ST_UNSUPPORTED` for the keys it lists (and
    /// `Object.prototype`'s, and an element index), else `undefined` into `out`. `false`, with
    /// nothing emitted, for another type.
    pub(super) fn builtin_get_rest(&mut self, key: vir::Local, out: &Place, ty: TyId) -> bool {
        let Some((names, indexed)) = builtin_names(&self.cx.kind(ty)) else {
            return false;
        };
        // An array's digit keys are read by `array_index_key`, before.
        if indexed && !matches!(self.cx.kind(ty), TyKind::Array(_)) {
            self.digit_key_unsupported(key);
        }
        if matches!(self.cx.kind(ty), TyKind::Promise(..)) {
            let next = self.on_key(key, TO_STRING_TAG);
            let s = self.str_lit("Promise");
            let str_ = self.cx.str_ty();
            self.any_box_into(s, str_, out);
            self.ret_status(ST_OK);
            self.switch_to(next);
        }
        for name in names.iter().chain(OBJECT_PROTO.iter()) {
            if *name == TO_STRING_TAG {
                continue;
            }
            let next = self.on_key(key, name);
            self.ret_status(ST_UNSUPPORTED);
            self.switch_to(next);
        }
        self.any_nothing_into(Nothing::Undefined, out);
        self.ret_status(ST_OK);
        true
    }

    /// `a[key]` of the array `data` (of type `ty`) with a key that starts with a digit: the element
    /// for a canonical array index (decimal digits without a leading `0`, below 2^32 - 1), as in
    /// JavaScript, `undefined` past the end and for any other key of that kind (no member name
    /// starts with a digit); continues in the block for another key.
    pub(super) fn array_index_key(
        &mut self,
        data: vir::Local,
        key: vir::Local,
        out: &Place,
        ty: TyId,
    ) {
        let TyKind::Array(elem) = self.cx.kind(ty) else {
            return;
        };
        self.index_key(key, out, ARRAY_INDEX_MAX, |lw, idx, undef| {
            let vp = lw.any_value_place(data, ty);
            let arr = lw.content(&vp, ty);
            let len = Operand::Copy(proj(&arr, Proj::Field(1)));
            let inside = lw.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Lt, idx.clone(), len));
            let read = lw.new_block();
            lw.branch(inside, read, undef);
            lw.switch_to(read);
            if lw.cx.any_boxable(elem) {
                let ep = lw.elem_place(&arr, idx, elem);
                let x = lw.share_value(Operand::Copy(ep), elem);
                lw.any_box_into(x, elem, out);
                lw.ret_status(ST_OK);
            } else if lw.union_like(elem) {
                // A union element (`[1, "two"]` as `any`): the member it holds.
                let ep = lw.elem_place(&arr, idx, elem);
                let x = lw.share_value(Operand::Copy(ep), elem);
                let any = lw.cx.any_ty();
                lw.any_into(x, elem, any, out);
                lw.ret_status(ST_OK);
            } else {
                lw.ret_status(ST_UNSUPPORTED);
            }
        });
    }

    /// `x[key]` with a key that starts with a digit: for a canonical index (decimal digits without
    /// a leading `0`, at most `max`: [`ARRAY_INDEX_MAX`] for an array, [`TYPED_INDEX_MAX`] for a
    /// typed array) `read(idx, undef)` reads it, ending its block or going to `undef`
    /// (`undefined`, as for any other key of that kind: no member name starts with a digit);
    /// continues in the block for another key.
    pub(in crate::lower) fn index_key(
        &mut self,
        key: vir::Local,
        out: &Place,
        max: u64,
        read: impl FnOnce(&mut Self, Operand, vir::BlockId),
    ) {
        self.on_index_key(key, max, read, |lw| {
            lw.any_nothing_into(Nothing::Undefined, out);
            lw.ret_status(ST_OK);
        });
    }

    /// [`index_key`](Self::index_key) with `no_index` for what a key that starts with a digit
    /// and is no canonical index does (ending its block), where `at`, given the index, may go too.
    pub(in crate::lower) fn on_index_key(
        &mut self,
        key: vir::Local,
        max: u64,
        at: impl FnOnce(&mut Self, Operand, vir::BlockId),
        no_index: impl FnOnce(&mut Self),
    ) {
        let max_digits = max.to_string().len() as i128;
        let k = Operand::Copy(Place::local(key));
        let c = self.str_lead_bytes(&k, 1);
        let off = Rvalue::Binary(BinOp::Sub, c.clone(), cint(b'0' as i128, Ty::I64));
        let off = self.rvalue_temp(Ty::I64, off);
        let off = self.rvalue_temp(Ty::U64, Rvalue::Cast(off, Ty::U64));
        let digit = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Lt, off, cint(10, Ty::U64)));
        let (digits, other) = (self.new_block(), self.new_block());
        self.branch(digit, digits, other);
        self.switch_to(digits);
        let none = self.new_block();
        let p = proj(&Place::local(key), Proj::Deref(Ty::Agg(STR_AGG)));
        let n = self.str_bytes(&p);
        let text = self.str_data(&p);
        // At most `max`'s digits, and no leading `0` but in "0" itself.
        let long = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Gt, n.clone(), cint(max_digits, Ty::U64)),
        );
        let fits = self.new_block();
        self.branch(long, none, fits);
        self.switch_to(fits);
        let zero = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Eq, c, cint(b'0' as i128, Ty::I64)),
        );
        let more = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Gt, n.clone(), cint(1, Ty::U64)),
        );
        let lead = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::BitAnd, zero, more));
        let scan = self.new_block();
        self.branch(lead, none, scan);
        self.switch_to(scan);
        let (i, v) = (self.temp(Ty::U64), self.temp(Ty::U64));
        self.assign(Place::local(i), Rvalue::Use(cint(0, Ty::U64)));
        self.assign(Place::local(v), Rvalue::Use(cint(0, Ty::U64)));
        let (head, body, done) = (self.new_block(), self.new_block(), self.new_block());
        self.goto(head);
        self.switch_to(head);
        let iv = Operand::Copy(Place::local(i));
        let left = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Lt, iv.clone(), n));
        self.branch(left, body, done);
        self.switch_to(body);
        let b = self.text_byte_at(text, iv.clone());
        let b = self.rvalue_temp(Ty::U64, Rvalue::Cast(b, Ty::U64));
        let d = self.rvalue_temp(
            Ty::U64,
            Rvalue::Binary(BinOp::Sub, b, cint(b'0' as i128, Ty::U64)),
        );
        let bad = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Ge, d.clone(), cint(10, Ty::U64)),
        );
        let add = self.new_block();
        self.branch(bad, none, add);
        self.switch_to(add);
        let vv = Operand::Copy(Place::local(v));
        let ten = self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::Mul, vv, cint(10, Ty::U64)));
        self.assign(Place::local(v), Rvalue::Binary(BinOp::Add, ten, d));
        self.assign(
            Place::local(i),
            Rvalue::Binary(BinOp::Add, iv, cint(1, Ty::U64)),
        );
        self.goto(head);
        self.switch_to(done);
        let idx = Operand::Copy(Place::local(v));
        let big = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Gt, idx.clone(), cint(max as i128, Ty::U64)),
        );
        let small = self.new_block();
        self.branch(big, none, small);
        self.switch_to(small);
        at(self, idx, none);
        self.switch_to(none);
        no_index(self);
        self.switch_to(other);
    }

    /// `ST_UNSUPPORTED` for a key that starts with a digit (an element index, or no property:
    /// no member name starts with one); continues in the block for another key.
    fn digit_key_unsupported(&mut self, key: vir::Local) {
        let c = self.str_lead_bytes(&Operand::Copy(Place::local(key)), 1);
        let off = Rvalue::Binary(BinOp::Sub, c, cint(b'0' as i128, Ty::I64));
        let off = self.rvalue_temp(Ty::I64, off);
        let off = self.rvalue_temp(Ty::U64, Rvalue::Cast(off, Ty::U64));
        let digit = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Lt, off, cint(10, Ty::U64)));
        let (yes, no) = (self.new_block(), self.new_block());
        self.branch(digit, yes, no);
        self.switch_to(yes);
        self.ret_status(ST_UNSUPPORTED);
        self.switch_to(no);
    }
}
