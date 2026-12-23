//! The `TypeError` of a member of an `any` that holds `null` or `undefined`: thrown to a `catch` of
//! the same function that takes one (any_not_fn.rs), or else the end of the process.

use velt_sema::hir::TyKind;

use super::any::{TAG_NULL, TAG_UNDEFINED};
use super::operand::proj;
use super::{cint, FnLower, ScopeKind};
use crate::vir::{BinOp, Operand, Place, Proj, Rvalue, Terminator, Ty, STR_AGG};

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

    /// `any_nullish_check`; `setting`: for a write (`Cannot set properties of undefined
    /// (setting 'k')`), the address of the `any` it would have stored. A `catch` of this function
    /// that takes a `TypeError` gets it (any_not_fn.rs); anywhere else it stops the process.
    pub(super) fn any_nullish_check_as(
        &mut self,
        desc: &Operand,
        key: NullKey<'_>,
        setting: Option<&Operand>,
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
            let (verb, ing) = match setting {
                Some(_) => ("set", "setting"),
                None => ("read", "reading"),
            };
            let before = format!("Cannot {verb} properties of {word} ({ing} '");
            // What is made here and the value not stored are dropped on the error's way out.
            self.push_scope(ScopeKind::Block);
            let thrown = self.throws_type_error_text();
            if let (true, Some(v)) = (thrown, setting) {
                let any = self.cx.any_ty();
                let avt = self.cx.ty(any);
                let vp = proj(&self.operand_place(v.clone(), Ty::Ptr), Proj::Deref(avt));
                self.drop_glue(vp, any);
            }
            let k = match key {
                NullKey::Str(k) => k.clone(),
                NullKey::Num(i) => {
                    let ks = self.temp(Ty::Agg(STR_AGG));
                    let ka = self.addr(Place::local(ks));
                    self.float_text_into(i.clone(), Place::local(ks));
                    if thrown {
                        let str_ty = self.cx.intern(TyKind::Str);
                        self.own_place(Place::local(ks), str_ty);
                    }
                    ka
                }
            };
            if !self.throw_type_error_key(&before, &k, "')") {
                self.panic_with_key(&format!("TypeError: {before}"), &k, "')");
                self.terminate(Terminator::Unreachable);
            }
            self.pop_scope();
        }
        self.switch_to(ok);
    }

    /// Stop with `before` + the string at address `key` + `after`.
    pub(super) fn panic_with_key(&mut self, before: &str, key: &Operand, after: &str) {
        // The process ends: the text is never freed.
        let (_, allp, _) = self.key_message(before, key, after);
        self.panic_call(allp);
    }
}
