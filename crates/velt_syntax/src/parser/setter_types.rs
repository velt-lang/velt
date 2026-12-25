//! A setter's parameter written without a type (`set v(n) { … }`): it has the type of the getter
//! of the name, as in TypeScript. The getter is found once the class is parsed: the type it is
//! written with, or that of the value it returns where the source alone tells it: a field
//! (`get v() { return this.x; }`), a literal, arithmetic, a comparison or a text made of these
//! (`get len() { return Math.hypot(this.x, this.y); }`).

use crate::ast::{
    self, BinaryOp, Expr, ExprKind, Method, StmtKind, TypeExpr, TypeExprKind, UnaryOp,
};
use velt_common::Span;

use super::field_types::{same_type, stated_type};
use super::Parser;

/// The type of such a parameter until then: a name no source can spell.
const UNTYPED: &str = "<setter>";

/// Has this parameter the type [`untyped`] gave it?
fn is_untyped(ty: &TypeExpr) -> bool {
    matches!(&ty.kind, TypeExprKind::Named { path, .. } if path.len() == 1 && path[0].name == UNTYPED)
}

/// The type of a setter's parameter written without one, at `span`.
fn untyped(span: Span) -> TypeExpr {
    plain(UNTYPED, span)
}

impl Parser<'_> {
    /// The type, until then, of the parameter `name` written without one where it is a setter's;
    /// not of one `marked` with `?` or `...`, or with a default.
    pub(super) fn bare_setter(
        &mut self,
        name: &ast::Ident,
        marked: bool,
        default: &Option<ast::Expr>,
    ) -> Option<TypeExpr> {
        let setter = std::mem::take(&mut self.setter_param);
        (setter && !marked && default.is_none()).then(|| untyped(name.span))
    }

    /// Gives each setter of `methods` whose parameter has no type its getter's; `fields` are
    /// those of the class, `class` its type and `None` for an `extend` block.
    pub(super) fn type_setters(
        &mut self,
        methods: &mut [Method],
        fields: &[ast::Field],
        class: Option<&TypeExpr>,
    ) {
        for i in 0..methods.len() {
            let set = &methods[i];
            let Some(param) = set.decl.sig.params.first().filter(|p| is_untyped(&p.ty)) else {
                continue;
            };
            let name = &set.decl.sig.name.name;
            let (getter, span) = (
                methods.iter().find(|g| {
                    g.is_getter && g.is_static == set.is_static && g.decl.sig.name.name == *name
                }),
                param.name.span,
            );
            let ty = getter.and_then(|g| match &g.decl.sig.ret {
                Some(ty) => Some(ty.clone()),
                None => {
                    let of = Class {
                        ty: class,
                        fields,
                        is_static: g.is_static,
                    };
                    returned(g).and_then(|e| of.type_of(e))
                }
            });
            let ty = ty.unwrap_or_else(|| {
                let what = match getter {
                    Some(_) => format!("write one on the getter `{name}`, whose type it has"),
                    None => format!("there is no getter `{name}` that would tell it"),
                };
                self.error(format!("the setter's parameter needs a type: {what}"), span);
                plain("any", span)
            });
            // At the parameter's name, which tells the formatter that none is written.
            methods[i].decl.sig.params[0].ty = TypeExpr { span, ..ty };
        }
    }
}

/// The `e` of a getter that is `return e;`.
fn returned(getter: &Method) -> Option<&Expr> {
    match getter.decl.body.stmts.as_slice() {
        [ast::Stmt {
            kind: StmtKind::Return(value),
            ..
        }] => value.as_ref(),
        _ => None,
    }
}

/// The class a getter is in, for the types of what it reads.
struct Class<'a> {
    ty: Option<&'a TypeExpr>,
    fields: &'a [ast::Field],
    is_static: bool,
}

impl Class<'_> {
    /// The type of `e` where the source alone tells it (module docs).
    fn type_of(&self, e: &Expr) -> Option<TypeExpr> {
        let named = |name: &str| plain(name, e.span);
        match &e.kind {
            ExprKind::Paren(inner) => self.type_of(inner),
            ExprKind::Member {
                object,
                prop,
                optional: false,
            } => self.field(object, &prop.name),
            ExprKind::Unary {
                op: UnaryOp::Not, ..
            } => Some(named("boolean")),
            ExprKind::Unary {
                op: UnaryOp::Neg | UnaryOp::Plus,
                expr,
            } => self.type_of(expr).filter(is_number),
            ExprKind::Binary { op, lhs, rhs } => self.binary(*op, lhs, rhs).map(named),
            // `c ? "a" : "b"` is one of the two, not any `string`.
            ExprKind::Cond { then, els, .. } if !is_literal(then) && !is_literal(els) => {
                let (then, els) = (self.type_of(then)?, self.type_of(els)?);
                same_type(&then, &els).then_some(then)
            }
            // Every function of `Math` gives a number.
            ExprKind::Call { callee, .. } => match &callee.kind {
                ExprKind::Member { object, .. } if is_name(object, "Math") => Some(named("number")),
                _ => None,
            },
            _ => stated_type(e),
        }
    }

    /// The type of the field `name` of `object`, when that is `this`, or the class in a static
    /// getter. `Math`'s are numbers.
    fn field(&self, object: &Expr, name: &str) -> Option<TypeExpr> {
        let own =
            matches!(object.kind, ExprKind::This) || (self.is_static && self.is_named(object));
        if is_name(object, "Math") {
            return Some(plain("number", object.span));
        }
        if !own {
            return None;
        }
        (self.fields.iter())
            .find(|f| f.name.name == name && f.is_static == self.is_static && !f.optional)
            .and_then(|f| self.type_of_field(f))
    }

    /// The written type of field `f`. One without has the type its initializer is checked to have,
    /// which only `C["x"]` names here, and for a static field nothing.
    fn type_of_field(&self, f: &ast::Field) -> Option<TypeExpr> {
        let inferred = f
            .default
            .as_ref()
            .is_some_and(|d| match (&f.ty.kind, &d.kind) {
                (TypeExprKind::Query(path), _) => path.is_empty(),
                // `new Map([["a", 1]])`: its type arguments come from what it is given.
                (TypeExprKind::Named { args, .. }, ExprKind::New { class, .. }) => {
                    args.is_empty() && class.span == f.ty.span
                }
                _ => false,
            });
        if !inferred {
            return Some(f.ty.clone());
        }
        let key = TypeExpr {
            kind: TypeExprKind::Literal(ast::SignedLit {
                lit: ast::Lit::Str(f.name.name.clone()),
                negative: false,
            }),
            span: f.name.span,
        };
        Some(TypeExpr {
            kind: TypeExprKind::Indexed {
                object: Box::new(self.ty.filter(|_| !f.is_static)?.clone()),
                key: Box::new(key),
            },
            span: f.name.span,
        })
    }

    fn is_named(&self, e: &Expr) -> bool {
        matches!(self.ty.map(|t| &t.kind), Some(TypeExprKind::Named { path, .. })
            if is_name(e, &path[0].name))
    }

    /// The name of the type of `lhs op rhs`.
    fn binary(&self, op: BinaryOp, lhs: &Expr, rhs: &Expr) -> Option<&'static str> {
        use BinaryOp as B;
        match op {
            B::Lt | B::LtEq | B::Gt | B::GtEq | B::Eq | B::NotEq | B::StrictEq | B::StrictNotEq => {
                return Some("boolean");
            }
            B::Add | B::Sub | B::Mul | B::Div | B::Rem | B::Pow => {}
            _ => return None,
        }
        let (l, r) = (self.type_of(lhs), self.type_of(rhs));
        let text = |t: &Option<TypeExpr>| t.as_ref().is_some_and(|t| is_type(t, "string"));
        if op == B::Add && (text(&l) || text(&r)) {
            return Some("string");
        }
        (is_number(&l?) && is_number(&r?)).then_some("number")
    }
}

/// The type `name`.
fn plain(name: &str, span: Span) -> TypeExpr {
    TypeExpr {
        kind: TypeExprKind::Named {
            path: vec![ast::Ident {
                name: name.into(),
                span,
            }],
            args: vec![],
        },
        span,
    }
}

fn is_literal(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Paren(inner) | ExprKind::Unary { expr: inner, .. } => is_literal(inner),
        _ => matches!(e.kind, ExprKind::Lit(_) | ExprKind::Template { .. }),
    }
}

fn is_number(t: &TypeExpr) -> bool {
    is_type(t, "number")
}

fn is_type(t: &TypeExpr, name: &str) -> bool {
    matches!(&t.kind, TypeExprKind::Named { path, args }
        if args.is_empty() && path.len() == 1 && path[0].name == name)
}

fn is_name(e: &Expr, name: &str) -> bool {
    matches!(&e.kind, ExprKind::Ident(i) if i.name == name)
}
