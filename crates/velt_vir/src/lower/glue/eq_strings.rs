//! Equality and hash of a union with a string enum and another member that is a string (`Kind |
//! "text"`, or `T | string` at `T = Kind`; a written `Kind | string` is `string`). An enum's
//! members are strings in TypeScript, so two such values are equal when their strings are,
//! whichever members hold them, and hash alike (as `eq_numbers.rs` has it for numbers).

use velt_sema::hir::{LitValue, TyId, TyKind};

use crate::lower::FnLower;
use crate::vir::{Const, Operand, Place, Rvalue, Ty, STR_AGG};

/// A member of a union that is a string.
enum Text {
    /// A `string`.
    Str,
    /// A literal type: its value.
    Literal(String),
    /// A string enum: its members' strings.
    Enum(Vec<String>),
}

impl FnLower<'_, '_> {
    /// Does the union `ty` have a string enum and another member that is a string?
    pub(super) fn several_strings(&mut self, ty: TyId) -> bool {
        let TyKind::Adt(d, _) = self.cx.kind(ty) else {
            return false;
        };
        let n = self.cx.enum_def(d).variants.len() as u32;
        let texts: Vec<Text> = (0..n).filter_map(|v| self.text_member(ty, v)).collect();
        texts.len() >= 2 && texts.iter().any(|t| matches!(t, Text::Enum(_)))
    }

    fn text_member(&mut self, ty: TyId, v: u32) -> Option<Text> {
        let [t] = self.cx.variant_tys(ty, v)[..] else {
            return None;
        };
        match self.cx.kind(t) {
            TyKind::Str => Some(Text::Str),
            TyKind::Literal(LitValue::Str(s)) => Some(Text::Literal(s)),
            _ => self.enum_strings(t).map(Text::Enum),
        }
    }

    /// The address of the string member `v` of union `ty` is, from the member's `parts`.
    pub(super) fn text_value(
        &mut self,
        ty: TyId,
        v: u32,
        parts: &[(Place, TyId)],
    ) -> Option<Operand> {
        let str_ = Ty::Agg(STR_AGG);
        let text = match self.text_member(ty, v)? {
            Text::Str => return Some(self.addr(parts.first()?.0.clone())),
            Text::Literal(s) => self.str_lit(&s),
            Text::Enum(strings) => {
                let out = Place::local(self.temp(str_));
                let first = self.str_lit("");
                self.assign(out.clone(), Rvalue::Use(first));
                self.for_each_string(&parts.first()?.0, &strings, |lw, s| {
                    let s = lw.str_lit(s);
                    lw.assign(out.clone(), Rvalue::Use(s));
                });
                Operand::Copy(out)
            }
        };
        Some(self.operand_addr(text, str_))
    }

    /// Whether two values of union `ty` that hold different members are equal: both members are
    /// strings, and equal ones (Bool operand).
    pub(super) fn strings_eq(&mut self, a: &Place, b: &Place, ty: TyId) -> Operand {
        let r = Place::local(self.temp(Ty::Bool));
        let no = Rvalue::Use(Operand::Const(Const::Bool(false), Ty::Bool));
        self.assign(r.clone(), no);
        self.for_each_variant(a, ty, |lw, v, parts| {
            let Some(x) = lw.text_value(ty, v, &parts) else {
                return;
            };
            lw.for_each_variant(b, ty, |lw, w, parts| {
                if w == v {
                    return;
                }
                if let Some(y) = lw.text_value(ty, w, &parts) {
                    let e = lw.str_eq(x.clone(), y);
                    lw.assign(r.clone(), Rvalue::Use(e));
                }
            });
        });
        Operand::Copy(r)
    }

    /// The hash part of member `v` of union `ty` when it is a string.
    pub(super) fn string_hash(
        &mut self,
        ty: TyId,
        v: u32,
        parts: &[(Place, TyId)],
    ) -> Option<Operand> {
        let text = self.text_value(ty, v, parts)?;
        Some(self.str_hash(text))
    }

    /// May a value of type `ty` be a string: is it `string`, nullable or a member of a union too, or
    /// a dynamic type (`any`, `unknown`)?
    pub(in crate::lower) fn may_be_string(&mut self, ty: TyId) -> bool {
        match self.cx.kind(ty) {
            TyKind::Str => true,
            TyKind::Option(e, _) => self.may_be_string(e),
            TyKind::Dyn(..) => self.cx.is_dynamic(ty),
            TyKind::Adt(d, _) if self.is_enum(ty) => {
                let n = self.cx.enum_def(d).variants.len() as u32;
                (0..n).any(|v| matches!(self.text_member(ty, v), Some(Text::Str)))
            }
            _ => false,
        }
    }
}
