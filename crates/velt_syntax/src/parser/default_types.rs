//! The type of a parameter written with only a default, where TypeScript infers it from more than
//! the default's own words (`field_types` `stated_type`): from the parameters before it (`n =
//! k.length`, `b = a * 2`), a field of the class (`b = this.base`), and for a destructured
//! parameter from the defaults in its pattern (`{ digits = 2, unit = "" } = {}`, which is a
//! `{ digits?: number; unit?: string }`). Only what the written types tell for certain: anything
//! else needs `name: T = …`.

use super::field_types::{same_type, stated_type};
use super::types::or_undefined;
use crate::ast::*;

/// What a default can use.
pub(super) struct Known<'p> {
    /// The parameters before this one with their types.
    pub params: Vec<(&'p Ident, &'p TypeExpr)>,
    /// The other names bound before it, whose types are not known here.
    pub bound: Vec<&'p str>,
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
                None if self.bound.contains(&id.name.as_str()) => return None,
                None => constant(e)?,
            },
            ExprKind::Member {
                object,
                prop,
                optional: false,
            } => {
                return self
                    .member(object, prop, e)
                    .or_else(|| self.constant_member(e))
            }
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

    /// `Level.Info`, `Limits.max`: a member of something that is not a parameter.
    fn constant_member(&self, e: &Expr) -> Option<TypeExpr> {
        let kind = constant(e)?;
        let TypeExprKind::Query(path) = &kind else {
            return None;
        };
        let known = |n: &str| self.params.iter().any(|(p, _)| p.name == n);
        let own = known(&path[0].name) || self.bound.contains(&path[0].name.as_str());
        (!own).then_some(TypeExpr { kind, span: e.span })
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
            // One side a number and the other a constant: a number, whatever number that is.
            B::Sub | B::Mul | B::Div | B::Rem | B::Pow
                if [(l, r), (r, l)].into_iter().any(|(x, y)| {
                    self.type_of(x).is_some_and(|t| is(&t, "number"))
                        && (self.type_of(y))
                            .is_some_and(|t| matches!(t.kind, TypeExprKind::Query(_)))
                }) =>
            {
                name("number", e)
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
        if let PatternKind::Array { elems, rest: None } = &p.kind {
            return self.type_of_elements(elems, of, e);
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

    /// `[a = 1, b = 2] = []`: an array of the one type its defaults have, and the elements of the
    /// literal `of`. `[a, b] = [1, "x"]`, without defaults: a tuple of what `of` gives, as in
    /// TypeScript.
    fn type_of_elements(&self, elems: &[Pattern], of: &Expr, e: &Expr) -> Option<TypeExpr> {
        let plain = |p: &Pattern| !matches!(p.kind, PatternKind::Default { .. });
        if let ExprKind::Array(given) = &of.kind {
            if !elems.is_empty() && elems.iter().all(plain) && given.len() >= elems.len() {
                let types = given.iter().enumerate().map(|(i, x)| match elems.get(i) {
                    Some(p) => self.type_of_pattern(p, x),
                    None => self.type_of(x),
                });
                return Some(TypeExpr {
                    kind: TypeExprKind::Tuple {
                        elems: types.collect::<Option<_>>()?,
                        readonly: false,
                    },
                    span: e.span,
                });
            }
        }
        let mut values = vec![];
        for p in elems {
            let PatternKind::Default { value, .. } = &p.kind else {
                return None;
            };
            values.push(&**value);
        }
        match &of.kind {
            ExprKind::Array(given) => values.extend(given),
            ExprKind::NumArray(_) => {
                let t = self.type_of(of)?;
                let elem = self.same(values)?;
                return is(&elem, "number").then_some(TypeExpr { span: e.span, ..t });
            }
            _ => return None,
        }
        Some(TypeExpr {
            kind: TypeExprKind::Array(Box::new(self.same(values)?)),
            span: e.span,
        })
    }
}

/// The parameters of an arrow no context types, for callers that may leave out those with a
/// default (`{ m(x: number, s = "z") { … } }`): each untyped one the words of its default give a
/// type (`T | undefined` at calls, as for a written type), and one of a written `T | null` too.
/// `None` when there is none.
pub fn typed_by_defaults(params: &[ArrowParam]) -> Option<Vec<ArrowParam>> {
    let mut out = params.to_vec();
    let mut typed = vec![];
    for i in 0..out.len() {
        let (before, p) = out.split_at_mut(i);
        let p = &mut p[0];
        let Some(d) = (p.default.as_ref()).filter(|_| !p.optional && !p.rest) else {
            continue;
        };
        if let Some(t) = &p.ty {
            // Any other written type the parser has made optional (`check_param_defaults`).
            if super::param_patterns::has_null(t) {
                typed.push(i);
            }
            continue;
        }
        let known = Known::of_arrow(before);
        let found = match &p.pattern {
            Some(q) => known.type_of_pattern(q, d),
            None => known.type_of(d),
        };
        if let Some(t) = found {
            p.ty = Some(Box::new(placed(t, d)));
            typed.push(i);
        }
    }
    for &i in &typed {
        out[i].ty = out[i]
            .ty
            .take()
            .map(|t| Box::new(super::param_patterns::applied_in_callee(*t)));
    }
    (!typed.is_empty()).then_some(out)
}

impl<'p> Known<'p> {
    /// What a default after an arrow's parameters `before` can use.
    pub(super) fn of_arrow(before: &'p [ArrowParam]) -> Self {
        let mut known = Known {
            params: vec![],
            bound: vec![],
            class: None,
        };
        for b in before {
            match &b.ty {
                Some(t) if b.pattern.is_none() && !b.rest => known.params.push((&b.name, t)),
                _ => known.bind(&b.name, b.pattern.as_deref()),
            }
        }
        known
    }

    /// The names a parameter binds whose types are not known.
    pub(super) fn bind(&mut self, name: &'p Ident, pattern: Option<&'p Pattern>) {
        match pattern {
            Some(q) => super::param_patterns::pattern_names(q, &mut self.bound),
            None => self.bound.push(&name.name),
        }
    }
}

/// The type `t` of the parameter with default `e`, placed there. That of a constant stays at its
/// name, which tells it from a written `typeof` (`(LIMIT)` in parentheses too).
pub(super) fn placed(t: TypeExpr, e: &Expr) -> TypeExpr {
    match &t.kind {
        TypeExprKind::Query(_) => t,
        _ => TypeExpr { span: e.span, ..t },
    }
}

/// The type of a name (or a path of names) outside the parameter list: `typeof` it, without the
/// word, which the checker takes as the widened type a default gives (`resolve_query`).
fn constant(e: &Expr) -> Option<TypeExprKind> {
    fn path(e: &Expr, out: &mut Vec<Ident>) -> bool {
        match &e.kind {
            ExprKind::Ident(id) => {
                out.push(id.clone());
                id.name != "undefined"
            }
            ExprKind::Member {
                object,
                prop,
                optional: false,
            } if !prop.is_private_name() => {
                let ok = path(object, out);
                out.push(prop.clone());
                ok
            }
            _ => false,
        }
    }
    let mut names = vec![];
    let ok = path(e, &mut names);
    match names.as_slice() {
        [n] if matches!(n.name.as_str(), "NaN" | "Infinity") => Some(name("number", e)),
        _ => ok.then_some(TypeExprKind::Query(names)),
    }
}

/// The type of an arrow's parameter destructured by `pattern` that has only default `e` to say it
/// (`({ a = 1 } = {}) => …`), when its words tell.
pub fn destructured_default_type(pattern: &Pattern, e: &Expr) -> Option<TypeExpr> {
    let known = Known {
        params: vec![],
        bound: vec![],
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
