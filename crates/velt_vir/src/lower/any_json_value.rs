//! A `JsonValue` as an `any` (#6589). In JavaScript what `JSON.parse` gives is the value itself, so
//! a `JsonValue` that holds a `null`, a boolean, a number or a string becomes that primitive when it
//! is converted to `any`: `typeof`, `== null`, `===`, truthiness and arithmetic are then those of the
//! primitive. An array or object stays the `JsonValue` (its own box). Converted back, the primitive
//! gives a `JsonValue` that holds it.

use velt_common::std_key;
use velt_sema::hir::{FloatTy, Nothing, TyId, TyKind};

use super::any::{TAG_BOOLEAN, TAG_NULL, TAG_NUMBER, TAG_STRING};
use super::operand::proj;
use super::{cint, FnLower};
use crate::vir::{BinOp, BlockId, Const, Operand, Place, Proj, Rvalue, Terminator, Ty, STR_AGG};

/// The kinds of a `JsonValue` that are primitives (`TREE_*`, std/encoding/json/tree.velt); the
/// others are arrays and objects.
const NULL: i128 = 1;
const BOOL: i128 = 2;
const NUMBER: i128 = 3;
const STRING: i128 = 4;

impl FnLower<'_, '_> {
    /// The owned `JsonValue` `v` (of type `t`) boxed into the uninitialized `any` at `out`: the
    /// primitive it holds, or itself.
    pub(super) fn any_json_value_into(&mut self, v: Operand, t: TyId, out: &Place) {
        let vt = self.cx.ty(t);
        let p = Place::local(self.copy_to_temp(v, vt));
        let held = Operand::Copy(p.clone());
        let kind = self.json_value_call(std_key!(json_kind), vec![held.clone()]);
        let [null, boolean, number, string, other, done] = [(); 6].map(|_| self.new_block());
        self.terminate(Terminator::Switch {
            value: kind,
            cases: vec![
                (NULL, null),
                (BOOL, boolean),
                (NUMBER, number),
                (STRING, string),
            ],
            default: other,
        });
        self.switch_to(null);
        self.drop_glue(p.clone(), t);
        self.any_nothing_into(Nothing::Null, out);
        self.goto(done);
        for (block, is_bool) in [(boolean, true), (number, false)] {
            self.switch_to(block);
            let n = self.json_value_call(std_key!(json_number), vec![held.clone()]);
            self.drop_glue(p.clone(), t);
            let (n, k) = match is_bool {
                true => (self.nonzero(n), TyKind::Bool),
                false => (n, TyKind::Float(FloatTy::F64)),
            };
            let k = self.cx.intern(k);
            self.any_box_into(n, k, out);
            self.goto(done);
        }
        self.switch_to(string);
        let s = self.json_value_call(std_key!(json_text), vec![held.clone()]);
        self.drop_glue(p, t);
        let str_ = self.cx.str_ty();
        self.any_box_into(s, str_, out);
        self.goto(done);
        self.switch_to(other);
        self.any_box_raw(held, t, out);
        self.goto(done);
        self.switch_to(done);
    }

    fn nonzero(&mut self, n: Operand) -> Operand {
        let zero = Operand::Const(Const::Float(0.0), Ty::F64);
        self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Ne, n, zero))
    }

    /// In the slow path of converting the owned `any` at `p` (of type `from`) to `ty`: where `ty`
    /// is `JsonValue` and the `any` holds a `null`, boolean, number or string, one of it.
    pub(super) fn any_to_json_value(
        &mut self,
        p: &Place,
        from: TyId,
        ty: TyId,
        out: &Place,
        done: BlockId,
    ) {
        if !self.cx.is_json_value(ty) {
            return;
        }
        let desc = Operand::Copy(proj(p, Proj::Field(1)));
        let tag = self.any_tag_of(desc);
        let next = self.new_block();
        let kinds = [
            (TAG_NULL, NULL),
            (TAG_BOOLEAN, BOOL),
            (TAG_NUMBER, NUMBER),
            (TAG_STRING, STRING),
        ];
        let blocks = kinds.map(|_| self.new_block());
        self.terminate(Terminator::Switch {
            value: tag,
            cases: (kinds.iter().zip(blocks))
                .map(|((tag, _), b)| (*tag as i128, b))
                .collect(),
            default: next,
        });
        for ((_, kind), block) in kinds.into_iter().zip(blocks) {
            self.switch_to(block);
            let num = match kind {
                BOOL | NUMBER => self.any_key_number(p),
                _ => Operand::Const(Const::Float(0.0), Ty::F64),
            };
            let text = match kind {
                STRING => Operand::Copy(proj(p, Proj::Field(0))),
                _ => {
                    let empty = self.str_lit("");
                    self.operand_addr(empty, Ty::Agg(STR_AGG))
                }
            };
            let args = vec![cint(kind, Ty::U32), num, text];
            let v = self.json_value_call(std_key!(json_of_primitive), args);
            self.drop_glue(p.clone(), from);
            self.assign(out.clone(), Rvalue::Use(v));
            self.goto(done);
        }
        self.switch_to(next);
    }

    /// Is the `JsonValue` at `p` truthy: not `null`, `false`, `0`, `NaN` or `""`?
    pub(super) fn json_value_truthy(&mut self, p: &Place) -> Operand {
        let held = Operand::Copy(p.clone());
        let kind = self.json_value_call(std_key!(json_kind), vec![held.clone()]);
        let out = Place::local(self.temp(Ty::Bool));
        let yes = |b| Rvalue::Use(Operand::Const(Const::Bool(b), Ty::Bool));
        let [null, number, string, other, done] = [(); 5].map(|_| self.new_block());
        self.terminate(Terminator::Switch {
            value: kind,
            cases: vec![
                (NULL, null),
                (BOOL, number),
                (NUMBER, number),
                (STRING, string),
            ],
            default: other,
        });
        for (block, truthy) in [(null, false), (other, true)] {
            self.switch_to(block);
            self.assign(out.clone(), yes(truthy));
            self.goto(done);
        }
        self.switch_to(number);
        let n = self.json_value_call(std_key!(json_number), vec![held.clone()]);
        // A `NaN`, which no JSON text gives but an `any` may, is not itself.
        let itself = Rvalue::Binary(BinOp::Eq, n.clone(), n.clone());
        let itself = self.rvalue_temp(Ty::Bool, itself);
        let n = self.nonzero(n);
        let n = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::BitAnd, n, itself));
        self.assign(out.clone(), Rvalue::Use(n));
        self.goto(done);
        self.switch_to(string);
        let s = self.json_value_call(std_key!(json_text), vec![held]);
        let str_ = self.cx.str_ty();
        let s = self.place_of(s, str_);
        let len = self.str_len(Operand::Copy(s.clone()));
        let filled = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Ne, len, cint(0, Ty::U64)));
        self.assign(out.clone(), Rvalue::Use(filled));
        self.drop_glue(s, str_);
        self.goto(done);
        self.switch_to(done);
        Operand::Copy(out)
    }
}
