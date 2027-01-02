//! The attributes of a component element that `JSX.IntrinsicAttributes` declares and its props don't:
//! they go to the JSX provider.

use velt_common::Span;

use super::super::provider::Provider;
use super::{is_constant, Extra, Filled};
use crate::body::FnCx;
use crate::hir;

impl FnCx<'_, '_> {
    /// Value `h` of attribute `n` for the provider, checked against its
    /// `JSX.IntrinsicAttributes` type and converted to `JSX.AttrValue`. `at` is where it was
    /// given: (attribute index, `None` for a written attribute or whether the spread source's
    /// field is optional, and when it is there). A later value of a name replaces an earlier one in its place, as in
    /// an object; an optional spread field that is absent keeps the earlier one.
    pub(super) fn push_extra(
        &mut self,
        p: &Provider,
        filled: &mut Filled,
        (n, span): (&str, Span),
        h: hir::Expr,
        (seq, spread): (usize, Option<(bool, Option<hir::Expr>)>),
    ) {
        let Some((_, _, ty, shown)) = Self::common_field(filled, n) else {
            return;
        };
        let given = h.ty;
        let h = self.common_coerce(h, ty, shown);
        let note = format!(
            "attributes of `JSX.IntrinsicAttributes` are passed to the JSX provider '{}' as `JSX.AttrValue`",
            p.source
        );
        let earlier = filled.extra.iter().position(|e| e.name == n);
        if let Some(i) = earlier {
            if spread.is_none() && !filled.extra[i].spread {
                self.cx.err(
                    "JSX elements cannot have multiple attributes with the same name.",
                    span,
                );
            }
        }
        let (optional, there) = spread.clone().unwrap_or_default();
        let maybe_absent = optional && self.cx.ty.opt_payload(h.ty).is_some();
        let (value, absent_if_null) = match earlier {
            // `{ "client:load": false, ...o }` stays `false` while `o["client:load"]` is
            // absent: the earlier value, evaluated in its place, is the default.
            Some(i) if maybe_absent => {
                let prev = std::mem::replace(&mut filled.extra[i].value, self.error_expr(span));
                let mut stmts = vec![];
                let prev = match is_constant(&prev) {
                    true => prev,
                    false => self.moved_temp(prev, &mut stmts),
                };
                filled.staged.push((filled.extra[i].seq, stmts));
                // Both may be absent: still a `T | null` (the same field's type).
                let still = filled.extra[i].absent_if_null;
                match there {
                    // There and `undefined`: that is its value.
                    Some(there) if !still => {
                        let h = self.attr_coerce(h, p.attr_value, &note);
                        let prev = self.attr_coerce(prev, p.attr_value, &note);
                        (self.spread_if(there, h, prev, span), false)
                    }
                    _ => {
                        let over = self.nullish_exprs(h, prev, span);
                        match still {
                            true => (over, true),
                            false => (self.attr_coerce(over, p.attr_value, &note), false),
                        }
                    }
                }
            }
            None if maybe_absent => (h, true),
            _ => (self.attr_coerce(h, p.attr_value, &note), false),
        };
        filled.given.push((n.to_string(), given));
        let extra = Extra {
            name: n.to_string(),
            span,
            value,
            spread: spread.is_some(),
            seq,
            absent_if_null,
        };
        match earlier {
            Some(i) => filled.extra[i] = extra,
            None => filled.extra.push(extra),
        }
    }
}
