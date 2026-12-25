//! A setter's parameter written without a type (`set v(n) { … }`): it has the type of the getter
//! of the name, as in TypeScript. The getter is found once the class is parsed: the type it is
//! written with, or that of the field it returns (`get v() { return this.x; }`).

use crate::ast::{self, ExprKind, Method, StmtKind, TypeExpr, TypeExprKind};
use velt_common::Span;

use super::Parser;

/// The type of such a parameter until then: a name no source can spell.
const UNTYPED: &str = "<setter>";

/// Has this parameter the type [`untyped`] gave it?
fn is_untyped(ty: &TypeExpr) -> bool {
    matches!(&ty.kind, TypeExprKind::Named { path, .. } if path.len() == 1 && path[0].name == UNTYPED)
}

/// The type of a setter's parameter written without one, at `span`.
fn untyped(span: Span) -> TypeExpr {
    let name = ast::Ident {
        name: UNTYPED.into(),
        span,
    };
    TypeExpr {
        kind: TypeExprKind::Named {
            path: vec![name],
            args: vec![],
        },
        span,
    }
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

    /// Gives each setter of `methods` whose parameter has no type its getter's; `fields` are the
    /// those of the class, `class`.
    pub(super) fn type_setters(
        &mut self,
        methods: &mut [Method],
        fields: &[ast::Field],
        class: &str,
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
                None => returned_field(g, class).and_then(|f| {
                    let field = fields
                        .iter()
                        .find(|x| x.name.name == f && x.is_static == g.is_static && !x.optional);
                    field.map(|x| x.ty.clone())
                }),
            });
            let ty = ty.unwrap_or_else(|| {
                let what = match getter {
                    Some(_) => format!("write one on the getter `{name}`, whose type it has"),
                    None => format!("there is no getter `{name}` that would tell it"),
                };
                self.error(format!("the setter's parameter needs a type: {what}"), span);
                TypeExpr {
                    kind: TypeExprKind::Named {
                        path: vec![ast::Ident {
                            name: "any".into(),
                            span,
                        }],
                        args: vec![],
                    },
                    span,
                }
            });
            // At the parameter's name, which tells the formatter that none is written.
            methods[i].decl.sig.params[0].ty = TypeExpr { span, ..ty };
        }
    }
}

/// The `x` of a getter that is `return this.x;`, or `return C.x;` in the class `C` itself.
fn returned_field<'a>(getter: &'a Method, class: &str) -> Option<&'a str> {
    let [stmt] = getter.decl.body.stmts.as_slice() else {
        return None;
    };
    let StmtKind::Return(Some(value)) = &stmt.kind else {
        return None;
    };
    match &value.kind {
        ExprKind::Member {
            object,
            prop,
            optional: false,
        } => match &object.kind {
            ExprKind::This => Some(&prop.name),
            ExprKind::Ident(c) if getter.is_static && c.name == class => Some(&prop.name),
            _ => None,
        },
        _ => None,
    }
}
