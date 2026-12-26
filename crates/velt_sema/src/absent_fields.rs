//! `"b" in o` on an optional field without a presence flag (`b?: T`, `symbols::Presence`) tests
//! that the field is not null: an absent field and one holding `undefined` are one state. Node
//! tells them apart (`"b" in { b: undefined }` is `true`), so a program that both tests such a
//! field with `in` and stores a value that may be `undefined` in a field of that name is
//! rejected (#930), as `crate::object_copies` rejects a copy the program could tell from the
//! original.
//!
//! The check is by field name over the whole program, so that a value reaching the tested
//! object through another object type (a spread, a copy, a generic function) is found too. A
//! store is one of:
//!
//! - a property an object literal gives a value that may be null (`{ b }`, `{ b: o.b }`),
//!   remembered while checking (`Copies::null_literals`);
//! - an assignment of a value that may be null, a compound assignment, or any other writable
//!   use of the field;
//! - a field an object literal fills from something else that may be null (a spread of a
//!   `b: T | null` field).
//!
//! A dynamic value (`any`, `unknown`) may hold `undefined`, so storing one in a `b?: any` field
//! is a store; a typed value boxed into it is one only when the typed value may be null.
//!
//! A value of a type without null, a field left out and the same optional field copied from
//! another object by a spread or a conversion (absent there, absent here) are not stores.

use rustc_hash::FxHashSet;

use velt_common::{Diagnostic, Span};

use crate::any::Dynamic;
use crate::ctx::Ctx;
use crate::hir::{Callee, Def, DefId, Expr, ExprKind as E, Intrinsic, Lit, TyId, TyKind, UseMode};

/// Report the `in` tests of optional fields that a stored `undefined` would answer wrongly.
pub(crate) fn check(cx: &mut Ctx) {
    let tests = std::mem::take(&mut cx.object_copies.in_optional);
    let literals = std::mem::take(&mut cx.object_copies.null_literals);
    cx.object_copies.in_optional = cx.keep_of_package_spans(&tests, |t| t.2);
    cx.object_copies.null_literals = cx.keep_of_package_spans(&literals, |l| l.1);
    if tests.is_empty() {
        return;
    }
    let names: FxHashSet<String> = tests.iter().map(|t| t.0.clone()).collect();
    let mut stores: Vec<(String, Span)> = literals
        .into_iter()
        .filter(|(n, _)| names.contains(n))
        .collect();
    // Read in place (a finished unit's, in a check by units, is never written).
    let rd: &Ctx = cx;
    for i in 0..rd.defs.len() {
        if let Some(Def::Fn(f)) = rd.defs.get(i).and_then(|d| d.as_ref()) {
            let mut w = Walk::new(rd, &names);
            crate::visit_ref::exprs(&f.body.block, &mut |e: &Expr| w.expr(e));
            stores.append(&mut w.stores);
        } else {
            for init in crate::inst_sites::inits_of(&rd.info[i]) {
                let mut w = Walk::new(rd, &names);
                crate::visit_ref::exprs_in(init, &mut |e: &Expr| w.expr(e));
                stores.append(&mut w.stores);
            }
        }
    }
    // A literal's property may be found both while checking and by the walk: once each.
    stores.sort_by_key(|(_, s)| (s.file, s.lo, s.hi));
    stores.dedup_by(|a, b| a.0 == b.0 && (a.1.file, a.1.lo, a.1.hi) == (b.1.file, b.1.lo, b.1.hi));
    let mut reported = FxHashSet::default();
    for (name, ty, at) in &tests {
        let mut of_name = stores.iter().filter(|(n, _)| n == name);
        let Some((_, store)) = of_name.next() else {
            continue;
        };
        let more = of_name.count();
        // Once per field: the first test stands for the others.
        if !reported.insert(name.as_str()) {
            continue;
        }
        let (tn, shown) = (cx.display(*ty), cx.shown_name(name));
        let place = place_of(&shown);
        // Only the first store is labelled: say how many more there are.
        let here = match more {
            0 => "a value that may be `undefined` is stored here".to_string(),
            1 => "a value that may be `undefined` is stored here, and in 1 other place".to_string(),
            n => format!("a value that may be `undefined` is stored here, and in {n} other places"),
        };
        cx.error(
            Diagnostic::error(
                format!("cannot tell an absent `{shown}` from one holding `undefined`: this tests the optional field `{shown}` of `{tn}` with `in`, and the program stores a value that may be `undefined` in a field `{shown}`"),
                *at,
            )
            .with_label(*store, here)
            .with_note(format!("Node finds a key whose value is `undefined`; Velt keeps an optional field `{shown}?: T` as its value or nothing, so the test would answer `false` (#930)"))
            .with_note(format!("store the value only when there is one (`if (v != null) {place} = v`), or test the value instead of the key (`{place} != null`)")),
        );
    }
}

/// May the value `h` an object literal gives a watched field be null (`Copies::null_literals`)?
/// A typed value boxed into `any` is null only when the typed value may be; another dynamic
/// value may hold `undefined`.
pub(crate) fn literal_may_be_null(cx: &Ctx, h: &Expr) -> bool {
    let v = match &h.kind {
        E::ToDyn { expr, .. } => &**expr,
        _ => h,
    };
    let given = match &v.kind {
        E::WrapSome(inner) => inner.ty,
        _ => v.ty,
    };
    matches!(v.kind, E::Lit(Lit::Null))
        || cx.ty.opt_payload(given).is_some()
        || matches!(cx.dynamic(given), Some(Dynamic::Any | Dynamic::Unknown))
        || matches!(cx.ty.kind(given), TyKind::Param(_))
}

/// How the advice writes field `shown` of an object `o`: `o.b`, `o[KEY]` for a symbol key, and
/// `o["a b"]` for a name that is not an identifier.
fn place_of(shown: &str) -> String {
    let ident = shown
        .chars()
        .enumerate()
        .all(|(i, c)| c == '_' || c == '$' || c.is_alphabetic() || (i > 0 && c.is_numeric()));
    if shown.starts_with('[') {
        format!("o{shown}")
    } else if ident && !shown.is_empty() {
        format!("o.{shown}")
    } else {
        format!("o[{shown:?}]")
    }
}

/// The stores of a possibly-null value into a field named in `names`, in one body.
struct Walk<'a, 'm> {
    cx: &'a Ctx<'m>,
    names: &'a FxHashSet<String>,
    stores: Vec<(String, Span)>,
    /// Places already judged where they are used (an assignment's target, the object of
    /// `o.b.c = v`): expressions visited later, by address.
    judged: FxHashSet<*const Expr>,
}

impl<'a, 'm> Walk<'a, 'm> {
    fn new(cx: &'a Ctx<'m>, names: &'a FxHashSet<String>) -> Self {
        Walk {
            cx,
            names,
            stores: vec![],
            judged: FxHashSet::default(),
        }
    }

    /// The name of field `index` of a `t`, if it is a watched one: optional, without a presence
    /// flag, in an object type or struct, and tested with `in` somewhere.
    fn watched(&self, t: TyId, index: u32) -> Option<&'a str> {
        let TyKind::Adt(d, _) = self.cx.ty.kind(t) else {
            return None;
        };
        self.watched_field(*d, index)
    }

    fn watched_field(&self, d: DefId, index: u32) -> Option<&'a str> {
        let a = self.cx.adt(d)?;
        let f = a.fields.get(index as usize)?;
        if !crate::anon::absent_is_null(&self.cx.ty, a.kind, f) {
            return None;
        }
        self.names.get(f.name.as_str()).map(String::as_str)
    }

    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            E::AdtLit { def, fields, .. } => {
                for (i, v) in fields.iter().enumerate() {
                    let Some(name) = self.watched_field(*def, i as u32) else {
                        continue;
                    };
                    // A field left out, also a `b?: any` one (the dynamic `undefined`); a
                    // `null` the program wrote is `Copies::null_literals`.
                    let left_out = match &v.kind {
                        E::ToDyn { expr, .. } => matches!(expr.kind, E::Lit(Lit::Null)),
                        k => matches!(k, E::Lit(Lit::Null)),
                    };
                    if !left_out && self.may_be_null(v, name, true) {
                        self.stores.push((name.to_string(), v.span));
                    }
                }
            }
            E::Assign { place, value } => {
                if let Some(name) = self.place_field(place) {
                    self.judged.insert(&**place as *const Expr);
                    // `delete o.f` leaves the field absent (`body::expr::delete_optional`).
                    let deleted = matches!(
                        value.kind,
                        E::Call {
                            callee: Callee::Intrinsic(Intrinsic::FieldAbsent),
                            ..
                        }
                    );
                    if !deleted && self.may_be_null(value, name, false) {
                        self.stores.push((name.to_string(), e.span));
                    }
                }
            }
            E::CompoundAssign { place, .. } => {
                if let Some(name) = self.place_field(place) {
                    self.judged.insert(&**place as *const Expr);
                    self.stores.push((name.to_string(), e.span));
                }
            }
            // The value inside a present field is changed in place (`o.b.c = v`, `o.xs.push(v)`).
            E::UnwrapSome(inner, _) => {
                self.judged.insert(&**inner as *const Expr);
            }
            // Any other writable use of the field may store anything.
            E::Field {
                base,
                index,
                mode: UseMode::BorrowMut,
            } if !self.judged.contains(&(e as *const Expr)) => {
                if let Some(name) = self.watched(base.ty, *index) {
                    self.stores.push((name.to_string(), e.span));
                }
            }
            _ => {}
        }
    }

    fn place_field(&self, place: &Expr) -> Option<&'a str> {
        match &place.kind {
            E::Field { base, index, .. } => self.watched(base.ty, *index),
            _ => None,
        }
    }

    /// May `v`, stored in a watched field `name`, be null? Not when its type has no null, and
    /// in an object literal (`copies`) not when it is the same optional field of another object:
    /// a spread or a copy leaves the field absent where the source's is. A field read the
    /// program wrote itself (`{ b: o.b }`, which Node gives a key) is `Copies::null_literals`.
    fn may_be_null(&self, v: &Expr, name: &str, copies: bool) -> bool {
        match &v.kind {
            E::WrapSome(inner) => self.nullable(inner.ty),
            // A typed value boxed into `any`: null only when it may be.
            E::ToDyn { expr, .. } => self.may_be_null(expr, name, copies),
            E::Field { base, index, .. } if copies => self.watched(base.ty, *index) != Some(name),
            E::Call {
                callee: Callee::Intrinsic(Intrinsic::Share | Intrinsic::Clone),
                args,
            } if args.len() == 1 => self.may_be_null(&args[0], name, copies),
            E::Block(b) => b
                .value
                .as_ref()
                .is_none_or(|x| self.may_be_null(x, name, copies)),
            E::If { then, els, .. } => {
                self.may_be_null(then, name, copies) || self.may_be_null(els, name, copies)
            }
            E::Match { arms, .. } => arms.iter().any(|a| self.may_be_null(&a.body, name, copies)),
            _ => self.nullable(v.ty),
        }
    }

    /// May a value of type `t` be null (a type parameter may stand for a nullable type, and a
    /// dynamic value may hold `undefined`)?
    fn nullable(&self, t: TyId) -> bool {
        self.cx.ty.opt_payload(t).is_some()
            || matches!(self.cx.dynamic(t), Some(Dynamic::Any | Dynamic::Unknown))
            || matches!(self.cx.ty.kind(t), TyKind::Param(_) | TyKind::Error)
    }
}

#[cfg(test)]
mod tests {
    use super::place_of;

    #[test]
    fn the_advice_writes_a_place_that_is_valid_code() {
        assert_eq!(place_of("b"), "o.b");
        assert_eq!(place_of("$x_1"), "o.$x_1");
        assert_eq!(place_of("[CELL]"), "o[CELL]");
        assert_eq!(place_of("a b"), "o[\"a b\"]");
        assert_eq!(place_of("a-b"), "o[\"a-b\"]");
        assert_eq!(place_of("1st"), "o[\"1st\"]");
    }
}
