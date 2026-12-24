//! The type of a parameter written with only a default, where TypeScript infers it from more than
//! the default's own words (`field_types` `stated_type`): from the parameters before it (`n =
//! k.length`, `b = a * 2`), a field of the class (`b = this.base`), and for a destructured
//! parameter from the defaults in its pattern (`{ digits = 2, unit = "" } = {}`, which is a
//! `{ digits?: number; unit?: string }`), or a constant (`base = BASE`), whose type is a type query
//! without `typeof` before it: sema widens that one (`type_queries`). Only what the written types tell for certain: anything
//! else needs `name: T = …`.

use super::field_types::{same_type, stated_type};
use super::types::or_undefined;
use crate::ast::*;

/// What a default can use.
pub(super) struct Known<'p> {
    /// The parameters before this one with their types.
    pub params: Vec<(&'p Ident, &'p TypeExpr)>,
    /// The names the other parameters before it bind (without a type, in a pattern, a rest one).
    pub untyped: Vec<&'p str>,
    /// The class whose method or constructor this is (`this` is an instance of it).
    pub class: Option<&'p TypeExpr>,
}

impl Known<'_> {
    /// The type of default `e`.
    pub(super) fn type_of(&self, e: &Expr) -> Option<TypeExpr> {
        if let Some(t) = stated_type(e) {
            return Some(t);
        }
        let kind = match &e.kind {
            ExprKind::Paren(x) => return self.type_of(x),
            ExprKind::Ident(id) => match self.params.iter().find(|(n, _)| n.name == id.name) {
                Some((_, t)) => (*t).clone().kind,
                None if self.untyped.contains(&id.name.as_str()) => return None,
                None => TypeExprKind::Query(vec![id.clone()]),
            },
            ExprKind::Member {
                object,
                prop,
                optional: false,
            } => return self.member(object, prop, e),
            ExprKind::Unary { op, expr } => match op {
                UnaryOp::Not => name("boolean", e),
                UnaryOp::Neg if is(&self.type_of(expr)?, "number") => name("number", e),
                UnaryOp::Plus => name("number", e),
                _ => return None,
            },
            ExprKind::Binary { op, lhs, rhs } => self.binary(*op, lhs, rhs, e)?,
            ExprKind::Cond { then, els, .. } => self.same([&**then, &**els])?.kind,
            ExprKind::Array(elems) => TypeExprKind::Array(Box::new(self.same(elems.iter())?)),
            ExprKind::Object(props) => {
                let field = |p: &ObjectProp| match p {
                    ObjectProp::KeyValue(k, v) => Some(field(k, self.type_of(v)?, false)),
                    ObjectProp::Shorthand(id) => {
                        let (_, t) = self.params.iter().find(|(n, _)| n.name == id.name)?;
                        Some(field(id, (*t).clone(), false))
                    }
                    _ => None,
                };
                TypeExprKind::Object(props.iter().map(field).collect::<Option<_>>()?)
            }
            _ => return None,
        };
        Some(TypeExpr { kind, span: e.span })
    }

    /// `x.length` of a string or an array, and `this.f` of a field of the class.
    fn member(&self, object: &Expr, prop: &Ident, e: &Expr) -> Option<TypeExpr> {
        let kind = match &object.kind {
            ExprKind::This if !prop.is_private_name() => TypeExprKind::Indexed {
                object: Box::new(self.class?.clone()),
                key: Box::new(TypeExpr {
                    kind: TypeExprKind::Literal(SignedLit {
                        lit: Lit::Str(prop.name.clone()),
                        negative: false,
                    }),
                    span: prop.span,
                }),
            },
            _ if prop.name == "length" => {
                let of = self.type_of(object)?;
                (is(&of, "string") || matches!(of.kind, TypeExprKind::Array(_)))
                    .then(|| name("number", e))?
            }
            _ => return None,
        };
        Some(TypeExpr { kind, span: e.span })
    }

    fn binary(&self, op: BinaryOp, l: &Expr, r: &Expr, e: &Expr) -> Option<TypeExprKind> {
        use BinaryOp as B;
        Some(match op {
            B::Eq | B::NotEq | B::StrictEq | B::StrictNotEq => name("boolean", e),
            B::Lt | B::LtEq | B::Gt | B::GtEq | B::In => name("boolean", e),
            B::And | B::Or | B::Nullish => self.same([l, r])?.kind,
            // A string on either side makes a string of anything.
            B::Add
                if [l, r]
                    .into_iter()
                    .any(|x| self.type_of(x).is_some_and(|t| is(&t, "string"))) =>
            {
                name("string", e)
            }
            _ => match self.same([l, r])? {
                t if is(&t, "number") => t.kind,
                _ => return None,
            },
        })
    }

    /// The one type all of `es` have.
    fn same<'e>(&self, es: impl IntoIterator<Item = &'e Expr>) -> Option<TypeExpr> {
        let mut es = es.into_iter();
        let first = self.type_of(es.next()?)?;
        (es.all(|x| self.type_of(x).is_some_and(|t| same_type(&t, &first)))).then_some(first)
    }

    /// The type of a parameter destructured by `p` with default `e`: the fields the object literal
    /// `e` gives, and an optional one for each name of the pattern with a default of its own.
    pub(super) fn type_of_pattern(&self, p: &Pattern, e: &Expr) -> Option<TypeExpr> {
        let mut of = e;
        while let ExprKind::Paren(x) = &of.kind {
            of = x;
        }
        let (PatternKind::Object { fields, rest: None }, ExprKind::Object(_)) = (&p.kind, &of.kind)
        else {
            return self.type_of(e);
        };
        let TypeExprKind::Object(mut out) = self.type_of(of)?.kind else {
            return None;
        };
        for (key, q) in fields {
            let given = out.iter_mut().find(|f| f.name.name == key.name);
            let PatternKind::Default { pattern, value } = &q.kind else {
                // Without a default of its own the literal must give it.
                given?;
                continue;
            };
            if let Some(f) = given {
                if !f.optional {
                    f.optional = true;
                    f.ty = or_undefined(f.ty.clone());
                }
                continue;
            }
            out.push(field(key, self.type_of_pattern(pattern, value)?, true));
        }
        Some(TypeExpr {
            kind: TypeExprKind::Object(out),
            span: e.span,
        })
    }
}

/// The type of an arrow's parameter destructured by `pattern` that has only default `e` to say it
/// (`({ a = 1 } = {}) => …`), when its words tell.
pub fn destructured_default_type(pattern: &Pattern, e: &Expr) -> Option<TypeExpr> {
    let known = Known {
        params: vec![],
        untyped: vec![],
        class: None,
    };
    known.type_of_pattern(pattern, e)
}

fn name(n: &str, e: &Expr) -> TypeExprKind {
    TypeExprKind::Named {
        path: vec![Ident {
            name: n.to_string(),
            span: e.span,
        }],
        args: vec![],
    }
}

/// Is `t` the type named `n`?
fn is(t: &TypeExpr, n: &str) -> bool {
    matches!(&t.kind, TypeExprKind::Named { path, args }
        if args.is_empty() && path.len() == 1 && path[0].name == n)
}

fn field(key: &Ident, ty: TypeExpr, optional: bool) -> ObjectTypeField {
    ObjectTypeField {
        name: key.clone(),
        span: key.span,
        ty: if optional { or_undefined(ty) } else { ty },
        optional,
        readonly: false,
        accessors: vec![],
    }
}
