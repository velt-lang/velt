//! The properties that hold anything (`super::loose`) which the source shows at once: `const o: any
//! = { v: 1, at: { x: 0 } }` beside `o.v = "s"` or `o.at.x = null`, a variable declared `any` with
//! its object literal, and a write through it, by the names from the variable on, of a literal of
//! another kind. The first round takes them so, and the check of every body again that finding them
//! afterwards costs is only made where the guess was wrong (another variable of that name, say).

use rustc_hash::{FxHashMap, FxHashSet};

use velt_common::Span;
use velt_syntax::ast::{self, ExprKind as E};
use velt_syntax::visit::{self, Visit};

/// What a value is, where it is a literal.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Number,
    Text,
    Bool,
    Nothing,
    Object,
    Array,
}

#[derive(Default)]
struct Found<'a> {
    /// The variables declared `any` and their object literals.
    objects: FxHashMap<&'a str, Vec<&'a [ast::ObjectProp]>>,
    /// The members written, by the variable and the names from it on.
    writes: Vec<(&'a str, Vec<&'a str>, Kind)>,
}

/// The values of the properties of `module` (module docs), by their spans.
pub(crate) fn guessed(module: &ast::Module) -> FxHashSet<Span> {
    let mut found = Found::default();
    visit::walk_module(module, &mut found);
    let mut out = FxHashSet::default();
    for (root, path, kind) in &found.writes {
        for &object in found.objects.get(root).into_iter().flatten() {
            let value = property(object, path);
            let other = |v: &&ast::Expr| self::kind(v).is_some_and(|k| k != *kind);
            out.extend(value.filter(other).map(|v| v.span));
        }
    }
    out
}

/// The value at `path` in the object literal of `props`.
fn property<'a>(props: &'a [ast::ObjectProp], path: &[&str]) -> Option<&'a ast::Expr> {
    let (name, rest) = path.split_first()?;
    let value = props.iter().find_map(|p| match p {
        ast::ObjectProp::KeyValue(k, v) if k.name == *name => Some(v),
        _ => None,
    })?;
    match (rest, &strip(value).kind) {
        ([], _) => Some(value),
        (rest, E::Object(inner)) => property(inner, rest),
        _ => None,
    }
}

fn strip(e: &ast::Expr) -> &ast::Expr {
    match &e.kind {
        E::Paren(inner) => strip(inner),
        _ => e,
    }
}

fn kind(e: &ast::Expr) -> Option<Kind> {
    use ast::Lit as L;
    Some(match &strip(e).kind {
        E::Lit(L::Int { .. } | L::Float { .. }) => Kind::Number,
        E::Unary {
            op: ast::UnaryOp::Neg,
            expr,
        } => return kind(expr).filter(|k| *k == Kind::Number),
        E::Lit(L::Str(_)) | E::Template { .. } => Kind::Text,
        E::Lit(L::Bool(_)) => Kind::Bool,
        E::Object(_) => Kind::Object,
        E::Array(_) | E::NumArray(_) => Kind::Array,
        _ if crate::body::narrow::nothing_word(e).is_some() => Kind::Nothing,
        _ => return None,
    })
}

/// The variable and the names from it on that `e` reads or writes.
fn path(e: &ast::Expr) -> Option<(&str, Vec<&str>)> {
    match &strip(e).kind {
        E::Ident(root) => Some((&root.name, vec![])),
        E::Member { object, prop, .. } => {
            let (root, mut names) = path(object)?;
            names.push(&prop.name);
            Some((root, names))
        }
        E::Index { object, index, .. } => {
            let E::Lit(ast::Lit::Str(name)) = &strip(index).kind else {
                return None;
            };
            let (root, mut names) = path(object)?;
            names.push(name);
            Some((root, names))
        }
        E::NonNull(inner) => path(inner),
        _ => None,
    }
}

impl<'a> Visit<'a> for Found<'a> {
    fn var_decl(&mut self, v: &'a ast::VarDecl) {
        let (ast::PatternKind::Ident(name), Some(ty), Some(init)) =
            (&v.pattern.kind, &v.ty, &v.init)
        else {
            return;
        };
        let any = matches!(&ty.kind, ast::TypeExprKind::Named { path, .. }
            if matches!(&path[..], [n] if n.name == "any"));
        if let (true, E::Object(props)) = (any, &strip(init).kind) {
            self.objects.entry(&name.name).or_default().push(props);
        }
    }

    fn expr(&mut self, e: &'a ast::Expr) {
        let E::Assign { target, value, .. } = &e.kind else {
            return;
        };
        let (Some((root, names)), Some(kind)) = (path(target), kind(value)) else {
            return;
        };
        if !names.is_empty() {
            self.writes.push((root, names, kind));
        }
    }
}
