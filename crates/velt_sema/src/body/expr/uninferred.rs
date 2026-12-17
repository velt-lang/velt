//! The error for a call whose type arguments nothing inferred, and how to fix it.

use velt_common::{Diagnostic, Span};

use super::args::Callable;
use crate::body::FnCx;
use crate::hir::TyId;

impl FnCx<'_, '_> {
    /// One error naming every type parameter of `c` that no argument or expected type fixed.
    pub(super) fn report_uninferred(&mut self, c: &Callable, slots: &[Option<TyId>], span: Span) {
        let names: Vec<String> = (0..slots.len())
            .filter(|k| slots[*k].is_none())
            .map(|k| {
                let n = c.slot_names.get(k).cloned();
                format!("`{}`", n.unwrap_or_else(|| format!("T{k}")))
            })
            .collect();
        let list = match names.as_slice() {
            [] => return,
            [one] => format!("type parameter {one}"),
            [init @ .., last] => format!("type parameters {} and {last}", init.join(", ")),
        };
        let mut d = Diagnostic::error(format!("cannot infer {list} of {}", c.what), span);
        // Why a tuple didn't match a tuple type with a spread (`crate::tuple_rest`).
        if let Some(why) = self.cx.type_level.tuple_rest_miss.take() {
            d = d.with_note(why);
        }
        self.cx.error(d.with_note(uninferred_note(c)));
    }
}

/// How to fix a call whose type arguments nothing inferred. A JSON decoder's type is what the
/// data is checked against (TypeScript's `any` from `res.json()` has no Velt counterpart); a type
/// that only the result mentions is written at the call or on the variable receiving it.
fn uninferred_note(c: &Callable) -> String {
    if c.what == "method `json`" || c.what == "`JSON.parse`" {
        let call = if c.what == "method `json`" {
            "await res.json"
        } else {
            "JSON.parse"
        };
        let arg = if c.params.is_empty() { "" } else { "text" };
        return format!(
            "Velt has no `any`: name the type the JSON must have (the data is checked against \
             it): `{call}<User[]>({arg})`, or annotate the variable: \
             `const users: User[] = {call}({arg})`"
        );
    }
    if c.params.is_empty() {
        return "only the result's type mentions it: write it at the call, e.g. `f<User>()`, or \
                annotate the variable receiving the result"
            .to_string();
    }
    "add explicit type arguments, e.g. `f<i64>(...)`, or annotate the result".to_string()
}
