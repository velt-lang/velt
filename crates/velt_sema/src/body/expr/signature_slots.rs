//! The implementation's type parameters in an overload signature's body (`crate::overloads`).
//!
//! A signature's body calls the implementation (`return f(a, b);`) and converts its result to
//! the signature's (`overload_call::signature_value`), so the call is checked without an
//! expected type. A type parameter of the implementation that neither the signature's
//! arguments nor the defaults fix (`function f<T>(k: string, g?: (x: T) => void): Box<T>` behind
//! `function f<R>(k: string): Box<R>`) takes its type from the signature's result, matched
//! against the implementation's (`T = R`); for `return await f(a)`, against the promise of it.
//! A slot the defaults fix (`never` for one only a union member of a parameter) keeps that, so
//! a program that compiled before keeps its instantiations. TypeScript never instantiates the
//! implementation at a call: it compares the two signatures with their type parameters as
//! `any`. Velt calls a copy of the implementation, so the copy's `T` must be a type.
//!
//! One the result doesn't fix either, where the implementation's result mentions it, keeps the
//! default an unfixed type parameter gets, which is fine while the signature's result still
//! converts (`Cell<T> | string` narrowed to the signature's `string`). When the conversion
//! fails, the error gets a note naming that type parameter ([`FnCx::signature_misfit`]); the
//! error stays, since the result's shape may be the cause.

use super::args::Callable;
use crate::body::FnCx;
use crate::hir::TyId;

impl FnCx<'_, '_> {
    /// Slots of `c` (the implementation, called from a signature whose result type is `hint`)
    /// that are still unknown after the arguments, from `hint`. The names of those it leaves
    /// unknown that `c`'s result mentions go to `signature_unfixed`.
    pub(super) fn slots_from_signature_result(
        &mut self,
        c: &Callable,
        slots: &mut [Option<TyId>],
        hint: TyId,
    ) {
        if slots.iter().all(Option::is_some) {
            return;
        }
        let mut from_result = slots.to_vec();
        let hint = self.cx.ty.without_error_types(hint);
        _ = self.cx.match_context(c.ret, hint, &mut from_result);
        for (k, slot) in slots.iter_mut().enumerate() {
            if slot.is_some() || c.defaults.get(k).is_some_and(Option::is_some) {
                continue;
            }
            if let Some(t) = from_result[k] {
                *slot = Some(t);
            } else if super::error_slots::occurs_plain(self.cx, c.ret, k as u32) {
                let name = c.slot_names.get(k).cloned();
                (self.signature_unfixed).push(name.unwrap_or_else(|| format!("T{k}")));
            }
        }
    }

    /// The first error from `before` on, reported while a signature's result converted, gets a
    /// note naming the implementation's type parameters its result left unfixed (`unfixed`), when
    /// there are any: the mismatch may be with the default they took. The error itself stays (its
    /// cause may be the result's shape, not those type parameters), and so does every warning.
    pub(super) fn signature_misfit(&mut self, before: usize, unfixed: &[String]) {
        if unfixed.is_empty() {
            return;
        }
        let list = unfixed
            .iter()
            .map(|n| format!("`{n}`"))
            .collect::<Vec<_>>()
            .join(", ");
        let Some(d) = self.cx.diags[before..].iter_mut().find(|d| d.is_error()) else {
            return;
        };
        d.notes.push(format!(
            "the implementation's type parameter {list} is fixed neither by this signature's arguments nor by its result type, so it took a default; TypeScript accepts this because it compares a signature with its implementation with their type parameters as `any`, but Velt calls a copy of the implementation, whose type parameters must be types: give this signature a result type that fixes {list}, or type parameters of the same names"
        ));
    }
}
