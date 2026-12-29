//! A replacer's rest parameter (`s.replace(re, (m, ...args) => …)`, regex_args.rs): JavaScript's
//! arguments from its place on, as std's `replacerArgs` lists them for any number of groups: the
//! groups (`undefined` for one that took no part), the offset, the string, and the named groups
//! when the regex names any. TypeScript takes any type of array for it, as the replacer's
//! arguments are `any` there. An array of a type that can't hold them (`...args: string[]`, which
//! always has the offset, a number) would stop the program where it is read: it is an error, which
//! names a type that holds them.

use velt_common::{Diagnostic, Span};
use velt_syntax::ast::{self, ExprKind as E};

use super::regex_args::{call_method, expr, ident_expr, regex_literal, MATCH, SUBJECT};
use crate::body::FnCx;
use crate::hir::{Nothing, TyId, TyKind};

impl FnCx<'_, '_> {
    /// The arguments from argument `from` on (module docs), as the array a rest parameter of the
    /// written type `ty` holds, for the regex `re`.
    pub(super) fn replacer_rest(
        &mut self,
        from: usize,
        ty: Option<&ast::TypeExpr>,
        re: &ast::Expr,
        span: Span,
    ) -> ast::Expr {
        let list = replacer_rest_list(from, span);
        let Some(ty) = ty else {
            return list;
        };
        let mark = self.cx.diags.len();
        let t = self.resolve(ty);
        // The declaration reports what the type itself has wrong.
        self.cx.diags.truncate(mark);
        self.check_replacer_rest(t, from, re, ty.span);
        let kind = E::Cast {
            expr: Box::new(list),
            ty: Box::new(ty.clone()),
        };
        expr(kind, span)
    }

    /// Reports the rest parameter type `t` when it can't hold the arguments from argument `from`
    /// on (module docs).
    pub(super) fn check_replacer_rest(&mut self, t: TyId, from: usize, re: &ast::Expr, span: Span) {
        let Some(elem) = self.cx.ty.array_elem(t) else {
            return;
        };
        let (str_, f64_) = (self.cx.ty.str_, self.cx.ty.f64);
        let source = regex_literal(re).map(|(s, _)| s);
        let mut lacks = vec![];
        for (kind, needed) in [
            (Some(str_), true),
            (Some(f64_), true),
            (None, source.is_none_or(|s| may_skip_group(s, from))),
        ] {
            if needed && !self.holds_arg(elem, kind) {
                lacks.push(kind);
            }
        }
        let named = source.is_some_and(|s| s.contains("(?<") && names_group(s));
        if lacks.is_empty() && !(named && !self.holds_anything(elem)) {
            return;
        }
        let shown = self.cx.display(t);
        let fits = if named {
            "`any[]`"
        } else {
            "`any[]` or `(string | number | undefined)[]`"
        };
        self.cx.error(
            Diagnostic::error(
                format!("this rest parameter can't hold a replacer's arguments as `{shown}`"),
                span,
            )
            .with_note(
                "JavaScript passes the match, each group (`undefined` for one that took no \
                 part), the offset (a number), the string, and an object of the named groups when \
                 the regex names any",
            )
            .with_note(format!("write {fits}")),
        );
    }

    fn holds_anything(&self, t: TyId) -> bool {
        self.cx.dynamic(t).is_some()
    }

    /// Can a value of type `t` be the primitive `kind` (`None`: `undefined`)?
    fn holds_arg(&mut self, t: TyId, kind: Option<TyId>) -> bool {
        if self.holds_anything(t) || kind == Some(t) {
            return true;
        }
        if let TyKind::Option(inner, nothing) = self.cx.ty.kind(t).clone() {
            return match kind {
                None => nothing != Nothing::Null,
                Some(_) => self.holds_arg(inner, kind),
            };
        }
        (self.cx.union_members(t)).is_some_and(|ms| ms.into_iter().any(|m| self.holds_arg(m, kind)))
    }
}

/// `<match>.replacerArgs(from, <subject>)`.
pub(super) fn replacer_rest_list(from: usize, span: Span) -> ast::Expr {
    let from = E::Lit(ast::Lit::Int {
        value: velt_common::U128::new(from as u128),
        suffix: None,
    });
    let args = vec![expr(from, span), ident_expr(SUBJECT, span)];
    call_method(ident_expr(MATCH, span), "replacerArgs", args, span)
}

/// May a group of the pattern `source` numbered `from` or higher take no part in a match? One that
/// may be left out (`(a)?`, `(a)*`, `(a){0,2}`) or stands in an alternative may; without the text
/// of either in the pattern none does.
fn may_skip_group(source: &str, from: usize) -> bool {
    let groups = super::regex_args::capture_groups(source);
    groups >= from.max(1)
        && (source.contains('|')
            || [")?", ")*", "){0"].iter().any(|s| source.contains(s))
            || source.contains("(?!")
            || source.contains("(?<!"))
}

/// Does `source` name a group (`(?<x>…)`), not only look behind?
fn names_group(source: &str) -> bool {
    (source.match_indices("(?<")).any(|(i, _)| !source[i + 3..].starts_with(['=', '!']))
}

#[cfg(test)]
mod tests {
    use super::{may_skip_group, names_group};

    #[test]
    fn groups_that_may_take_no_part() {
        assert!(!may_skip_group("(a)(b)", 1));
        assert!(may_skip_group("(a)(b)?", 1));
        assert!(may_skip_group("(a)|(b)", 2));
        assert!(!may_skip_group("(a)?", 2));
        assert!(!may_skip_group("a|b", 1));
    }

    #[test]
    fn named_groups() {
        assert!(names_group("(?<x>a)"));
        assert!(!names_group("(?<=a)(b)"));
    }
}
