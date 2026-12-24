//! An object literal with a getter or setter whose key is known only at run time (#6005), which
//! sema makes a proxy of a record (velt_sema's `body/expr/run_time_accessors.rs`).

use velt_syntax::ast;
use velt_syntax::visit::{self, Visit};

/// Whether `module` may hold such a literal: an accessor whose key is an expression, or a `[key]`
/// that names no constant of a known value and no enum the module declares at its top (an imported one may be known to
/// sema: then `Proxy` is loaded, and nothing uses it).
pub(super) fn has_run_time_accessor(module: &ast::Module) -> bool {
    let mut find = Find {
        module,
        found: false,
    };
    visit::walk_module(module, &mut find);
    find.found
}

struct Find<'m> {
    module: &'m ast::Module,
    found: bool,
}

impl<'a> Visit<'a> for Find<'_> {
    fn expr(&mut self, e: &'a ast::Expr) {
        let ast::ExprKind::Object(props) = &e.kind else {
            return;
        };
        self.found |= props.iter().any(|p| match p {
            ast::ObjectProp::KeyValue(k, v) => {
                k.name.starts_with('[') && is_accessor(v) && !self.declares(&k.name)
            }
            ast::ObjectProp::Spread(e) => match call(e) {
                Some((ast::COMPUTED_KEY_FN, [_, v])) => is_accessor(v),
                _ => false,
            },
            _ => false,
        });
    }
}

impl Find<'_> {
    /// Does the module declare the constant or the enum that `[KEY]` or `[E.A]` names?
    fn declares(&self, key: &str) -> bool {
        let root = key.trim_matches(['[', ']']).split('.').next();
        self.module.items.iter().any(|i| match &i.kind {
            ast::ItemKind::Var(v) => {
                v.kind == ast::VarKind::Const
                    && matches!(&v.pattern.kind, ast::PatternKind::Ident(n) if Some(n.name.as_str()) == root)
                    && v.init.as_ref().is_some_and(known_value)
            }
            ast::ItemKind::Enum(e) => Some(e.name.name.as_str()) == root,
            _ => false,
        })
    }
}

/// Is `e` a literal or a new symbol (`Symbol("k")`, `Symbol.for("k")`)?
fn known_value(e: &ast::Expr) -> bool {
    match &e.kind {
        ast::ExprKind::Lit(_) => true,
        ast::ExprKind::Call { callee, .. } => match &callee.kind {
            ast::ExprKind::Ident(f) => f.name == "Symbol",
            ast::ExprKind::Member { object, .. } => {
                matches!(&object.kind, ast::ExprKind::Ident(o) if o.name == "Symbol")
            }
            _ => false,
        },
        _ => false,
    }
}

/// The name and the arguments of the call `e`.
fn call(e: &ast::Expr) -> Option<(&str, &[ast::Expr])> {
    match &e.kind {
        ast::ExprKind::Call { callee, args, .. } => match &callee.kind {
            ast::ExprKind::Ident(f) => Some((f.name.as_str(), args)),
            _ => None,
        },
        _ => None,
    }
}

/// Is `v` the value the parser gives a getter or setter?
fn is_accessor(v: &ast::Expr) -> bool {
    call(v).is_some_and(|(f, _)| f == ast::OBJECT_GET_FN || f == ast::OBJECT_SET_FN)
}
