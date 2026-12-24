//! An object literal's fields where a call is still inferring their type parameters (#5053).
//! A field given a literal that is a member of its own of the field's union (`{ v: false }` for
//! `{ v: T | false }`, also `null` for `T | null`) offers no candidate for `T`, as an array
//! literal's elements don't (`object.rs` `literal_member`): the argument is checked after the
//! ones that may fix `T` (`literal_member_slots`, `arg_order`), and a sibling field's candidates
//! leave it out (`sibling_candidate`). A type parameter of the literal's
//! type that every field mentions only inside such a member, and that no value fixed, holds
//! nothing: `never` (`{ t: false }` for `{ t: [string, ...A] | false }`), as a call's
//! (`arrow_defaults.rs` `default_slots`). TypeScript infers the constraint or `unknown` there;
//! the member a value took is the same either way.
//! So does a value of any other member that names no type parameter (`{ t: html }` for `{ t: string |
//! ((p: P) => string) }`, #5851): `P` is what a sibling gives it, else its default.

use velt_syntax::ast;

use super::arrow_defaults::OpenSlots;
use super::error_slots::nested_member_only;
use super::iface_adapt::has_params;
use super::method_value::strip_parens;
use crate::body::FnCx;
use crate::defs::FieldInfo;
use crate::hir::{self, TyId};

impl FnCx<'_, '_> {
    /// The type parameters of `pty` that object literal `arg` offers no candidate for through a
    /// field whose value is a literal member of its own of the field's union (`{ v: false }`
    /// for `{ v: T | false }`); empty for anything else. A call checks such an argument after
    /// the arguments that may fix them (`arg_order`), so it is checked against their types
    /// (`obj({ v: false }, 3)`: `T = number`), as TypeScript infers.
    pub(super) fn literal_member_slots(&mut self, arg: &ast::Expr, pty: TyId) -> Vec<u32> {
        let mut out = vec![];
        self.member_slots_in(arg, pty, &mut out, 0);
        out
    }

    /// [`Self::literal_member_slots`] into `out`, through nested literals (`{ in: { v: "none"
    /// } }`) and for a nothing the field's type holds (`{ v: null }` for `{ v: T | null }`).
    fn member_slots_in(&mut self, arg: &ast::Expr, pty: TyId, out: &mut Vec<u32>, depth: u32) {
        let ast::ExprKind::Object(props) = &strip_parens(arg).kind else {
            return;
        };
        let core = self.cx.ty.core(pty).unwrap_or(pty);
        let Some((d, targs)) = self.adt_of(core) else {
            return;
        };
        let fields: Vec<(String, TyId)> = match self.cx.adt(d) {
            Some(a) if depth < 8 => a.fields.iter().map(|f| (f.name.clone(), f.ty)).collect(),
            _ => return,
        };
        for prop in props {
            let ast::ObjectProp::KeyValue(key, value) = prop else {
                continue;
            };
            let Some((_, t)) = fields.iter().find(|(n, _)| *n == key.name) else {
                continue;
            };
            let t = self.cx.subst(*t, &targs);
            if self.literal_member(t, value).is_some() || self.nothing_lit_held(value, t) {
                crate::types::collect_params(&self.cx.ty, t, out);
            } else {
                self.member_slots_in(value, t, out, depth + 1);
            }
        }
    }

    /// Field `name` of the object type `core` given `value`, next to a context-sensitive arrow:
    /// the type parameters its type names are inferred from `value`.
    pub(super) fn sibling_candidate(
        &mut self,
        core: TyId,
        name: &str,
        value: &ast::Expr,
        known: &mut [Option<TyId>],
        open: &mut OpenSlots,
    ) {
        let Some((_, t)) = self.field_of(core, name) else {
            return;
        };
        // A literal for a tuple with a spread (`{ t: ["a", 1] }` for `{ t: [string, ...A] }`):
        // on its own it is an array, which a spread can't take; the argument's check types it as
        // the tuple (`args`, `type_level.open_rest`) and infers the spread from that.
        if self.cx.has_tuple_rest(t) && super::tuple_rest_lit::holds_literal(value) {
            return;
        }
        // A literal that is a member of its own of the field's union (`{ v: false }` for `{ v: T |
        // false }`): the member takes it, so it is a candidate for no type parameter
        // (member_fields.rs), where on its own it widens (`boolean`) and would fix `T`.
        // So is a nothing the field's type holds (`{ v: null }` for `{ v: T | null }`).
        if self.literal_member(t, value).is_some() || self.nothing_lit_held(value, t) {
            return;
        }
        // A nested literal (`{ in: { v: "none" } }`): each of its fields is a candidate or not on
        // its own, as these are; typed as a whole, its literals would widen.
        if let ast::ExprKind::Object(props) = &strip_parens(value).kind {
            let inner = self.cx.ty.core(t).unwrap_or(t);
            let plain = (props.iter()).all(|p| matches!(p, ast::ObjectProp::KeyValue(..)));
            if plain && self.adt_of(inner).is_some() {
                self.open_slots(value, t, known, open);
                return;
            }
        }
        if !has_params(self.cx, t) {
            return;
        }
        let found = self.remembered_type(value);
        // Likewise a value of a member that names no type parameter (`{ t: "a" }` for `{ t: string |
        // ((p: P) => string) }`).
        if found.is_some_and(|v| self.is_plain_member(t, v)) {
            return;
        }
        if open.keep_named(self.cx, t) {
            if let Some(found) = found {
                self.cx.match_ty(t, found, known);
            }
        }
    }

    /// Is `given` (a value's type) one of the members of the union `t` that name no type parameter?
    pub(super) fn is_plain_member(&mut self, t: TyId, given: TyId) -> bool {
        let core = self.cx.ty.core(t).unwrap_or(t);
        let given = self.cx.widened(given);
        (self.cx.union_members(core).into_iter().flatten())
            .any(|m| m == given && !has_params(self.cx, m))
    }

    /// Slots of the literal's type left open whose type parameter every field mentions only
    /// inside a member of a union that has a member without it, given a value by some field:
    /// `never`.
    pub(super) fn member_only_fields(
        &mut self,
        fields: &[FieldInfo],
        values: &[Option<hir::Expr>],
        slots: &mut [Option<TyId>],
    ) {
        for (k, slot) in slots.iter_mut().enumerate() {
            if slot.is_some() {
                continue;
            }
            let mut given = false;
            let mut only = true;
            for (f, h) in fields.iter().zip(values) {
                match nested_member_only(self.cx, f.ty, k as u32) {
                    Some(inside) => given |= inside && h.is_some(),
                    None => {
                        only = false;
                        break;
                    }
                }
            }
            if only && given {
                *slot = Some(self.cx.ty.never);
            }
        }
    }
}
