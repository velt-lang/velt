//! A member read, write or call of a `null` or `undefined` held as `any`: Node's `TypeError`.

use super::any::{TAG_NULL, TAG_UNDEFINED};
use super::{cint, FnLower};
use crate::vir::{BinOp, Operand, Place, Rvalue, Terminator, Ty, STR_AGG};

/// The key a `TypeError` for a `null` / `undefined` receiver names.
#[derive(Clone, Copy)]
pub(super) enum NullKey<'a> {
    /// The address of the key string.
    Str(&'a Operand),
    /// A number key (an `f64`).
    Num(&'a Operand),
}

impl FnLower<'_, '_> {
    /// `TypeError: Cannot read properties of undefined (reading 'k')` (Node's text) when the
    /// descriptor `desc` holds `null` / `undefined`; `key` is the key string's address, or a
    /// number key (formatted only on that path).
    pub(super) fn any_nullish_check(&mut self, desc: &Operand, key: NullKey<'_>) {
        self.any_nullish_check_as(desc, key, None);
    }

    /// `any_nullish_check`; `setting`: for a write of the `any` there (`Cannot set properties of
    /// undefined (setting 'k')`). Thrown to the `catch` of this function that takes it (any_not_fn.rs), else
    /// the process stops.
    pub(super) fn any_nullish_check_as(
        &mut self,
        desc: &Operand,
        key: NullKey<'_>,
        setting: Option<&Place>,
    ) {
        let tag = self.any_tag_of(desc.clone());
        let one = cint(TAG_NULL as i128, Ty::U64);
        let nil = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Le, tag.clone(), one));
        let (bad, ok) = (self.new_block(), self.new_block());
        self.branch(nil, bad, ok);
        self.switch_to(bad);
        let undef = cint(TAG_UNDEFINED as i128, Ty::U64);
        let is_undef = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, tag, undef));
        let (u, n) = (self.new_block(), self.new_block());
        self.branch(is_undef, u, n);
        for (b, word) in [(u, "undefined"), (n, "null")] {
            self.switch_to(b);
            let (verb, ing) = if setting.is_some() {
                ("set", "setting")
            } else {
                ("read", "reading")
            };
            let head = format!("Cannot {verb} properties of {word} ({ing} '");
            let (k, made) = match key {
                NullKey::Str(k) => (k.clone(), None),
                NullKey::Num(i) => {
                    let ks = self.temp(Ty::Agg(STR_AGG));
                    let ka = self.addr(Place::local(ks));
                    self.float_text_into(i.clone(), Place::local(ks));
                    (ka, Some(ks))
                }
            };
            let thrown = self.refusing_an_any(|lw| lw.throws_type_error_text());
            if let (Some(v), true) = (setting, thrown) {
                let any = self.cx.any_ty();
                self.drop_glue(v.clone(), any);
            }
            if !self.refusing_an_any(|lw| lw.throw_type_error_key(&head, (&k, made), "')")) {
                self.panic_with_key(&format!("TypeError: {head}"), &k, "')");
                self.terminate(Terminator::Unreachable);
            }
        }
        self.switch_to(ok);
    }
}
