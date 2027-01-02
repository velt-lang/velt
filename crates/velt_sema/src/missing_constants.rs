//! An element that an array pattern of a module names and that may be missing (`body/missing_elements.rs`
//! has those of functions):
//!
//! ```ts ignore
//! const [cmd, arg] = line.split(" ");
//! if (!arg) { … }
//! console.log(arg.length);
//! // const [cmd, arg = undefined] = line.split(" ");
//! // … arg!.length
//! ```
//!
//! Where the module asks whether `arg` is there, `arg` is `undefined` past the end, and a use that needs the
//! value stops the program when it isn't. (A tuple has its elements: the default says nothing there.) Only for
//! a `const` that the module keeps to itself and whose name it declares once.

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::Span;
use velt_syntax::ast::{self, ExprKind as E, ItemKind as I, PatternKind as P};
use velt_syntax::visit;

use crate::asked_names::{makes_list, Asked};
use crate::ast_walk_mut::{walk_expr, MutWalk};
use crate::module_destructure::{bound_names, expr, pattern};
use crate::SourceModule;

/// The items of `m` with the names it asks for taken so; `None` where it asks for none.
pub(crate) fn rewrite(m: &SourceModule) -> Option<Vec<ast::Item>> {
    if m.is_std {
        return None;
    }
    let mut named = FxHashSet::default();
    for item in &m.ast.items {
        if let Some(elems) = elements(item) {
            named.extend(elems.iter().filter_map(element_name));
        }
    }
    if named.is_empty() {
        return None;
    }
    let mut asked = Asked::default();
    visit::walk_module(&m.ast, &mut asked);
    let mut declared = Declared::default();
    visit::walk_module(&m.ast, &mut declared);
    for item in &m.ast.items {
        declared.item(item);
    }
    let names: FxHashSet<String> = (named.into_iter())
        .filter(|n| asked.names.contains(*n) && declared.0.get(*n) == Some(&1))
        .map(str::to_string)
        .collect();
    if names.is_empty() {
        return None;
    }
    let mut items = m.ast.items.clone();
    let mut uses = Uses {
        names: &names,
        as_it_is: asked.at,
    };
    items.iter_mut().for_each(|item| uses.item(item));
    for item in &mut items {
        let I::Var(v) = &mut item.kind else { continue };
        let P::Array { elems, .. } = &mut v.pattern.kind else {
            continue;
        };
        for e in elems {
            if element_name(e).is_some_and(|n| names.contains(n)) {
                let span = e.span;
                let undefined = expr(E::Lit(ast::Lit::Undefined), span);
                let inner = std::mem::replace(e, pattern(P::Wildcard, span));
                e.kind = P::Default {
                    pattern: Box::new(inner),
                    value: Box::new(undefined),
                };
            }
        }
    }
    Some(items)
}

/// What an array pattern of a `const` that the module keeps to itself names.
fn elements(item: &ast::Item) -> Option<&[ast::Pattern]> {
    match &item.kind {
        I::Var(v) if v.kind == ast::VarKind::Const && !item.exported && v.ty.is_none() => {
            match &v.pattern.kind {
                P::Array { elems, .. } if v.init.as_ref().is_some_and(makes_list) => Some(elems),
                _ => None,
            }
        }
        _ => None,
    }
}

fn element_name(p: &ast::Pattern) -> Option<&str> {
    match &p.kind {
        P::Ident(i) => Some(&i.name),
        _ => None,
    }
}

/// How often a module declares each name, and `export { name }` once more.
#[derive(Default)]
struct Declared(FxHashMap<String, u32>);

impl Declared {
    fn name(&mut self, name: &str) {
        *self.0.entry(name.to_string()).or_default() += 1;
    }

    fn names_of(&mut self, p: &ast::Pattern) {
        let mut names = vec![];
        bound_names(p, &mut names);
        names.iter().for_each(|n| self.name(&n.name));
    }

    /// What [`visit::walk_module`] says nothing of.
    fn item(&mut self, item: &ast::Item) {
        if let (I::Import(i), true) = (&item.kind, item.exported) {
            i.names.iter().for_each(|n| self.name(&n.name.name));
        }
    }
}

impl<'a> visit::Visit<'a> for Declared {
    fn var_decl(&mut self, v: &'a ast::VarDecl) {
        self.names_of(&v.pattern);
    }

    fn function(&mut self, sig: &'a ast::FnSig, _body: &'a ast::Block) {
        for p in &sig.params {
            self.name(&p.name.name);
            p.pattern.iter().for_each(|p| self.names_of(p));
        }
    }

    fn stmt(&mut self, s: &'a ast::Stmt) {
        match &s.kind {
            ast::StmtKind::ForOf { pattern, .. } => self.names_of(pattern),
            ast::StmtKind::Try {
                catch: Some((Some(p), _)),
                ..
            } => self.names_of(p),
            _ => {}
        }
    }

    fn expr(&mut self, e: &'a ast::Expr) {
        if let E::Arrow { params, .. } = &e.kind {
            for p in params {
                self.name(&p.name.name);
                p.pattern.iter().for_each(|p| self.names_of(p));
            }
        }
    }
}

/// Asserts the uses of `names` but where they are asked for, and where they are only shown.
struct Uses<'n> {
    names: &'n FxHashSet<String>,
    as_it_is: FxHashSet<Span>,
}

impl Uses<'_> {
    fn shown(&mut self, e: &ast::Expr) {
        if matches!(e.kind, E::Ident(_)) {
            self.as_it_is.insert(e.span);
        }
    }
}

impl MutWalk for Uses<'_> {
    fn expr(&mut self, e: &mut ast::Expr) {
        match &mut e.kind {
            E::Ident(i) if self.names.contains(&i.name) && !self.as_it_is.contains(&e.span) => {
                let of = expr(E::Ident(i.clone()), e.span);
                e.kind = E::NonNull(Box::new(of));
                return;
            }
            E::Object(props) => {
                for p in props {
                    if let ast::ObjectProp::Shorthand(i) = p {
                        if self.names.contains(&i.name) {
                            let of = expr(E::Ident(i.clone()), i.span);
                            *p = ast::ObjectProp::KeyValue(i.clone(), of);
                        }
                    }
                }
            }
            E::Template { exprs, .. } => exprs.iter().for_each(|x| self.shown(x)),
            E::Call { callee, args, .. } => {
                let logs = matches!(&callee.kind, E::Member { object, .. }
                    if matches!(&object.kind, E::Ident(i) if i.name == "console"));
                if logs {
                    args.iter().for_each(|a| self.shown(a));
                }
            }
            _ => {}
        }
        walk_expr(self, e);
    }
}
