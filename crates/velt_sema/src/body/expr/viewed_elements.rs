//! What an element of a tuple or an array reads as through a view of it as a read-only array of
//! another element type (`tuple_to_array.rs`, #5408): the view reads the element out of an `any`
//! as the new type, so more converts there than where a value is copied:
//!
//! - an array or a tuple as a read-only array of a wider element type, a view of that one too
//!   (`readonly number[]` as sigx's `KeyJson = string | … | readonly KeyJson[] | { readonly [k:
//!   string]: KeyJson }`);
//! - an object of an object literal type, or a record, as a record with string keys whose value
//!   type takes each member's (velt_vir lower/any_to_record.rs): a view of the one object, as
//!   where `Record<string, any>` is expected (`record_view_cast.rs`);
//! - a function with properties as one of the same properties whose call can't be made
//!   (`never_call.rs`, #5373): the one object.
//!
//! Each as itself or as a member of a union, at any depth.

use rustc_hash::FxHashMap;

use crate::body::FnCx;
use crate::ctx::Ctx;
use crate::hir::{self, LitValue, Nothing, TyId, TyKind};

/// What a view compares inside: the element types of an array or a tuple, the types of an
/// object's members or of a record's values, each with the type it is read as.
pub(super) struct Inside {
    pub parts: Vec<TyId>,
    pub read_as: TyId,
    /// May a member be there with the value `undefined`, which `read_as` doesn't hold? TypeScript
    /// accepts an optional member there all the same.
    pub undefined: bool,
}

/// The pairs of types compared so far, and whether each holds: one still being compared does, so
/// a recursive type that comes to it again holds as far as the rest does.
type Pairs = FxHashMap<(TyId, TyId), bool>;

impl FnCx<'_, '_> {
    /// Does an element of type `x` read as a `u` through a view (module docs)?
    pub(super) fn element_viewed(&mut self, x: TyId, u: TyId) -> bool {
        self.viewed_in(x, u, &mut Pairs::default())
    }

    fn viewed_in(&mut self, x: TyId, u: TyId, pairs: &mut Pairs) -> bool {
        if let Some(&holds) = pairs.get(&(x, u)) {
            return holds;
        }
        pairs.insert((x, u), true);
        let holds = self.tuple_element_fits(x, u)
            || self.never_call_member(x, u)
            || self.parts_viewed(x, u, pairs);
        pairs.insert((x, u), holds);
        holds
    }

    /// Is `x` a function with properties that `u`, or a member of it, takes as one whose call
    /// can't be made? Also in generic code (`Ref<A, R>` as `Ref<never, unknown>`).
    fn never_call_member(&mut self, x: TyId, u: TyId) -> bool {
        self.cx.is_callable_object(x)
            && (self.members_or_self(u).into_iter()).any(|m| self.cx.never_call_view(x, m))
    }

    /// [`Self::viewed_in`] for an `x` that doesn't convert as a single value.
    fn parts_viewed(&mut self, x: TyId, u: TyId, pairs: &mut Pairs) -> bool {
        if self.cx.has_type_params(x)
            || self.cx.has_type_params(u)
            || self.cx.holds_lock(x)
            || !self.cx.nothing_fits(x, u)
        {
            return false;
        }
        let members = self.members_or_self(u);
        let of = |cx: &Self, b| {
            members
                .iter()
                .any(|&m| cx.cx.lit_value(m) == Some(LitValue::Bool(b)))
        };
        let booleans = of(self, true) && of(self, false);
        (self.members_or_self(x).into_iter()).all(|x| {
            (booleans && matches!(self.cx.ty.kind(x), TyKind::Bool))
                || self.never_call_member(x, u)
                || self.tuple_element_fits(x, u)
                || members.iter().any(|&m| match self.viewed_inside(x, m) {
                    Some(i) => (i.parts.iter()).all(|&p| self.viewed_in(p, i.read_as, pairs)),
                    None => false,
                })
        })
    }

    /// What a view of a value of type `x` as an `m` (neither a union nor one that may be
    /// nothing) compares inside; `None` when it has no such view.
    pub(super) fn viewed_inside(&mut self, x: TyId, m: TyId) -> Option<Inside> {
        if let &TyKind::Array(read_as) = self.cx.ty.kind(m) {
            // An array that may be written through is a type of its own.
            if !self.cx.ty.is_readonly_array(m) || self.cx.ty.array_rest_of(m).is_some() {
                return None;
            }
            let parts = match self.cx.ty.kind(x).clone() {
                TyKind::Array(t) => vec![t],
                TyKind::Tuple(xs) => xs,
                _ => return None,
            };
            return Some(Inside {
                parts,
                read_as,
                undefined: false,
            });
        }
        let (k, read_as) = self.record_args(m)?;
        // A record with members of its own (`{ a: X } & Record<string, Y>`) needs those.
        if k != self.cx.ty.str_ || self.cx.record_view(m).is_some() {
            return None;
        }
        let mut undefined = false;
        let parts = match self.record_args(x) {
            Some((k, v)) if k == self.cx.ty.str_ => vec![v],
            Some(_) => return None,
            None if self.cx.is_callable_object(x) => return None,
            None if self.implicit_index_signature(x) => {
                let holds = self.cx.ty.nothing_of(read_as);
                let holds = matches!(holds, Some(Nothing::Undefined | Nothing::Both));
                let mut parts = vec![];
                for (_, t, optional) in self.object_members(x)? {
                    undefined |= optional && !holds;
                    parts.push(if optional { self.defined(t?) } else { t? });
                }
                parts
            }
            None => return None,
        };
        Some(Inside {
            parts,
            read_as,
            undefined,
        })
    }

    /// `t` without `undefined`.
    fn defined(&mut self, t: TyId) -> TyId {
        match *self.cx.ty.kind(t) {
            TyKind::Option(p, Nothing::Undefined) => p,
            TyKind::Option(p, Nothing::Both) => self.cx.ty.option_of(p, Nothing::Null),
            _ => t,
        }
    }

    /// Is `x` an object, not one of the union's `members`, that a record among them takes while
    /// another is an object type? A view tests an object's literal fields first (velt_vir
    /// lower/any_unbox_slow/union_literal_fields.rs), so it may read as that one.
    pub(super) fn record_or_object(&mut self, x: TyId, members: &[TyId]) -> bool {
        (self.implicit_index_signature(x) || self.record_args(x).is_some())
            && !self.cx.is_callable_object(x)
            && members.iter().any(|&m| self.record_args(m).is_some())
            && (members.iter())
                .any(|&m| self.implicit_index_signature(m) && !self.cx.is_callable_object(m))
            && !(members.iter()).any(|&m| m == x || self.cx.erased_alike(x, m))
    }
}

impl FnCx<'_, '_> {
    /// What to write where the array or tuple `found` doesn't convert to the read-only array
    /// `expected` only because an element may be `null` where `undefined` alone is expected, or
    /// the other way: `None` for any other mismatch.
    pub(super) fn null_element_note(
        &mut self,
        expected: TyId,
        found: &hir::Expr,
    ) -> Option<String> {
        let core = self.cx.ty.core(expected).unwrap_or(expected);
        let &TyKind::Array(u) = self.cx.ty.kind(core) else {
            return None;
        };
        let have = match self.cx.ty.kind(found.ty).clone() {
            TyKind::Array(t) => vec![t],
            TyKind::Tuple(xs) => xs,
            _ => return None,
        };
        let want = self.cx.ty.nothing_of(u).filter(|&n| n != Nothing::Both)?;
        let mut other = false;
        for x in have {
            if self.cx.nothing_fits(x, u) {
                if !self.element_viewed(x, u) {
                    return None;
                }
                continue;
            }
            other = true;
            let x = self.cx.ty.core(x).unwrap_or(x);
            if !self.element_viewed(x, u) {
                return None;
            }
        }
        if !other {
            return None;
        }
        let want = want.word();
        let lacks = match want {
            "null" => "undefined",
            _ => "null",
        };
        let copy = match (self.place_text(found), self.cx.ty.kind(found.ty)) {
            (Some(name), TyKind::Array(_)) => format!("{name}.map((x) => x ?? {want})"),
            (Some(name), _) => format!("[...{name}].map((x) => x ?? {want})"),
            (None, _) => format!("[...(…)].map((x) => x ?? {want})"),
        };
        Some(format!(
            "an element may be `{lacks}`, where only `{want}` is expected: add `| {lacks}` to the element type, or copy it with `{copy}`"
        ))
    }
}

impl Ctx<'_> {
    /// Does `to` allow each nothing (`null`, `undefined`) that `from` does?
    pub(crate) fn nothing_fits(&self, from: TyId, to: TyId) -> bool {
        match (self.ty.nothing_of(from), self.ty.nothing_of(to)) {
            (Some(f), Some(t)) => f.meet(t) == Some(f),
            (f, _) => f.is_none(),
        }
    }
}
