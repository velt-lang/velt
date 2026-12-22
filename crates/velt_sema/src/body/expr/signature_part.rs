//! Which part of an overload signature's argument the implementation's parameter can't take
//! (TS2394, `crate::overloads::report_misfits`). The mismatch names two whole types (a getter
//! of a tuple against the implementation's union of key forms); the note names the part that
//! converts to nothing the parameter accepts there: sigx's `useData` passes a
//! `() => readonly [ServerFnDataRef<A, R>, ...A]` where the implementation takes a
//! `() => KeyValue | Falsy`, and the part is the `ServerFnDataRef<A, R>` (a function) that no
//! `KeyJson` element can hold. Velt keeps the error: TypeScript accepts the signature because it
//! compares the two with their type parameters as `any`, but the implementation would read the
//! argument as the wrong type.

use crate::body::FnCx;
use crate::hir::{TyId, TyKind};

/// How deep the search goes into nested function results, unions and tuples.
const MAX_DEPTH: u32 = 8;

impl FnCx<'_, '_> {
    /// The note for a mismatch of `found` against `expected` in an overload signature's body,
    /// when a part of `found` smaller than all of it is what doesn't convert.
    pub(super) fn signature_part_note(&mut self, expected: TyId, found: TyId) -> Option<String> {
        // Only an argument's: the result's conversion reports its own.
        if !self.in_signature_call {
            return None;
        }
        self.signature_body()?;
        let (part, into) = self.misfit_part(found, expected, 0)?;
        if part == found {
            return None;
        }
        let function = self.cx.is_callable_object(part)
            || matches!(
                self.cx.ty.kind(part),
                TyKind::FnPtr { .. } | TyKind::Closure(_)
            );
        let what = match (function, self.cx.holds_fn(part)) {
            (true, _) => " (a function)",
            (false, true) => " (which holds a function)",
            (false, false) => "",
        };
        let (p, i) = (self.cx.display(part), self.cx.display(into));
        Some(format!(
            "`{p}`{what} can't become `{i}`, which the implementation takes there; widen the implementation's parameter to the values it accepts, as TypeScript's looser comparison of a signature with its implementation lets it be written narrower"
        ))
    }

    /// The smallest part of `found` (with what it would have to become) that converts to no
    /// member of `expected`: a function's result, a union member, a tuple element.
    fn misfit_part(&mut self, found: TyId, expected: TyId, depth: u32) -> Option<(TyId, TyId)> {
        if depth > MAX_DEPTH || self.converts_to(found, expected) {
            return None;
        }
        let targets = self.part_members(expected);
        if let Some(members) = self.found_members(found) {
            for m in members {
                if !targets.iter().any(|&t| self.converts_to(m, t)) {
                    return self
                        .misfit_part(m, expected, depth + 1)
                        .or(Some((m, expected)));
                }
            }
            return Some((found, expected));
        }
        match self.cx.ty.kind(found).clone() {
            TyKind::FnPtr { ret, .. } => {
                for t in targets {
                    if let TyKind::FnPtr { ret: want, .. } = self.cx.ty.kind(t).clone() {
                        return self.misfit_part(ret, want, depth + 1).or(Some((found, t)));
                    }
                }
            }
            TyKind::Tuple(elems) => {
                for t in targets {
                    let want: Vec<TyId> = match self.cx.ty.kind(t).clone() {
                        TyKind::Array(e) => vec![e; elems.len()],
                        TyKind::Tuple(ws) if ws.len() == elems.len() => ws,
                        _ => continue,
                    };
                    for (&e, &w) in elems.iter().zip(&want) {
                        if !self.converts_to(e, w) {
                            return self.misfit_part(e, w, depth + 1).or(Some((e, w)));
                        }
                    }
                }
            }
            _ => {}
        }
        Some((found, expected))
    }

    /// The members of union (or nullable) `t` other than its nothing (which the mismatch
    /// report covers on its own), `None` when it is neither.
    fn found_members(&mut self, t: TyId) -> Option<Vec<TyId>> {
        match self.cx.ty.opt_payload(t) {
            Some(inner) => Some(self.cx.union_members(inner).unwrap_or_else(|| vec![inner])),
            None => self.cx.union_members(t),
        }
    }

    /// The types a part may convert to: the members of `t`, or `t` itself.
    fn part_members(&mut self, t: TyId) -> Vec<TyId> {
        let inner = self.cx.ty.opt_payload(t).unwrap_or(t);
        self.cx.union_members(inner).unwrap_or_else(|| vec![inner])
    }
}
