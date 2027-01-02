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
    /// given: (attribute index, `None` for a written attribute or whether the spread source
    /// has the field, for one it may lack). A later value of a name replaces an earlier one in its place, as in
    /// an object; an optional spread field that is absent keeps the earlier one.
    pub(super) fn push_extra(
        &mut self,
        p: &Provider,
        filled: &mut Filled,
        (n, span): (&str, Span),
        h: hir::Expr,
        (seq, spread): (usize, Option<Option<hir::Expr>>),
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
        let (spread, has) = match spread {
            Some(has) => (true, has),
            None => (false, None),
        };
        let h = self.attr_coerce(h, p.attr_value, &note);
        let (value, present) = match (earlier, has) {
            // `{ "client:load": false, ...o }` stays `false` while `o["client:load"]` is
            // absent: the earlier value, evaluated in its place, is the default.
            (Some(i), Some(has)) => {
                let prev = std::mem::replace(&mut filled.extra[i].value, self.error_expr(span));
                let mut stmts = vec![];
                let prev = match is_constant(&prev) {
                    true => prev,
                    false => self.moved_temp(prev, &mut stmts),
                };
                filled.staged.push((filled.extra[i].seq, stmts));
                let before = filled.extra[i].present.take();
                let present = before.map(|b| self.one_has(b, has.clone()));
                (self.spread_if(has, h, prev, span), present)
            }
            (_, has) => (h, has),
        };
        filled.given.push((n.to_string(), given));
        let extra = Extra {
            name: n.to_string(),
            span,
            value,
            spread,
            seq,
            present,
        };
        match earlier {
            Some(i) => filled.extra[i] = extra,
            None => filled.extra.push(extra),
        }
    }
}
