//! The component value handed to the runtime. A named function is passed as an adapter closure
//! `(props) => Name(props)` (or `Name()` when it takes no props): a function value borrows its
//! argument, while a component may take ownership of its props (move `props.children`) or be
//! `async` (async functions own their arguments). The adapter's argument is a soft move: where
//! `Name` takes ownership, the adapter passes another reference to the props (a share: their
//! objects and elements are not copied, a pending async element included); where it borrows,
//! it passes them as they are. Any other function value is passed as it is (shared where its
//! variable is used again).

use velt_syntax::ast;

use super::component::{synthetic, ComponentFn};
use crate::body::places::is_place;
use crate::body::FnCx;
use crate::hir::{self, ExprKind as H, TyId};

/// Parameter name of the adapter closure.
const PROPS_PARAM: &str = "props";
/// And of what the runtime gives beside them.
const SECOND_PARAM: &str = "out";
/// The adapter's own variable for its props.
const HELD_PROPS: &str = "<JSX props>";

impl FnCx<'_, '_> {
    /// The component as a value of the runtime's component type `expected`; `None` after a
    /// reported mismatch.
    pub(super) fn component_value(
        &mut self,
        func: ComponentFn,
        expected: TyId,
        el: &ast::JsxElement,
        tag: &str,
    ) -> Option<hir::Expr> {
        match func {
            ComponentFn::Named {
                callee,
                takes_props,
                takes_out,
            } => Some(self.adapter(&callee, (takes_props, takes_out), expected, el)),
            ComponentFn::Value(v) => match self.try_coerce(v, expected) {
                Ok(v) => {
                    // A runtime that keeps the component owns it: a variable still used
                    // afterwards passes a copy (JS shares the function).
                    if is_place(&v) {
                        self.f.soft_moves.push(v.span);
                    }
                    Some(v)
                }
                Err(v) => {
                    let (f, e) = (self.cx.display(v.ty), self.cx.display(expected));
                    let why = format!(
                        "its type `{f}` is not assignable to `{e}`, the component type of the JSX provider"
                    );
                    self.not_component(tag, v.span, why);
                    None
                }
            },
        }
    }

    /// `(props) => Name(props)` typed `expected`, or `(props, out) => Name(props, out)`.
    fn adapter(
        &mut self,
        callee: &ast::Expr,
        (takes_props, takes_out): (bool, bool),
        expected: TyId,
        el: &ast::JsxElement,
    ) -> hir::Expr {
        let span = callee.span;
        // The argument has the element's span, so it is the only place the soft move names.
        let arg_span = el.span;
        let mut args = if takes_props {
            let name = match takes_out {
                true => HELD_PROPS,
                false => PROPS_PARAM,
            };
            vec![super::write::ident(name, arg_span)]
        } else {
            vec![]
        };
        let name = |name: &str| ast::ArrowParam {
            name: ast::Ident {
                name: name.to_string(),
                span,
            },
            pattern: None,
            ty: None,
            default: None,
            optional: false,
            rest: false,
        };
        let mut params = vec![name(PROPS_PARAM)];
        if takes_out {
            params.push(name(SECOND_PARAM));
            args.push(super::write::ident(SECOND_PARAM, span));
        }
        let call = ast::ExprKind::Call {
            callee: Box::new(callee.clone()),
            // (Those written at the tag, `<C<T> … />`; the props say the others.)
            type_args: el.type_args.clone(),
            args,
            optional: false,
        };
        let call = synthetic(call, span);
        let body = match takes_props && takes_out {
            true => held_props(call, span),
            false => ast::ArrowBody::Expr(Box::new(call)),
        };
        let arrow = ast::ExprKind::Arrow {
            type_params: vec![].into(),
            params: params.into(),
            ret: None,
            throws: None,
            body,
            is_async: false,
        };
        let h = self.closure(&synthetic(arrow, span), Some(expected), false);
        if let (H::Closure(c), true) = (&h.kind, takes_props) {
            self.cx.fn_info_mut(*c).soft_moves.push(arg_span);
        }
        h
    }
}

/// `{ const own = props; return call; }`: for all their types say, a function value's `props` and `out`
/// may be one object, which a call that changes `out` would refuse (`ownership/exclusive`). What is
/// held in a variable is shared.
fn held_props(call: ast::Expr, span: velt_common::Span) -> ast::ArrowBody {
    let name = HELD_PROPS.to_string();
    let own = ast::VarDecl {
        kind: ast::VarKind::Const,
        pattern: ast::Pattern {
            id: ast::NodeId(u32::MAX),
            kind: ast::PatternKind::Ident(ast::Ident { name, span }),
            span,
        },
        ty: None,
        init: Some(super::write::ident(PROPS_PARAM, span)),
        span,
        c_const: false,
        c_global: None,
    };
    let kinds = [
        ast::StmtKind::Var(Box::new(own)),
        ast::StmtKind::Return(Some(call)),
    ];
    let stmts = kinds.map(|kind| ast::Stmt { kind, span }).into();
    ast::ArrowBody::Block(Box::new(ast::Block { stmts, span }))
}
