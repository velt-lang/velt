//! `v == 1` of a union that may hold the text `"1"`. The comparison narrows, `v` is a number where it holds, so
//! the text is no match, as for `===`; in JavaScript it is one (#1439). Said as a warning, where a value of
//! another member could be equal.

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use super::super::type_tests::LitEq;
use crate::body::narrow::literal_of;
use crate::body::switch::cases::source_text;
use crate::body::FnCx;
use crate::hir::{self, ExprKind as H, LitValue, TyId};

/// A primitive of JavaScript's.
#[derive(Clone, PartialEq)]
enum Value {
    Number(f64),
    Text(String),
    Bool(bool),
}

impl FnCx<'_, '_> {
    /// [`Self::literal_eq`] of the operands `of`, with the warning for a `==` (module docs).
    pub(in crate::body::expr) fn compared_literal(
        &mut self,
        of: (&ast::Expr, &ast::Expr),
        negate: bool,
        strict: bool,
        span: Span,
    ) -> Option<LitEq> {
        let made = self.literal_eq(of.0, of.1, negate, span)?;
        let (false, LitEq::Done(test)) = (strict, &made) else {
            return Some(made);
        };
        let (other, lit) = match (literal_of(of.0), literal_of(of.1)) {
            (Some(l), _) => (of.1, l),
            (None, l) => (of.0, l?),
        };
        let equal = tested(test).and_then(|t| self.equal_to_other_kind(t, &value(&lit)?));
        if let Some(equal) = equal {
            let (v, op) = (source_text(other), if negate { "!=" } else { "==" });
            let (lit, kind) = (shown(&value(&lit)?), kind(&value(&lit)?));
            let (here, there) = if negate {
                ("true", "false")
            } else {
                ("false", "true")
            };
            let msg = format!(
                "`{v} {op} {lit}` is {here} where `{v}` holds {}, and {there} in JavaScript",
                shown(&equal)
            );
            let note = format!(
                "where they are equal `{v}` is a {kind}: write `{op}=` if that is meant, or convert `{v}` first"
            );
            let seen = (self.cx.all_diags())
                .any(|d| d.message == msg && d.labels.first().map(|l| l.span) == Some(span));
            if !seen {
                self.cx
                    .error(Diagnostic::warning(msg, span).with_note(note));
            }
        }
        Some(made)
    }

    /// A value of another kind than `lit` that a member of union `t` has and that JavaScript's `==` takes as
    /// equal to it.
    fn equal_to_other_kind(&mut self, t: TyId, lit: &Value) -> Option<Value> {
        let t = self.cx.ty.core(t).unwrap_or(t);
        let n = number(lit)?;
        let members = self.cx.union_members(t)?;
        members.into_iter().find_map(|m| {
            let of_type = match self.cx.lit_value(m) {
                Some(LitValue::Str(s)) => Value::Text(s),
                Some(LitValue::Int(_, i)) => Value::Number(i as f64),
                Some(LitValue::Float(_, bits)) => Value::Number(f64::from_bits(bits)),
                Some(LitValue::Bool(b)) => Value::Bool(b),
                None if self.cx.ty.is_numeric(m) => Value::Number(n),
                None if m == self.cx.ty.str_ => Value::Text(match lit {
                    Value::Text(s) => s.clone(),
                    _ => n.to_string(),
                }),
                None if m == self.cx.ty.bool_ => Value::Bool(n == 1.0),
                None => return None,
            };
            let apart = std::mem::discriminant(&of_type) != std::mem::discriminant(lit);
            (apart && number(&of_type) == Some(n)).then_some(of_type)
        })
    }
}

/// The type of the union that a test of one against a literal looks at.
fn tested(test: &hir::Expr) -> Option<TyId> {
    match &test.kind {
        H::Unary { expr, .. } => tested(expr),
        H::Match { scrutinee, .. } => Some(scrutinee.ty),
        _ => None,
    }
}

fn value(l: &ast::SignedLit) -> Option<Value> {
    let signed = |n: f64| Value::Number(if l.negative { -n } else { n });
    match &l.lit {
        ast::Lit::Int { value, .. } => Some(signed(value.get() as f64)),
        ast::Lit::Float { value, .. } => Some(signed(*value)),
        ast::Lit::Str(s) => Some(Value::Text(s.clone())),
        ast::Lit::Bool(b) => Some(Value::Bool(*b)),
        ast::Lit::Null | ast::Lit::Undefined => None,
    }
}

/// The number JavaScript's `==` makes of `v`, if it is one. (Of a text, a decimal number: one written in
/// another way is not worth a word here.)
fn number(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => Some(*n),
        Value::Bool(b) => Some(f64::from(u8::from(*b))),
        Value::Text(s) if s.trim().is_empty() => Some(0.0),
        Value::Text(s) => {
            let s = s.trim();
            let digits = s.chars().all(|c| c.is_ascii_digit() || "+-.eE".contains(c));
            s.parse().ok().filter(|_| digits)
        }
    }
}

fn kind(v: &Value) -> &'static str {
    match v {
        Value::Number(_) => "number",
        Value::Text(_) => "string",
        Value::Bool(_) => "boolean",
    }
}

fn shown(v: &Value) -> String {
    match v {
        Value::Number(n) => n.to_string(),
        Value::Text(s) => format!("{s:?}"),
        Value::Bool(b) => b.to_string(),
    }
}
