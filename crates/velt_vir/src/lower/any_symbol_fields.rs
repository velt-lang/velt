//! `Intrinsic::AnySymbolField`: whether the object an `any` holds may have a field a symbol constant
//! names, asked by `{ ...o }` for each such constant (velt_sema `spread_symbols.rs`). The names asked
//! for are noted from pass to pass (with the call keys, as `NoteStdUse`'s), and each has a bit in the
//! tag word of every `any` table ([`Cx::any_tag_extra`]): set where the type has a field of that name.
//! So the question is a load and a test, for one constant or for all of them, and the methods and
//! accessors of a class, which its prototype has in JavaScript, are no answer. The objects of a type
//! that keeps the keys its type lacks (extra_keys.rs) may have any: every bit is set.

use velt_sema::hir::{self, Lit, TyId, TyKind};

use super::{cint, ice, Cx, FnLower};
use crate::vir::{BinOp, Const, Operand, Rvalue, Ty};

/// The bits before the first name's: the `typeof` tag, array, Buffer and tuple bits (any.rs). A tuple
/// has its length after them (any_length.rs), so it may seem to have such a field: `{ ...o }` then asks
/// it for one, and is told that it has none.
const FIRST: usize = super::any::TAG_TUPLE_LEN as usize;
const _: () = assert!(super::any::TAG_TUPLE_BIT < 1 << FIRST);

/// Before a name among the noted uses ([`FnLower::any_symbol_field`]).
pub(super) const ASKED: char = '\u{2}';

impl Cx<'_> {
    /// The bit of `name`, by its place among the names the pass before asked for; the names
    /// past the last bit share it. `None` for a name first asked for in this pass.
    pub(super) fn symbol_bit(&self, name: &str) -> Option<u64> {
        super::record::answer("symbol_bit", name, |o| {
            let keys = self.boxing.any_call_keys.all(o);
            let asked = keys.filter_map(|k| k.strip_prefix('\u{1}')?.strip_prefix(ASKED));
            let at = asked.into_iter().position(|k| k == name)?;
            Some(1u64 << (FIRST + at).min(63))
        })
    }

    /// The bits of the names of the fields of `ty` in its table's tag word (module docs).
    pub(super) fn symbol_field_bits(&mut self, ty: TyId) -> u64 {
        let all = !0 << FIRST;
        let TyKind::Adt(d, _) = self.kind(ty) else {
            return 0;
        };
        if self.extras_slot(ty).is_some() {
            return all;
        }
        let hir = self.hir;
        let hir::Def::Adt(a) = hir.def(d) else {
            return 0;
        };
        let named = a.fields.iter().filter(|f| f.name.starts_with('\u{FFFF}'));
        named
            .filter_map(|f| self.symbol_bit(&f.name))
            .fold(0, |bits, b| bits | b)
    }
}

impl FnLower<'_, '_> {
    /// `AnySymbolField(a, name)` (module docs), `name` a literal: `""` for any name.
    pub(super) fn any_symbol_field(&mut self, a: &hir::Expr, name: &hir::Expr) -> Operand {
        let hir::ExprKind::Lit(Lit::Str(name)) = &name.kind else {
            ice("a symbol field asked for by a name that is no literal");
        };
        let t = self.sub(a.ty);
        let v = self.expr(a);
        if self.dead() {
            return Operand::Const(Const::Bool(false), Ty::Bool);
        }
        let (_, desc) = self.any_parts(v, t);
        let bits = match name.as_str() {
            "" => !0 << FIRST,
            name => {
                self.cx.note_std_use(&format!("{ASKED}{name}"));
                match self.cx.symbol_bit(name) {
                    Some(b) => b,
                    // Lowered again with the name's bit.
                    None => return Operand::Const(Const::Bool(true), Ty::Bool),
                }
            }
        };
        let word = self.any_tag_word(desc);
        let set = Rvalue::Binary(BinOp::BitAnd, word, cint(bits as i128, Ty::U64));
        let set = self.rvalue_temp(Ty::U64, set);
        self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Ne, set, cint(0, Ty::U64)))
    }
}
