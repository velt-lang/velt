//! Arrays and tuples as `console.log` prints them, like Node: `[ 1, 2, 3 ]` (empty: `[]`),
//! `[Array]` past the depth limit, and only the first [`MAX_ARRAY_LENGTH`] elements followed by
//! `... n more items` (Node's `maxArrayLength`), so printing a huge array formats only what is
//! shown. At `%o`'s depth (`format::HIDDEN`) the hidden `[length]: n` follows the elements, as
//! Node's `showHidden` shows it (`[ 1, [length]: 1 ]`, `[ [length]: 0 ]`).

use velt_sema::hir::{IntTy, TyId, TyKind};

use super::format::HIDDEN;
use crate::lower::hook_calls::{self as hooks, ty, Construct, HookTy};

use crate::lower::operand::proj;
use crate::lower::{cint, FnLower};
use crate::vir::{BinOp, Operand, Place, Proj, Rvalue, Ty, STR_AGG};

/// Node's default `maxArrayLength` (std's `inspectArray` stops at it too): an array, `Map` or
/// `Set` shows this many entries.
pub(super) const MAX_ARRAY_LENGTH: i128 = 100;

/// Node's `, ... n more items` after the shown entries, for a count known at compile time.
fn more_items(remaining: usize) -> String {
    let s = if remaining == 1 { "" } else { "s" };
    format!(", ... {remaining} more item{s}")
}

impl FnLower<'_, '_> {
    /// The array at `place` (of type `ty`, elements `e`): `[Circular *N]` where it is being printed
    /// already.
    pub(super) fn format_array_once(
        &mut self,
        buf: &Operand,
        place: &Place,
        ty: TyId,
        e: TyId,
        depth: &Operand,
    ) {
        let print = |lw: &mut Self| {
            let a = lw.value_arg(place, ty);
            let args = (ty::Str::arg(buf.clone()), ty::Array::<ty::Gen>::arg(a));
            match hooks::inspect_array(lw, [e], args.0, args.1, ty::U32::arg(depth.clone())) {
                Some(call) => _ = call.emit(lw),
                None => {
                    let arr = lw.content(place, ty);
                    lw.format_array(buf, &arr, e, depth)
                }
            }
        };
        let Some(p) = self.cycle_identity(place, ty) else {
            return print(self);
        };
        let cut = self.str_lit("[Array]");
        let cut = self.operand_addr(cut, Ty::Agg(STR_AGG));
        let id = self.rvalue_temp(Ty::U64, Rvalue::Cast(p, Ty::U64));
        let (b, c) = (ty::Str::arg(buf.clone()), ty::Str::arg(cut));
        let open = hooks::open_object(self, b, c, ty::U64::arg(id), ty::U32::arg(depth.clone()));
        let Some(open) = open else {
            return print(self);
        };
        // An empty array holds nothing, and prints as `[]` past the depth limit too.
        let arr = self.content(place, ty);
        let len = Operand::Copy(proj(&arr, Proj::Field(1)));
        let empty = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, len, cint(0, Ty::U64)));
        let (empty_bb, full_bb) = (self.new_block(), self.new_block());
        let (open_bb, done) = (self.new_block(), self.new_block());
        self.branch(empty, empty_bb, full_bb);
        self.switch_to(empty_bb);
        print(self);
        self.goto(done);
        self.switch_to(full_bb);
        let open = open.emit(self).op();
        self.branch(open, open_bb, done);
        self.switch_to(open_bb);
        print(self);
        self.inspect_leave(buf);
        self.goto(done);
        self.switch_to(done);
    }

    /// The array whose content (data pointer, length) is at `arr`, of elements of type `e`, at
    /// node's depth `depth`.
    pub(super) fn format_array(&mut self, buf: &Operand, arr: &Place, e: TyId, depth: &Operand) {
        let len = self.rvalue_temp(
            Ty::U64,
            Rvalue::Use(Operand::Copy(proj(arr, Proj::Field(1)))),
        );
        let empty = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Eq, len.clone(), cint(0, Ty::U64)),
        );
        let (empty_bb, full_bb, done) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(empty, empty_bb, full_bb);
        self.switch_to(empty_bb);
        // At `%o`'s depth an empty array shows its `[length]`, so it is printed (or cut) too.
        if self.hidden_on() {
            let plain_bb = self.new_block();
            let hidden = self.hidden_depth(depth);
            self.branch(hidden, full_bb, plain_bb);
            self.switch_to(plain_bb);
        }
        self.push_text(buf, "[]");
        self.goto(done);
        self.switch_to(full_bb);
        self.within_depth(buf, depth, "[Array]", None, |lw, child| {
            lw.format_elements(buf, arr, e, len, &child, ("[ ", " ]", true))
        });
        self.goto(done);
        self.switch_to(done);
    }

    /// At `%o`'s depth, a typed array's values, whose content is at `arr` (elements of type `e`,
    /// at depth `child`), and Node's hidden entries after them from `nums`, the places of std's
    /// `TypedInspect`'s `bytesPerElement`, `byteOffset` and `bufferLength`:
    /// `[ 1, [BYTES_PER_ELEMENT]: 1, [length]: 1, [byteLength]: 1, [byteOffset]: 0,
    /// [buffer]: ArrayBuffer { [byteLength]: 1 } ]`, without values when it is empty.
    pub(super) fn format_typed_hidden(
        &mut self,
        buf: &Operand,
        arr: &Place,
        e: TyId,
        child: &Operand,
        nums: [Place; 3],
    ) {
        let len = self.rvalue_temp(
            Ty::U64,
            Rvalue::Use(Operand::Copy(proj(arr, Proj::Field(1)))),
        );
        self.format_elements(buf, arr, e, len.clone(), child, ("[ ", "", false));
        let empty = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Eq, len.clone(), cint(0, Ty::U64)),
        );
        let (sep_bb, tail_bb) = (self.new_block(), self.new_block());
        self.branch(empty, tail_bb, sep_bb);
        self.switch_to(sep_bb);
        self.push_text(buf, ", ");
        self.goto(tail_bb);
        self.switch_to(tail_bb);
        let [bytes, offset, buffer] = nums.map(Operand::Copy);
        let byte_len = self.rvalue_temp(
            Ty::U64,
            Rvalue::Binary(BinOp::Mul, len.clone(), bytes.clone()),
        );
        let u64_ = self.cx.intern(TyKind::Int(IntTy::U64));
        let entries = [
            ("[BYTES_PER_ELEMENT]: ", bytes),
            (", [length]: ", len),
            (", [byteLength]: ", byte_len),
            (", [byteOffset]: ", offset),
            (", [buffer]: ArrayBuffer { [byteLength]: ", buffer),
        ];
        for (key, v) in entries {
            self.push_text(buf, key);
            self.push_scalar(buf, v, u64_);
        }
        self.push_text(buf, " } ]");
    }

    /// The elements of the array whose content is at `arr` (of type `e`) between braces, as Node
    /// prints the entries a map's or a set's iterator has left: `{ 1, 2 }`, `{  }` when empty.
    /// `child`: the elements' depth.
    pub(super) fn format_braced(&mut self, buf: &Operand, arr: &Place, e: TyId, child: &Operand) {
        let len = self.rvalue_temp(
            Ty::U64,
            Rvalue::Use(Operand::Copy(proj(arr, Proj::Field(1)))),
        );
        let empty = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Eq, len.clone(), cint(0, Ty::U64)),
        );
        let (empty_bb, full_bb, done) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(empty, empty_bb, full_bb);
        self.switch_to(empty_bb);
        self.push_text(buf, "{  }");
        self.goto(done);
        self.switch_to(full_bb);
        self.format_elements(buf, arr, e, len, child, ("{ ", " }", false));
        self.goto(done);
        self.switch_to(done);
    }

    /// `[ a, b, … ]` (between `open` and `close`) for an array of `len` elements: the first 100,
    /// then node's `... n more items`, then, with `length` and at `%o`'s depth, its `[length]: n`.
    /// Empty, it is printed only for the `[length]`.
    fn format_elements(
        &mut self,
        buf: &Operand,
        arr: &Place,
        e: TyId,
        len: Operand,
        child: &Operand,
        (open, close, length): (&str, &str, bool),
    ) {
        let limit = cint(MAX_ARRAY_LENGTH, Ty::U64);
        let long = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Gt, len.clone(), limit.clone()),
        );
        let len_copy = len.clone();
        let shown = self.temp(Ty::U64);
        self.assign(Place::local(shown), Rvalue::Use(len.clone()));
        let (cap_bb, start_bb) = (self.new_block(), self.new_block());
        self.branch(long.clone(), cap_bb, start_bb);
        self.switch_to(cap_bb);
        self.assign(Place::local(shown), Rvalue::Use(limit.clone()));
        self.goto(start_bb);
        self.switch_to(start_bb);
        self.push_text(buf, open);
        let k = self.temp(Ty::U64);
        self.assign(Place::local(k), Rvalue::Use(cint(0, Ty::U64)));
        self.count_loop(k, Operand::Copy(Place::local(shown)), |lw, k| {
            let first = lw.rvalue_temp(
                Ty::Bool,
                Rvalue::Binary(BinOp::Eq, k.clone(), cint(0, Ty::U64)),
            );
            let (sep_bb, elem_bb) = (lw.new_block(), lw.new_block());
            lw.branch(first, elem_bb, sep_bb);
            lw.switch_to(sep_bb);
            lw.push_text(buf, ", ");
            lw.goto(elem_bb);
            lw.switch_to(elem_bb);
            let p = lw.elem_place(arr, k, e);
            lw.format_nested(buf, &p, e, child);
        });
        let (more_bb, close_bb) = (self.new_block(), self.new_block());
        self.branch(long, more_bb, close_bb);
        self.switch_to(more_bb);
        let remaining = self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::Sub, len, limit));
        self.inspect_more(buf, remaining);
        self.goto(close_bb);
        self.switch_to(close_bb);
        if length {
            self.push_hidden_length(buf, child, len_copy);
        }
        self.push_text(buf, close);
    }

    /// A tuple, which node prints as the array it is.
    pub(super) fn format_tuple(
        &mut self,
        buf: &Operand,
        place: &Place,
        ty: TyId,
        tys: &[TyId],
        depth: &Operand,
    ) {
        if tys.is_empty() && !self.hidden_on() {
            return self.push_text(buf, "[]");
        }
        if tys.is_empty() {
            // At `%o`'s depth: `[ [length]: 0 ]`, cut past its limit as a full one.
            let (plain_bb, hidden_bb, done) =
                (self.new_block(), self.new_block(), self.new_block());
            let hidden = self.hidden_depth(depth);
            self.branch(hidden, hidden_bb, plain_bb);
            self.switch_to(plain_bb);
            self.push_text(buf, "[]");
            self.goto(done);
            self.switch_to(hidden_bb);
            self.within_depth(buf, depth, "[Array]", None, |lw, _| {
                lw.push_text(buf, "[ [length]: 0 ]")
            });
            self.goto(done);
            return self.switch_to(done);
        }
        self.within_depth(buf, depth, "[Array]", None, |lw, child| {
            lw.push_text(buf, "[ ");
            for (i, &t) in tys.iter().take(MAX_ARRAY_LENGTH as usize).enumerate() {
                if i > 0 {
                    lw.push_text(buf, ", ");
                }
                let fp = lw.field_place(place, ty, i as u32);
                lw.format_nested(buf, &fp, t, &child);
            }
            if let Some(remaining) = tys.len().checked_sub(MAX_ARRAY_LENGTH as usize) {
                if remaining > 0 {
                    lw.push_text(buf, &more_items(remaining));
                }
            }
            let len = cint(tys.len() as i128, Ty::U64);
            lw.push_hidden_length(buf, &child, len);
            lw.push_text(buf, " ]");
        });
    }

    /// Is `depth` (a `u32` operand) `%o`'s, marked with [`HIDDEN`]?
    pub(super) fn hidden_depth(&mut self, depth: &Operand) -> Operand {
        let mark = self.rvalue_temp(
            Ty::U32,
            Rvalue::Binary(BinOp::BitAnd, depth.clone(), cint(HIDDEN, Ty::U32)),
        );
        self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Ne, mark, cint(0, Ty::U32)))
    }

    /// At `%o`'s depth `depth`, an array's hidden `[length]: n` entry for its `len` (a `u64`)
    /// elements, after them when it has any.
    fn push_hidden_length(&mut self, buf: &Operand, depth: &Operand, len: Operand) {
        if !self.hidden_on() {
            return;
        }
        let hidden = self.hidden_depth(depth);
        let (hidden_bb, done) = (self.new_block(), self.new_block());
        self.branch(hidden, hidden_bb, done);
        self.switch_to(hidden_bb);
        let (b, n) = (ty::Str::arg(buf.clone()), ty::U64::arg(len));
        _ = hooks::inspect_length(self, Construct::FormatHidden, b, n).emit(self);
        self.goto(done);
        self.switch_to(done);
    }
}
