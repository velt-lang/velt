//! An object literal with a getter or setter whose key is known only at run time (`{ get [key]()
//! { … } }`, #6005). TypeScript gives it a string index signature; here it is a dynamic value, a
//! proxy of a record with the accessors beside it (std/lang/hooks/proxy_literal.velt), which the
//! literal is written as calls for:
//!
//! ```text
//! { a: 1, get [k]() { return x; }, ...o }
//! new LiteralObject().value("a", 1).getter(k, () => { return x; }).spread(o).done()
//! ```
//!
//! The loader loads `Proxy` for a module with such an accessor (`velt_loader`'s `globals`).

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use super::callback::synth;
use super::iface_object::{is_accessor, written, Written};
use super::literal_this::takes_this;
use super::record_literal::computed_entry;
use crate::body::{FnCx, Want};
use crate::hir::{self, TyId, TyKind};

const MESSAGE: &str = "a getter or setter with a key known only at run time";

/// The accessor of `p` whose key is an expression, `...computedKey(key, objectGet(…))`.
fn expression_key(p: &ast::ObjectProp) -> Option<(&ast::Expr, &ast::Expr)> {
    let ast::ObjectProp::Spread(e) = p else {
        return None;
    };
    computed_entry(e).filter(|(_, v)| !matches!(written(Some(v)), Written::Value(_)))
}

impl FnCx<'_, '_> {
    /// Where the first accessor of `props` is whose key the compiler doesn't know: an expression,
    /// or a `[key]` that names a local, a parameter or a variable computed at run time.
    fn run_time_accessor(&self, props: &[ast::ObjectProp]) -> Option<Span> {
        props.iter().find_map(|p| {
            if let Some((key, _)) = expression_key(p) {
                return Some(key.span);
            }
            is_accessor(p)?;
            let ast::ObjectProp::KeyValue(k, _) = p else {
                return None;
            };
            (!self.known_key(k)).then_some(k.span)
        })
    }

    /// Does the compiler know the key `k`: a name, or `[KEY]` of a constant or an enum member?
    fn known_key(&self, k: &ast::Ident) -> bool {
        let root = k.name.trim_matches(['[', ']']).split('.').next();
        !crate::symbols::is_computed_key(k)
            || !root.is_some_and(|r| self.local_hides(r))
                && self.cx.resolve_key(self.module, k).is_ok()
    }

    /// A literal with such an accessor where `exp` is expected (module docs); `None` for a
    /// literal without one.
    pub(super) fn run_time_accessor_literal(
        &mut self,
        props: &[ast::ObjectProp],
        exp: Option<TyId>,
        span: Span,
    ) -> Option<hir::Expr> {
        let at = self.run_time_accessor(props)?;
        let target = self.hint(exp).filter(|t| *t != self.cx.ty.error);
        let dynamic = |cx: &Self, t: TyId| cx.cx.dynamic(t).is_some();
        let record = target.and_then(|t| self.record_args(t));
        let fits = match (target, record) {
            (None, _) => true,
            (Some(_), Some((k, v))) => k == self.cx.ty.str_ && dynamic(self, v),
            (Some(t), None) => dynamic(self, t) || matches!(self.cx.ty.kind(t), TyKind::Param(_)),
        };
        if !fits {
            let shown = target.map_or(String::new(), |t| self.cx.display(t));
            self.cx.error(
                Diagnostic::error(
                    format!("{MESSAGE} is not supported yet where a `{shown}` is expected"),
                    at,
                )
                .with_note("the object is a `Record<string, any>`: write that type, or `any`"),
            );
            return Some(self.error_expr(span));
        }
        if self.proto_key(props) {
            return Some(self.error_expr(span));
        }
        if !self.uses_proxy() {
            self.cx.error(
                Diagnostic::error(format!("{MESSAGE} that hides a constant's name"), at)
                    .with_note("give the variable another name than the module's constant"),
            );
            return Some(self.error_expr(span));
        }
        self.cx
            .demand_std(velt_common::std_module!(lang_hooks_proxy_literal));
        let mut made = synth(
            ast::ExprKind::New {
                class: named(velt_common::std_hook!(literal_object), span),
                args: vec![],
            },
            span,
        );
        for p in props {
            let Some((method, args)) = self.literal_step(p) else {
                return Some(self.error_expr(span));
            };
            made = call(made, method, args, span);
        }
        let h = self.expr(&call(made, "done", vec![], span), None, Want::Move);
        Some(match target {
            Some(t) if record.is_some() || dynamic(self, t) => self.coerce(h, t),
            _ => h,
        })
    }

    /// The call that adds property `p`: its method and arguments. `None` when it was reported.
    fn literal_step(&mut self, p: &ast::ObjectProp) -> Option<(&'static str, Vec<ast::Expr>)> {
        let (key, value) = match p {
            ast::ObjectProp::Spread(e) => match computed_entry(e) {
                Some((key, value)) => (key.clone(), value),
                None => return Some(("spread", vec![e.clone()])),
            },
            ast::ObjectProp::Shorthand(k) => {
                let value = synth(ast::ExprKind::Ident(k.clone()), k.span);
                return Some(("value", vec![name_of(k), value]));
            }
            ast::ObjectProp::KeyValue(k, v) => (name_of(k), v),
            ast::ObjectProp::Method(f) => {
                self.cx.err(
                    format!("{MESSAGE} beside a method named by a symbol is not supported yet"),
                    f.sig.name.span,
                );
                return None;
            }
        };
        let (method, arrow) = match written(Some(value)) {
            Written::Get(arrow) => ("getter", arrow),
            Written::Set(arrow) => ("setter", arrow),
            Written::Value(_) => ("value", value),
        };
        if takes_this(arrow) {
            self.cx.error(
                Diagnostic::error(
                    "`this` in an object literal that has a getter or setter with a key known only at run time is not supported yet",
                    arrow.span,
                )
                .with_note("hold the object in a variable and name it"),
            );
            return None;
        }
        let mut value = arrow.clone();
        // A setter's parameter without a type takes any value.
        if let ("setter", ast::ExprKind::Arrow { params, .. }) = (method, &mut value.kind) {
            for x in params.iter_mut().filter(|x| x.ty.is_none()) {
                x.ty = Some(named("any", x.name.span));
            }
        }
        Some((method, vec![key, value]))
    }
}

fn ident(name: &str, span: Span) -> ast::ExprKind {
    ast::ExprKind::Ident(ast::Ident {
        name: name.to_string(),
        span,
    })
}

fn named(name: &str, span: Span) -> ast::TypeExpr {
    let name = ast::Ident {
        name: name.to_string(),
        span,
    };
    ast::TypeExpr {
        kind: ast::TypeExprKind::Named {
            path: vec![name],
            args: vec![],
        },
        span,
    }
}

/// The key `k` as a value: its name, or the constant `[KEY]` or the enum member `[E.A]` it names.
fn name_of(k: &ast::Ident) -> ast::Expr {
    if !crate::symbols::is_computed_key(k) {
        return synth(ast::ExprKind::Lit(ast::Lit::Str(k.name.clone())), k.span);
    }
    let mut parts = k.name.trim_matches(['[', ']']).split('.');
    let root = synth(ident(parts.next().unwrap_or(""), k.span), k.span);
    parts.fold(root, |object, prop| member(object, prop, k.span))
}

fn member(object: ast::Expr, prop: &str, span: Span) -> ast::Expr {
    let prop = ast::Ident {
        name: prop.to_string(),
        span,
    };
    let kind = ast::ExprKind::Member {
        object: Box::new(object),
        prop,
        optional: false,
    };
    synth(kind, span)
}

fn call(object: ast::Expr, method: &str, args: Vec<ast::Expr>, span: Span) -> ast::Expr {
    let kind = ast::ExprKind::Call {
        callee: Box::new(member(object, method, span)),
        type_args: vec![],
        args,
        optional: false,
    };
    synth(kind, span)
}
