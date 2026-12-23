//! Expressions that take an expected `any` as it is, told from how they are written: a value that
//! is an `any` in one of their branches stays one, and a `null` takes any value later.

use velt_syntax::ast;

/// Is `e` a conditional, `&&`, `||` or `??`, whose value that is an `any` stays one where an
/// `any` is expected (`any_join`)?
fn joins_any(e: &ast::Expr) -> bool {
    match &e.kind {
        ast::ExprKind::Paren(inner) => joins_any(inner),
        ast::ExprKind::Cond { .. } => true,
        ast::ExprKind::Binary { op, .. } => matches!(
            op,
            ast::BinaryOp::And | ast::BinaryOp::Or | ast::BinaryOp::Nullish
        ),
        _ => false,
    }
}

/// Is `e` the literal `null` or `undefined`, or an array literal of only those (`[[null], null]`)?
pub(super) fn is_nothing(e: &ast::Expr) -> bool {
    match &e.kind {
        ast::ExprKind::Paren(inner) => is_nothing(inner),
        ast::ExprKind::Lit(ast::Lit::Null | ast::Lit::Undefined) => true,
        ast::ExprKind::Array(xs) => !xs.is_empty() && xs.iter().all(is_nothing),
        _ => false,
    }
}

/// Is `e` a [`joins_any`] expression, or a literal holding or spreading one?
pub(super) fn holds_join(e: &ast::Expr) -> bool {
    match &e.kind {
        _ if joins_any(e) => true,
        ast::ExprKind::Paren(x) | ast::ExprKind::Spread(x) => holds_join(x),
        ast::ExprKind::Array(xs) => xs.iter().any(holds_join),
        ast::ExprKind::Object(props) => props.iter().any(|p| match p {
            ast::ObjectProp::KeyValue(_, v) | ast::ObjectProp::Spread(v) => holds_join(v),
            _ => false,
        }),
        _ => false,
    }
}

/// Does the field value `e` of an object literal converted to an `any` take the `any` as its
/// expected type: the literal `null` or `undefined` (in parentheses or not; the field takes any
/// value later), a conditional, `&&`, `||` or `??`
/// (whose `any` value stays one), or an object or array literal holding or spreading one?
pub(super) fn dynamic_hinted(e: &ast::Expr) -> bool {
    match &e.kind {
        ast::ExprKind::Paren(inner) => dynamic_hinted(inner),
        ast::ExprKind::Lit(ast::Lit::Null | ast::Lit::Undefined) => true,
        _ if joins_any(e) => true,
        ast::ExprKind::Array(xs) => xs.iter().any(dynamic_hinted),
        ast::ExprKind::Spread(x) => dynamic_hinted(x),
        ast::ExprKind::Object(props) => props.iter().any(|p| match p {
            ast::ObjectProp::KeyValue(_, v) | ast::ObjectProp::Spread(v) => dynamic_hinted(v),
            _ => false,
        }),
        _ => false,
    }
}
