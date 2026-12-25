//! `__proto__` as a key of a value held as `any` (#6516). A record may have it as an own key, which
//! is one like any other (any_record.rs). Of an object without that key it names the prototype,
//! which is no value here yet: a write that would not change it does nothing, as in JavaScript, and
//! what isn't supported is an error a `catch` may take, since such a key comes from outside.

use super::any::{TAG_FUNCTION, TAG_NULL, TAG_OBJECT};
use super::any_member::{ST_OK, ST_UNSUPPORTED};
use super::FnLower;
use crate::vir::{self, Operand, Terminator, Ty, STR_AGG};

impl FnLower<'_, '_> {
    /// `o.__proto__ = v` where `o` has no such key: only an object or `null` sets the prototype, which
    /// comes later; the write of any other value does nothing, as in JavaScript (#6516). Continues
    /// in the block for another key.
    pub(super) fn any_set_proto(&mut self, key: vir::Local, v: vir::Local) {
        let next = self.on_key(key, "__proto__");
        let any = self.cx.any_ty();
        let held = Operand::Copy(self.any_out(v));
        let (_, desc) = self.any_parts(held, any);
        let tag = self.any_tag_of(desc);
        let (sets, nothing) = (self.new_block(), self.new_block());
        self.terminate(Terminator::Switch {
            value: tag,
            cases: [TAG_NULL, TAG_FUNCTION, TAG_OBJECT]
                .map(|t| (t as i128, sets))
                .to_vec(),
            default: nothing,
        });
        self.switch_to(sets);
        self.any_set_refuse(v, ST_UNSUPPORTED);
        self.switch_to(nothing);
        self.any_set_refuse(v, ST_OK);
        self.switch_to(next);
    }

    /// What isn't supported of the member `key` is a `TypeError` for the `catch` of this function that
    /// takes one when the key is `__proto__`: it comes from outside (`o[k]` for the keys of a parsed
    /// text), and no program should end for it (#6516). Continues in the block for another key.
    pub(super) fn throw_proto_key(&mut self, before: &str, key: &Operand, after: &str) {
        if self.type_error_routed().is_none() {
            return;
        }
        let proto = self.str_lit("__proto__");
        let proto = self.operand_addr(proto, Ty::Agg(STR_AGG));
        let is = self.str_eq(key.clone(), proto);
        let (yes, no) = (self.new_block(), self.new_block());
        self.branch(is, yes, no);
        self.switch_to(yes);
        let head = before.trim_start_matches("TypeError: ");
        if !self.throw_type_error_key(head, (key, None), after) {
            self.goto(no);
        }
        self.switch_to(no);
    }
}
