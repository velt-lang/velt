//! Local generic arrows: `const id = <T>(x: T) => x;` in a function body (in any block,
//! also inside an arrow function's body) becomes the nested generic function
//! `function id<T>(x: T) { return x; }`, which `collect::nested` hoists like any nested
//! declaration. Each call instantiates it, as for a local generic function; like one it
//! captures no locals, and a use as a value needs a function type to instantiate it at. One that
//! uses a local of an enclosing function stays a generic closure (`body::expr::generic_values`).
//! A local arrow constant naming itself (`super::recursive`) becomes a nested function the same
//! way, without the generic arrow's restrictions.

use rustc_hash::FxHashSet;
use velt_common::Span;
use velt_syntax::ast::{self, ItemKind as I, StmtKind as S};

use super::arrow_function;
use super::recursive::recursive_arrow;
use super::typed::{typed_function, GenericFnTypes};
use crate::ast_walk::{children, children_mut};

/// Does a body or initializer in `item` (of module `module`) declare a local generic arrow
/// constant, one that `Rewriter` rewrites?
pub(super) fn item_has_local(item: &ast::Item, types: &GenericFnTypes, module: usize) -> bool {
    item_has_asking(item, types, module, &Default::default())
}

/// [`item_has_local`], with the names of types it asked of `types` added to `asked`.
pub(super) fn item_has_asking(
    item: &ast::Item,
    types: &GenericFnTypes,
    module: usize,
    asked: &std::cell::RefCell<Vec<String>>,
) -> bool {
    let scan = Scan {
        types,
        module,
        asked,
    };
    item_has(item, &scan)
}

/// What [`item_has_local`] looks with: the program's generic function types, and the module
/// whose aliases a constant's annotation names.
struct Scan<'t, 'm> {
    types: &'t GenericFnTypes<'m>,
    module: usize,
    asked: &'t std::cell::RefCell<Vec<String>>,
}

impl Scan<'_, '_> {
    /// Is `v` a constant of a generic function type (`typed_function`, as `Rewriter::stmt`
    /// decides it)? Not only one that may be: an annotation naming any alias of a named type
    /// (`type Kind = Kind_`) would make the whole program a copy with nothing rewritten.
    fn typed(&self, v: &ast::VarDecl) -> bool {
        let named = super::typed::named_by(v).map(str::to_string);
        self.asked.borrow_mut().extend(named);
        self.types.may_declare(v) && typed_function(v, self.module, self.types).is_some()
    }
}

fn item_has(item: &ast::Item, t: &Scan) -> bool {
    match &item.kind {
        I::Function(f) => fn_has(f, t),
        I::Struct(d) | I::Class(d) => {
            d.fields
                .iter()
                .filter_map(|f| f.default.as_ref())
                .any(|x| expr_has(x, t))
                || d.constructor.as_ref().is_some_and(|x| fn_has(x, t))
                || d.methods.iter().any(|m| fn_has(&m.decl, t))
        }
        I::Extend(e) => e.methods.iter().any(|m| fn_has(&m.decl, t)),
        I::Interface(i) => i
            .methods
            .iter()
            .filter_map(|m| m.body.as_ref())
            .any(|x| block_has(x, t)),
        I::Var(v) => v.init.as_ref().is_some_and(|x| expr_has(x, t)),
        I::Augment(a) => a.items.iter().any(|x| item_has(x, t)),
        I::Namespace(n) => n.items.iter().any(|x| item_has(x, t)),
        I::Import(_) | I::Enum(_) | I::TypeAlias(_) | I::ExternFn(_) => false,
    }
}

fn fn_has(f: &ast::FnDecl, t: &Scan) -> bool {
    f.sig
        .params
        .iter()
        .filter_map(|p| p.default.as_ref())
        .any(|x| expr_has(x, t))
        || block_has(&f.body, t)
}

fn block_has(b: &ast::Block, t: &Scan) -> bool {
    b.stmts.iter().any(|x| stmt_has(x, t))
}

fn stmt_has(s: &ast::Stmt, t: &Scan) -> bool {
    match &s.kind {
        S::Var(v) => {
            arrow_function(v).is_some()
                || recursive_arrow(v).is_some()
                || t.typed(v)
                || v.init.as_ref().is_some_and(|x| expr_has(x, t))
        }
        S::Expr(e) | S::Throw(e) | S::Return(Some(e)) => expr_has(e, t),
        S::If { cond, then, els } => {
            expr_has(cond, t)
                || block_has(then, t)
                || els.as_deref().is_some_and(|x| stmt_has(x, t))
        }
        S::While { cond, body } | S::DoWhile { body, cond } => {
            expr_has(cond, t) || block_has(body, t)
        }
        S::For {
            init,
            cond,
            update,
            body,
        } => {
            init.as_deref().is_some_and(|x| stmt_has(x, t))
                || cond.as_ref().is_some_and(|x| expr_has(x, t))
                || update.as_ref().is_some_and(|x| expr_has(x, t))
                || block_has(body, t)
        }
        S::ForOf { iter, body, .. } => expr_has(iter, t) || block_has(body, t),
        S::Block(b) | S::Unsafe(b) => block_has(b, t),
        S::Labeled { body, .. } => stmt_has(body, t),
        S::Switch {
            discriminant,
            cases,
        } => {
            expr_has(discriminant, t)
                || cases.iter().any(|c| {
                    c.test.as_ref().is_some_and(|x| expr_has(x, t))
                        || c.body.iter().any(|x| stmt_has(x, t))
                })
        }
        S::Try {
            body,
            catch,
            finally,
        } => {
            block_has(body, t)
                || catch.as_ref().is_some_and(|(_, c)| block_has(c, t))
                || finally.as_ref().is_some_and(|x| block_has(x, t))
        }
        S::Item(item) => item_has(item, t),
        S::Return(None) | S::Break(_) | S::Continue(_) | S::Empty => false,
    }
}

fn expr_has(e: &ast::Expr, t: &Scan) -> bool {
    let nested = match &e.kind {
        ast::ExprKind::Arrow {
            body: ast::ArrowBody::Block(b),
            ..
        } => block_has(b, t),
        ast::ExprKind::Function(d) => fn_has(d, t),
        ast::ExprKind::Object(props) => props
            .iter()
            .any(|p| matches!(p, ast::ObjectProp::Method(d) if fn_has(d, t))),
        _ => false,
    };
    if nested {
        return true;
    }
    let mut found = false;
    children(e, &mut |c| found = found || expr_has(c, t));
    found
}

/// Rewrites local generic arrow constants into nested functions, collecting the name spans of
/// the functions it creates.
pub(super) struct Rewriter<'t, 'm> {
    pub lifted: Vec<Span>,
    /// The functions it created inside unsafe code (an `unsafe` block or an unsafe function):
    /// their bodies stay unsafe code (`body::unsafe_code`).
    pub unsafe_lifted: Vec<Span>,
    /// How many unsafe blocks and functions enclose the statement being rewritten.
    unsafe_depth: u32,
    /// The module of the item being rewritten.
    pub module: usize,
    types: &'t GenericFnTypes<'m>,
    /// The named types it asked [`GenericFnTypes::fixed_name`] about, with the answers: what the
    /// result depends on of other modules, beside the names of [`item_has_asking`].
    pub fixed: Vec<(String, bool)>,
    /// Where the outermost function (or initializer) being rewritten names something it does
    /// not declare (a module-level name): a name an arrow in it takes from its surroundings
    /// anywhere else is bound by an enclosing function (by scope, as `velt_syntax::scope`
    /// resolves names: a local shadowing a module-level one is a local).
    outer_free: Option<FxHashSet<Span>>,
    /// The names the outermost code uses as values somewhere (not only as the callee of a
    /// call): a generic arrow constant of such a name stays a value (`captures`).
    values: FxHashSet<String>,
}

impl<'t, 'm> Rewriter<'t, 'm> {
    pub(super) fn new(types: &'t GenericFnTypes<'m>) -> Self {
        Rewriter {
            lifted: vec![],
            unsafe_lifted: vec![],
            unsafe_depth: 0,
            module: 0,
            types,
            fixed: vec![],
            outer_free: None,
            values: FxHashSet::default(),
        }
    }

    /// Runs `f` with `root` (a function or initializer) as the outermost code, unless one
    /// encloses it already.
    fn rooted<T>(&mut self, root: impl FnOnce() -> ast::Expr, f: impl FnOnce(&mut Self) -> T) -> T {
        if self.outer_free.is_some() {
            return f(self);
        }
        let root = root();
        let names = velt_syntax::scope::free_in_expr(&root)
            .into_iter()
            .map(|id| id.span)
            .collect();
        self.outer_free = Some(names);
        let (types, module) = (self.types, self.module);
        let asked = std::cell::RefCell::new(vec![]);
        self.values = value_uses(&root, &|t| {
            let fixed = types.fixed_fn(module, t);
            let name = super::typed::plain_name(t).map(|n| (n.to_string(), fixed));
            asked.borrow_mut().extend(name);
            fixed
        });
        self.fixed.append(&mut asked.into_inner());
        let out = f(self);
        self.outer_free = None;
        self.values.clear();
        out
    }

    /// Does generic arrow constant `v` use a local of an enclosing function, or is it used as a
    /// value? Then it stays a generic closure (`body::expr::generic_values`): a nested generic
    /// function captures nothing, and is a new value at each use.
    fn captures(&self, v: &ast::VarDecl) -> bool {
        let (Some(outer), Some(init)) = (&self.outer_free, &v.init) else {
            return false;
        };
        let own = match &v.pattern.kind {
            ast::PatternKind::Ident(n) => n.name.as_str(),
            _ => "",
        };
        if self.values.contains(own) {
            return true;
        }
        velt_syntax::scope::free_in_expr(init)
            .iter()
            .any(|id| id.name != own && id.name != "this" && !outer.contains(&id.span))
    }

    /// Rewrite every local generic arrow constant in `item`.
    pub(super) fn item(&mut self, item: &mut ast::Item) {
        match &mut item.kind {
            I::Function(f) => {
                let root = f.clone();
                self.rooted(|| expr_of(root), |r| r.func(f))
            }
            I::Struct(t) | I::Class(t) => {
                for e in t.fields.iter_mut().filter_map(|f| f.default.as_mut()) {
                    self.expr(e);
                }
                if let Some(c) = &mut t.constructor {
                    let root = c.clone();
                    self.rooted(|| expr_of(root), |r| r.func(c));
                }
                for m in &mut t.methods {
                    let root = m.decl.clone();
                    self.rooted(|| expr_of(root), |r| r.func(&mut m.decl));
                }
            }
            I::Extend(e) => {
                for m in &mut e.methods {
                    let root = m.decl.clone();
                    self.rooted(|| expr_of(root), |r| r.func(&mut m.decl));
                }
            }
            I::Interface(i) => {
                for b in i.methods.iter_mut().filter_map(|m| m.body.as_mut()) {
                    self.block(b);
                }
            }
            I::Var(v) => {
                if let Some(e) = &mut v.init {
                    let root = e.clone();
                    self.rooted(|| root, |r| r.expr(e));
                }
            }
            I::Augment(a) => a.items.iter_mut().for_each(|i| self.item(i)),
            I::Namespace(n) => n.items.iter_mut().for_each(|i| self.item(i)),
            I::Import(_) | I::Enum(_) | I::TypeAlias(_) | I::ExternFn(_) => {}
        }
    }

    fn func(&mut self, f: &mut ast::FnDecl) {
        for e in f.sig.params.iter_mut().filter_map(|p| p.default.as_mut()) {
            self.expr(e);
        }
        // A nested function declaration is not unsafe code (unless it is an unsafe function).
        let depth = std::mem::replace(&mut self.unsafe_depth, u32::from(f.sig.is_unsafe));
        self.block(&mut f.body);
        self.unsafe_depth = depth;
    }

    fn block(&mut self, b: &mut ast::Block) {
        for s in &mut b.stmts {
            self.stmt(s);
        }
    }

    /// `s`, a statement of a block: the constant itself becomes a nested function.
    fn stmt(&mut self, s: &mut ast::Stmt) {
        if let S::Var(v) = &s.kind {
            let typed = || {
                self.types
                    .may_declare(v)
                    .then(|| typed_function(v, self.module, self.types))
                    .flatten()
            };
            let lifted = match self.captures(v) {
                true => None,
                false => arrow_function(v).or_else(typed),
            };
            let recursive = match lifted {
                None => recursive_arrow(v),
                Some(_) => None,
            };
            if let Some(f) = lifted.as_ref().or(recursive.as_ref()) {
                if self.unsafe_depth > 0 {
                    self.unsafe_lifted.push(f.sig.name.span);
                }
            }
            if let Some(f) = lifted {
                self.lifted.push(f.sig.name.span);
                let item = ast::Item {
                    kind: I::Function(f),
                    exported: false,
                    span: s.span,
                };
                s.kind = S::Item(Box::new(item));
            } else if let Some(f) = recursive {
                // A nested function, which may capture locals (`crate::nested_closures`).
                let item = ast::Item {
                    kind: I::Function(f),
                    exported: false,
                    span: s.span,
                };
                s.kind = S::Item(Box::new(item));
            }
        }
        self.inside(s);
    }

    fn inside(&mut self, s: &mut ast::Stmt) {
        match &mut s.kind {
            S::Var(v) => self.opt_expr(v.init.as_mut()),
            S::Expr(e) | S::Throw(e) | S::Return(Some(e)) => self.expr(e),
            S::If { cond, then, els } => {
                self.expr(cond);
                self.block(then);
                if let Some(e) = els {
                    self.inside(e);
                }
            }
            S::While { cond, body } | S::DoWhile { body, cond } => {
                self.expr(cond);
                self.block(body);
            }
            S::For {
                init,
                cond,
                update,
                body,
            } => {
                if let Some(i) = init {
                    self.inside(i);
                }
                self.opt_expr(cond.as_mut());
                self.opt_expr(update.as_mut());
                self.block(body);
            }
            S::ForOf { iter, body, .. } => {
                self.expr(iter);
                self.block(body);
            }
            S::Block(b) => self.block(b),
            S::Unsafe(b) => {
                self.unsafe_depth += 1;
                self.block(b);
                self.unsafe_depth -= 1;
            }
            S::Labeled { body, .. } => self.inside(body),
            S::Switch {
                discriminant,
                cases,
            } => self.switch(discriminant, cases),
            S::Try {
                body,
                catch,
                finally,
            } => {
                self.block(body);
                if let Some((_, c)) = catch {
                    self.block(c);
                }
                if let Some(f) = finally {
                    self.block(f);
                }
            }
            S::Item(item) => self.item(item),
            S::Return(None) | S::Break(_) | S::Continue(_) | S::Empty => {}
        }
    }

    fn switch(&mut self, discriminant: &mut ast::Expr, cases: &mut [ast::SwitchCase]) {
        self.expr(discriminant);
        for c in cases {
            self.opt_expr(c.test.as_mut());
            for s in &mut c.body {
                self.stmt(s);
            }
        }
    }

    fn opt_expr(&mut self, e: Option<&mut ast::Expr>) {
        if let Some(e) = e {
            self.expr(e);
        }
    }

    fn expr(&mut self, e: &mut ast::Expr) {
        match &mut e.kind {
            ast::ExprKind::Arrow {
                body: ast::ArrowBody::Block(b),
                ..
            } => self.block(b),
            ast::ExprKind::Function(d) => self.func(d),
            ast::ExprKind::Object(props) => {
                for p in props {
                    if let ast::ObjectProp::Method(d) = p {
                        self.func(d);
                    }
                }
            }
            _ => {}
        }
        children_mut(e, &mut |c| self.expr(c));
    }
}

/// Function `f` as an expression, for its free names.
fn expr_of(f: ast::FnDecl) -> ast::Expr {
    let span = f.sig.span;
    ast::Expr {
        id: ast::NodeId(u32::MAX),
        kind: ast::ExprKind::Function(Box::new(f)),
        span,
    }
}

/// The names `root` uses as values: those of identifiers that are not only callees of calls,
/// or the initializers of constants of a function type of fixed types (`const asNumber: (x:
/// number) => number = id`, also through an alias, which instantiates the function).
fn value_uses(root: &ast::Expr, fixed: &dyn Fn(&ast::TypeExpr) -> bool) -> FxHashSet<String> {
    struct Uses<'a, 'f> {
        all: rustc_hash::FxHashMap<&'a str, usize>,
        called: rustc_hash::FxHashMap<&'a str, usize>,
        fixed: &'f dyn Fn(&ast::TypeExpr) -> bool,
    }
    impl<'a> velt_syntax::visit::Visit<'a> for Uses<'a, '_> {
        fn var_decl(&mut self, v: &'a ast::VarDecl) {
            let fixed = v.ty.as_ref().is_some_and(|t| (self.fixed)(t));
            if let (true, Some(ast::ExprKind::Ident(id))) =
                (fixed, v.init.as_ref().map(|e| &e.kind))
            {
                *self.called.entry(&id.name).or_default() += 1;
            }
        }
        fn expr(&mut self, e: &'a ast::Expr) {
            match &e.kind {
                ast::ExprKind::Ident(id) => *self.all.entry(&id.name).or_default() += 1,
                ast::ExprKind::Call { callee, .. } => {
                    if let ast::ExprKind::Ident(id) = &callee.kind {
                        *self.called.entry(&id.name).or_default() += 1;
                    }
                }
                _ => {}
            }
        }
    }
    let mut u = Uses {
        all: Default::default(),
        called: Default::default(),
        fixed,
    };
    velt_syntax::visit::walk_expr(root, &mut u);
    (u.all.into_iter())
        .filter(|(n, k)| u.called.get(n).copied().unwrap_or(0) < *k)
        .map(|(n, _)| n.to_string())
        .collect()
}
