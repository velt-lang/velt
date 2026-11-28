//! A regex argument of the string methods (`regex_args.rs`) whose class may declare its own
//! `[Symbol.replace]` or `[Symbol.search]` (#3823): a program's class, of the regex's type, above
//! it or, for a regex that is not `new C(…)` (a variable, a field, a call, which may hold any
//! class below its type), below it.
//!
//! - A replacer function passed with such a regex is refused: JavaScript would call that
//!   `[Symbol.replace]` with the function, and it takes a string replacement in Velt (no
//!   overloads), so the call is refused rather than answered without it.
//! - `s.search(re)` is an `i64`, as std's positions are, unless `re` may have its own
//!   `[Symbol.search]`: then it is that method's `number`, as it returns it.

use velt_common::Diagnostic;
use velt_syntax::ast::{self, ExprKind as E};

use super::method_value::strip_parens;
use crate::body::FnCx;
use crate::hir::{DefId, TyKind};

/// The note of a replacer function refused for a class's own `[Symbol.replace]`.
const OWN_REPLACE_NOTE: &str = "JavaScript passes the function to the class's `[Symbol.replace]`; Velt has no overloads, so it takes a string replacement: pass a string, or call the method yourself (velt-lang/velt#3823)";

/// A program's class that declares its own method for a regex argument.
pub(super) enum OwnMethod {
    /// The regex's class (`held`) or, when it inherits the method, the class above it that
    /// declares it.
    Of { held: String, class: String },
    /// A class below the regex's type (`held`), which the regex may be of.
    Below { held: String, class: String },
}

impl FnCx<'_, '_> {
    /// The program's class that declares its own instance method `method` (`"[Symbol.search]"`)
    /// for regex argument `e`, if one may.
    pub(super) fn own_regex_method(&mut self, e: &ast::Expr, method: &str) -> Option<OwnMethod> {
        let name = ast::Ident {
            name: method.to_string(),
            span: e.span,
        };
        let key = self.cx.method_key(self.module, &name, false);
        let held = self.regexp_arg_ty(e)?;
        let mut ty = Some(held);
        while let Some(t) = ty {
            let TyKind::Adt(d, _) = *self.cx.ty.kind(t) else {
                return None;
            };
            if self.cx.declared_in_std(d) {
                break;
            }
            if self.declares_own(d, &key) {
                let class = self.cx.display(t);
                return Some(OwnMethod::Of {
                    held: self.cx.display(held),
                    class,
                });
            }
            ty = self.cx.base_of(t);
        }
        if matches!(strip_parens(e).kind, E::New { .. }) {
            return None;
        }
        let TyKind::Adt(sup, _) = *self.cx.ty.kind(held) else {
            return None;
        };
        let below = (0..self.cx.info.len() as u32).map(DefId).find(|&c| {
            c != sup
                && self.cx.adt(c).is_some()
                && !self.cx.declared_in_std(c)
                && self.cx.class_extends(c, sup)
                && self.declares_own(c, &key)
        })?;
        Some(OwnMethod::Below {
            held: self.cx.display(held),
            class: self
                .cx
                .adt(below)
                .map(|a| a.name.clone())
                .unwrap_or_default(),
        })
    }

    /// A replacer function passed with regex `e`: refused when its class may declare its own
    /// `[Symbol.replace]`.
    pub(super) fn replacer_for_own_replace(&mut self, e: &ast::Expr) {
        let message = match self.own_regex_method(e, "[Symbol.replace]") {
            None => return,
            Some(OwnMethod::Of { held, class }) if held == class => format!(
                "a replacer function with a regex of class `{class}`, whose `[Symbol.replace]` takes a string"
            ),
            Some(OwnMethod::Of { held, class }) => format!(
                "a replacer function with a regex of class `{held}`, whose `[Symbol.replace]` (declared by `{class}`) takes a string"
            ),
            Some(OwnMethod::Below { held, class }) => format!(
                "a replacer function with a regex typed `{held}`, which may be of class `{class}`, whose `[Symbol.replace]` takes a string"
            ),
        };
        self.cx
            .error(Diagnostic::error(message, e.span).with_note(OWN_REPLACE_NOTE));
    }

    /// Does class `d` declare its own instance method under `key`?
    fn declares_own(&self, d: DefId, key: &str) -> bool {
        (self.cx.adt(d).and_then(|a| a.methods.get(key)))
            .is_some_and(|m| !m.is_static && self.cx.fn_info(m.def).owner == Some(d))
    }
}
