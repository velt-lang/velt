//! Top-level statements (a script, as in a TS or JS file): when the root file has statements
//! outside declarations, they run, in order, in a generated `main` (`async` when one of them
//! awaits). A top-level `const`/`let` moves into `main` with them, unless a declaration (a
//! function, class, struct, `extend` block or a module constant that stays) refers to it
//! (`script_names`) or a computed key names it (`[KEY]`, a symbol or string constant): then it
//! stays a module constant, which those declarations can see. So does one that code above it
//! names (a statement, or another variable's initializer): a function that code makes may run
//! after the declaration (`const get = () => K; const K = 1; get();`). And so does one that a
//! function the code makes names (an arrow, a function expression, a method, a function declared
//! in a block; #1872): as in Node, that function sees the module's variable, which it may assign
//! from another task (a request handler), and what the statements assign after making it, where
//! a local of `main` would be captured as a copy. In a file that imports `installOnWorkers`, the other
//! names of an object that stays and the object literals holding it stay too, where such a function names
//! them (#7147): one object on a worker, which gets a copy of the module and one of the function. When module state can't hold one that only
//! a function the code makes keeps there (a promise, a variable a `Mutex` `with` callback uses:
//! types the parser can't see), sema checks the program again with it in `main`, where it was
//! before (`velt_sema` `script_locals`). Sema initializes the
//! ones that are module state where they stand among the statements (#1438), one that awaits too, so
//! the generated `main` is `async` with one (#1450), and reports a
//! statement that uses a declaration below it directly (`velt_sema` `script_tdz`).
//!
//! The generated function's name has an empty span at the first statement; sema uses that to
//! tell it from a declared function. When the file declares a `main` of its own (`function
//! main() { … }` and then `main();`, as TypeScript programs end, or any other binding named
//! `main`: a variable, a class, an import; #1567), the generated function is named
//! [`crate::SCRIPT_MAIN`] instead, and the declared `main` is an ordinary binding that the
//! statements may use, as in Node.

use super::Parser;
use crate::ast::*;
use crate::lexer::{Kw, Tok};
use velt_common::{Diagnostic, Severity, Span};

impl Parser<'_> {
    /// Does the cursor start a declaration (as opposed to a statement)?
    pub(super) fn at_item_start(&mut self) -> bool {
        if self.at(Tok::At) {
            return true;
        }
        if self.at_decl_word_before_line_break() {
            return false;
        }
        match self.cur_kw() {
            Some(Kw::Import) => !matches!(self.nth(1), Tok::Dot | Tok::LParen),
            Some(
                Kw::Export
                | Kw::Function
                | Kw::Struct
                | Kw::Class
                | Kw::Interface
                | Kw::Enum
                | Kw::Const
                | Kw::Let
                | Kw::Declare,
            ) => true,
            Some(Kw::Async) => self.at_async_function(),
            Some(Kw::Type) => Self::is_ident_like(self.nth(1)),
            None => {
                self.at_extend()
                    || self.at_namespace(0)
                    || self.at_var_decl()
                    || self.at_abstract_class()
                    || self.at_unsafe_fn()
            }
            _ => false,
        }
    }

    /// The call of the declared `main` that a file without statements stands for, where one of its variables
    /// awaits: `main` runs once they have their values (#1450). Not of one whose result is the exit code.
    pub(super) fn call_of_main(&self, items: &[Item]) -> Option<Stmt> {
        let awaits = |it: &Item| matches!(&it.kind, ItemKind::Var(v) if var_awaits(v));
        if !items.iter().any(awaits) {
            return None;
        }
        let main = items.iter().find_map(|it| match &it.kind {
            ItemKind::Function(f) if f.sig.name.name == "main" => Some(f),
            _ => None,
        })?;
        let mut results = Results(false);
        crate::visit::walk_block(&main.body, &mut results);
        if !main.sig.params.is_empty() || main.sig.is_generator || results.0 {
            return None;
        }
        // Behind everything the file declares.
        let end = items.iter().map(|it| it.span.hi).max()?;
        let span = Span::new(self.file, end, end);
        let expr = |kind| Expr {
            id: NodeId(u32::MAX),
            kind,
            span,
        };
        let name = Ident {
            name: "main".into(),
            span,
        };
        let call = expr(ExprKind::Call {
            callee: Box::new(expr(ExprKind::Ident(name))),
            type_args: vec![],
            args: vec![],
            optional: false,
        });
        let run = match main.sig.is_async {
            true => expr(ExprKind::Await(Box::new(call))),
            false => call,
        };
        Some(Stmt {
            kind: StmtKind::Expr(run),
            span,
        })
    }

    /// Turn the root file's top-level `stmts` into a generated `main` (see the module docs).
    pub(super) fn finish_script(&mut self, items: &mut Vec<Item>, stmts: Vec<Stmt>) {
        let first = stmts[0].span;
        let has_main = items.iter().any(binds_main);
        if has_main {
            self.warn_unused_main(items, &stmts);
        }
        let keep = self.kept_vars(items, &stmts);
        let mut body = stmts;
        let mut rest = vec![];
        for (item, keep) in std::mem::take(items).into_iter().zip(keep) {
            match item.kind {
                ItemKind::Var(v) if !keep => body.push(Stmt {
                    kind: StmtKind::Var(Box::new(v)),
                    span: item.span,
                }),
                kind => rest.push(Item { kind, ..item }),
            }
        }
        body.sort_by_key(|s| s.span.lo);
        // A variable that stays at module level is initialized among the statements too.
        let is_async = awaits(&body)
            || (rest.iter()).any(|it| matches!(&it.kind, ItemKind::Var(v) if var_awaits(v)));
        let last = body.iter().map(|s| s.span.hi).max().unwrap_or(first.hi);
        // From the first variable that moved in, when it stands above the first statement, so
        // the body's span holds all of its code (closures find what they capture by it).
        let lo = body.first().map_or(first.lo, |s| s.span.lo.min(first.lo));
        let span = Span::new(self.file, lo, last);
        let sig = FnSig {
            name: Ident {
                name: if has_main { crate::SCRIPT_MAIN } else { "main" }.into(),
                span: Span::new(self.file, first.lo, first.lo),
            },
            generics: vec![],
            params: vec![],
            ret: None,
            throws: None,
            is_async,
            is_unsafe: false,
            is_decorator: false,
            decorators: vec![],
            generator: None,
            host: None,
            c: None,
            is_generator: false,
            this_param: None,
            span,
        };
        rest.push(Item {
            kind: ItemKind::Function(FnDecl {
                sig,
                body: Block { stmts: body, span }.into(),
                overloads: vec![],
            }),
            exported: false,
            span,
        });
        *items = rest;
    }

    /// A `function main` the statements never call: in a script, `main` is an ordinary function,
    /// which runs only when called (as in Node; a file without statements starts at `main`), so
    /// adding a statement to a program that declares `main` would stop `main` from running.
    fn warn_unused_main(&mut self, items: &[Item], stmts: &[Stmt]) {
        let Some(main) = items.iter().find(|i| {
            !i.exported && matches!(&i.kind, ItemKind::Function(f) if f.sig.name.name == "main")
        }) else {
            return;
        };
        let used = export_listed(items).contains("main")
            || stmts
                .iter()
                .any(|s| super::script_names::stmt_free_names(s).contains("main"))
            || items.iter().any(|i| {
                !std::ptr::eq(i, main) && super::script_names::free_names(i).contains("main")
            });
        if used {
            return;
        }
        let ItemKind::Function(f) = &main.kind else {
            return;
        };
        let mut d = Diagnostic::error(
            "`main` is never called: in a file with top-level statements, the statements are the program and `main` is an ordinary function",
            f.sig.name.span,
        )
        .with_note("call it from the statements (`main();`) to run it, as in Node");
        d.severity = Severity::Warning;
        self.diags.push(d);
    }

    /// Per item: is it a top-level variable that stays at module level? Exported ones do (also by
    /// an export list, `export { x };`), a [`rest_arrow`] constant, a `const` a computed key
    /// `[NAME]` names anywhere in the file (sema resolves the key to the symbol or string the
    /// module constant holds), and those a staying declaration refers to (to a fixed point),
    /// those code above them names (a statement in `stmts` or another variable's initializer),
    /// those a function the code makes names ([`captured_names`]; module docs) and a `const` a
    /// decorator names anywhere in the file, however deep (`@t(K)` in an `if` block).
    fn kept_vars(&self, items: &[Item], stmts: &[Stmt]) -> Vec<bool> {
        let listed = export_listed(items);
        let mut keep: Vec<bool> = items
            .iter()
            .map(|i| match &i.kind {
                ItemKind::Var(v) => {
                    i.exported
                        || bound_names(&v.pattern)
                            .iter()
                            .any(|n| listed.contains(n.as_str()))
                        || rest_arrow(v)
                        || (v.kind == VarKind::Const
                            && bound_names(&v.pattern)
                                .iter()
                                .any(|n| self.computed_keys.contains(n)))
                }
                _ => true,
            })
            .collect();
        // The names a decorator reads anywhere in the file (with a declaration's own, a
        // statement's, however deep), as constants.
        let mut decorated = rustc_hash::FxHashSet::default();
        let free: Vec<_> = (items.iter().map(super::script_names::item_names))
            .map(|(free, d)| {
                decorated.extend(d);
                free
            })
            .collect();
        let stmt_free: Vec<_> = (stmts.iter())
            .map(|s| {
                let (free, d) = super::script_names::stmt_names(s);
                decorated.extend(d);
                (s.span.lo, free)
            })
            .collect();
        let captured = captured_names(items, stmts);
        let assigned = assigned_names(items, stmts);
        for (i, item) in items.iter().enumerate() {
            let ItemKind::Var(v) = &item.kind else {
                continue;
            };
            // A destructuring pattern, a `let` without an initializer and an awaiting initializer
            // cannot stay at module level (yet): such a variable stays in `main`.
            // One that awaits only in a function it makes can.
            let awaits = match (&v.pattern.kind, &v.init) {
                (PatternKind::Ident(_), Some(e)) => await_sites(e),
                _ => continue,
            };
            if awaits.own() {
                continue;
            }
            let names = bound_names(&v.pattern);
            let own_captured = v.init.as_ref().map(own_captures).unwrap_or_default();
            let named =
                |free: &rustc_hash::FxHashSet<String>| names.iter().any(|n| free.contains(n));
            let above = stmt_free
                .iter()
                .any(|(lo, free)| *lo < item.span.lo && named(free))
                || items.iter().zip(&free).any(|(j, free)| {
                    matches!(j.kind, ItemKind::Var(_)) && j.span.lo < item.span.lo && named(free)
                });
            // A closure (a function the code makes) refers to the variable itself, as in Node: it
            // sees what the code assigns after making it, and it may assign the variable, or
            // change the new object it holds (`new Map()`, `[]`), on another task (a request
            // handler; #1872). A copy of a variable nothing assigns, holding no such object, is
            // the variable, so that one stays a local of `main`. So does a new object a closure
            // in its own initializer names (`const p = new Proxy(t, { get: () => p })`, which
            // would need a type as module state), and one whose declared type is wider than the
            // object (`const m: object = new Map()`): the checks the statements make narrow a
            // local (`m instanceof Map`), not module state. A new promise isn't such an object
            // (`fresh_object`); a `let` that holds one is moved back into `main` by sema.
            let fresh = v.init.as_ref().is_some_and(fresh_object)
                && !v.ty.as_deref().is_some_and(wide_type)
                && !own_captured.iter().any(|n| names.contains(n));
            let changes =
                fresh || (v.kind == VarKind::Let && names.iter().any(|n| assigned.contains(n)));
            // Not a function that awaits: what it reads of `main` may be an awaited value,
            // which would have to move with it.
            let by_closure =
                changes && awaits.at.is_empty() && captured.iter().any(|n| names.contains(n));
            // A `const` a decorator names is a constant the compiler reads, which a local of
            // `main` is not (also in a statement's block or an arrow's body).
            let by_decorator =
                v.kind == VarKind::Const && names.iter().any(|n| decorated.contains(n));
            keep[i] |= above || by_closure || by_decorator;
        }
        let installs = installs_on_workers(items);
        loop {
            let mut changed = false;
            for (i, item) in items.iter().enumerate() {
                let ItemKind::Var(v) = &item.kind else {
                    continue;
                };
                if keep[i] {
                    continue;
                }
                let names = bound_names(&v.pattern);
                let used = (0..items.len())
                    .any(|j| j != i && keep[j] && names.iter().any(|n| free[j].contains(n)));
                // A closure's other name for an object that stays, or an object holding it: a worker gets a
                // copy of the module, and one of the closure with what it captured. As a local of `main` this
                // would be copied with the closure, and be another object there (#7147). Not in a file that
                // installs nothing: code reaches a local with fewer instructions.
                let beside = || {
                    installs
                        && captured.iter().any(|n| names.contains(n))
                        && holds_kept(items, &keep, v)
                };
                if used || beside() {
                    keep[i] = true;
                    changed = true;
                }
            }
            if !changed {
                return keep;
            }
        }
    }
}

/// Does code return a value?
struct Results(bool);

impl<'a> crate::visit::Visit<'a> for Results {
    fn stmt(&mut self, s: &'a Stmt) {
        self.0 |= matches!(&s.kind, StmtKind::Return(Some(_)));
    }
}

/// Does one of `stmts` await at their own level (`await`, `for await`, `await using`), not
/// only in a function they make (an arrow, a function expression, a method, a nested
/// declaration), which may run later (#1859)?
fn awaits(stmts: &[Stmt]) -> bool {
    let mut sites = AwaitSites::default();
    for s in stmts {
        crate::visit::walk_stmt(s, &mut sites);
    }
    sites.own()
}

/// Does the initializer of `v` await itself, not only in a function it makes?
pub(crate) fn var_awaits(v: &VarDecl) -> bool {
    v.init.as_ref().is_some_and(awaits_itself)
}

/// Does `e` await itself, not only in a function it makes?
pub fn awaits_itself(e: &Expr) -> bool {
    // (One written for a destructuring stands where the function it awaits does.)
    matches!(e.kind, ExprKind::Await(_)) || await_sites(e).own()
}

/// Where `e` awaits.
fn await_sites(e: &Expr) -> AwaitSites {
    let mut sites = AwaitSites::default();
    crate::visit::walk_expr(e, &mut sites);
    sites
}

/// Where code awaits (an `await` expression, `for await`, `await using`), and the functions it
/// makes (an arrow, a function expression, a method, a nested declaration). From the syntax
/// tree, so the word in a string, a template's text or a comment is not an `await` (#4368).
#[derive(Default)]
struct AwaitSites {
    at: Vec<u32>,
    nested: Vec<Span>,
}

impl AwaitSites {
    /// Does the code await itself, not only in a function it makes?
    fn own(&self) -> bool {
        let inside = |at: u32| self.nested.iter().any(|n| n.lo <= at && at < n.hi);
        self.at.iter().any(|&at| !inside(at))
    }
}

impl<'a> crate::visit::Visit<'a> for AwaitSites {
    fn item(&mut self, item: &'a Item) {
        self.nested.push(item.span);
    }
    fn function(&mut self, _sig: &'a FnSig, body: &'a Block) {
        self.nested.push(body.span);
    }
    fn stmt(&mut self, s: &'a Stmt) {
        match &s.kind {
            StmtKind::ForOf {
                kind,
                pattern,
                is_await,
                ..
            } => {
                if *is_await || *kind == VarKind::AwaitUsing {
                    self.at.push(s.span.lo);
                }
                crate::visit::walk_pattern(pattern, self);
            }
            StmtKind::Try {
                catch: Some((Some(p), _)),
                ..
            } => crate::visit::walk_pattern(p, self),
            _ => {}
        }
    }
    fn var_decl(&mut self, v: &'a VarDecl) {
        if v.kind == VarKind::AwaitUsing {
            self.at.push(v.span.lo);
        }
        // The visitor leaves out the default values of a destructuring pattern.
        crate::visit::walk_pattern(&v.pattern, self);
    }
    fn expr(&mut self, e: &'a Expr) {
        match e.kind {
            ExprKind::Arrow { .. } | ExprKind::Function(_) => self.nested.push(e.span),
            ExprKind::Await(_) => self.at.push(e.span.lo),
            _ => {}
        }
    }
}

/// The top-level names that the functions the code in `main` makes (an arrow, a function
/// expression, a method, a nested declaration, in a statement or in the initializer of a
/// variable) refer to.
fn captured_names(items: &[Item], stmts: &[Stmt]) -> rustc_hash::FxHashSet<String> {
    let inits = items.iter().filter_map(|i| match &i.kind {
        ItemKind::Var(v) => v.init.as_ref(),
        _ => None,
    });
    stmts
        .iter()
        .flat_map(super::script_names::stmt_free_uses)
        .chain(inits.flat_map(super::script_names::expr_free_uses))
        .filter(|u| u.deferred)
        .map(|u| u.name)
        .collect()
}

/// The names the code in `main` assigns (`x = …`, `x += …`, `x++`, `[x, y] = …`), also in the
/// functions it makes. A name a nested scope declares counts too: it only keeps a variable at
/// module level.
fn assigned_names(items: &[Item], stmts: &[Stmt]) -> rustc_hash::FxHashSet<String> {
    struct Assigned(rustc_hash::FxHashSet<String>);
    impl Assigned {
        fn target(&mut self, e: &Expr) {
            match &e.kind {
                ExprKind::Ident(id) => {
                    self.0.insert(id.name.clone());
                }
                ExprKind::Paren(e) | ExprKind::NonNull(e) | ExprKind::Cast { expr: e, .. } => {
                    self.target(e)
                }
                ExprKind::Array(es) => es.iter().for_each(|e| self.target(e)),
                ExprKind::Spread(e) => self.target(e),
                ExprKind::Assign { target, .. } => self.target(target),
                ExprKind::Object(props) => {
                    for p in props {
                        match p {
                            ObjectProp::KeyValue(_, e) | ObjectProp::Spread(e) => self.target(e),
                            ObjectProp::Shorthand(id) => {
                                self.0.insert(id.name.clone());
                            }
                            ObjectProp::Method(_) => {}
                        }
                    }
                }
                _ => {}
            }
        }
    }
    impl<'a> crate::visit::Visit<'a> for Assigned {
        fn expr(&mut self, e: &'a Expr) {
            if let ExprKind::Assign { target, .. } | ExprKind::Update { target, .. } = &e.kind {
                self.target(target);
            }
        }
    }
    let mut a = Assigned(rustc_hash::FxHashSet::default());
    for s in stmts {
        crate::visit::walk_stmt(s, &mut a);
    }
    for i in items {
        if let ItemKind::Var(VarDecl { init: Some(e), .. }) = &i.kind {
            crate::visit::walk_expr(e, &mut a);
        }
    }
    a.0
}

/// Does `e` make a new object the code may change: `new C(…)` or an array literal? (Not an
/// object literal yet: sema checks some uses of one, such as `Object.defineProperty` on it, only
/// on a local. Not `new Promise(…)`, which module state cannot hold and nothing changes: a
/// closure awaits the same promise.)
fn fresh_object(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::New { class, .. } => !matches!(&class.kind,
            TypeExprKind::Named { path, .. } if matches!(path.as_slice(), [c] if c.name == "Promise")),
        ExprKind::Array(_) | ExprKind::NumArray(_) => true,
        ExprKind::Paren(e) | ExprKind::Cast { expr: e, .. } => fresh_object(e),
        _ => false,
    }
}

/// Does `items` import std's `installOnWorkers`, by name or with all of its module?
fn installs_on_workers(items: &[Item]) -> bool {
    items.iter().any(|it| match &it.kind {
        ItemKind::Import(imp) => {
            (imp.names.iter()).any(|n| n.name.name == "installOnWorkers")
                || imp.namespace.is_some() && imp.from == "velt/task"
        }
        _ => false,
    })
}

/// What an object that a variable names was made as.
#[derive(Clone, Copy, PartialEq)]
enum Made<'a> {
    Class(&'a str),
    Array,
    Literal,
}

impl Made<'_> {
    /// Is a variable of the written type `ty` one that no check narrows? Of the class itself, but not of a base
    /// class (`const b: Base = new Sub(); if (b instanceof Sub) …`), and not where a cast says what it is.
    fn is(self, ty: Option<&TypeExpr>) -> bool {
        match (self, ty.map(|t| &t.kind)) {
            (_, None) => true,
            (Made::Class(c), Some(TypeExprKind::Named { path, .. })) => {
                matches!(path.as_slice(), [n] if n.name == c)
            }
            (Made::Array, Some(TypeExprKind::Array(_))) => true,
            _ => false,
        }
    }
}

/// The object `e` makes, if it makes one.
fn made(e: &Expr) -> Option<Made<'_>> {
    match &e.kind {
        ExprKind::Paren(e) => made(e),
        ExprKind::New { class, .. } if fresh_object(e) => match &class.kind {
            TypeExprKind::Named { path, .. } => match path.as_slice() {
                [c] => Some(Made::Class(&c.name)),
                _ => None,
            },
            _ => None,
        },
        ExprKind::Array(_) | ExprKind::NumArray(_) => Some(Made::Array),
        ExprKind::Object(_) => Some(Made::Literal),
        _ => None,
    }
}

/// Is variable `v` another name for an object that a variable which stays (`keep`) is made with, or an object
/// literal that holds one? Not where checks narrow it, which they do for a local alone ([`Made::is`]).
fn holds_kept(items: &[Item], keep: &[bool], v: &VarDecl) -> bool {
    kept_object(items, keep, v, &mut vec![]).is_some()
}

fn kept_object<'a>(
    items: &'a [Item],
    keep: &[bool],
    v: &'a VarDecl,
    seen: &mut Vec<Span>,
) -> Option<Made<'a>> {
    if seen.contains(&v.pattern.span) {
        return None;
    }
    seen.push(v.pattern.span);
    let mut init = v.init.as_ref()?;
    while let ExprKind::Paren(e) = &init.kind {
        init = e;
    }
    let uses = super::script_names::expr_free_uses(init);
    let own = bound_names(&v.pattern);
    if (uses.iter()).any(|u| u.deferred && own.contains(&u.name)) {
        return None;
    }
    let mut named = |name: &str| {
        let of = |(item, keep): (&'a Item, &bool)| match &item.kind {
            ItemKind::Var(of) if bound_names(&of.pattern).iter().any(|n| n == name) => {
                Some((of, *keep))
            }
            _ => None,
        };
        let (of, keeps) = items.iter().zip(keep).find_map(of)?;
        match of.init.as_ref().and_then(made).filter(|_| keeps) {
            Some(made) => Some(made).filter(|m| m.is(of.ty.as_deref())),
            None => kept_object(items, keep, of, seen),
        }
    };
    let made = match &init.kind {
        ExprKind::Ident(name) => named(&name.name)?,
        ExprKind::Object(_) => {
            let held = uses.iter().filter(|u| !u.deferred);
            { held }.find_map(|u| named(&u.name))?;
            Made::Literal
        }
        _ => return None,
    };
    Some(made).filter(|m| m.is(v.ty.as_deref()))
}

/// The names the functions that `init` makes refer to.
fn own_captures(init: &Expr) -> rustc_hash::FxHashSet<String> {
    super::script_names::expr_free_uses(init)
        .into_iter()
        .filter(|u| u.deferred)
        .map(|u| u.name)
        .collect()
}

/// A declared type that checks narrow: a union, `object`, `unknown` or `any`.
fn wide_type(t: &TypeExpr) -> bool {
    match &t.kind {
        TypeExprKind::Union(_) => true,
        TypeExprKind::Named { path, .. } => {
            matches!(path.as_slice(), [n] if matches!(n.name.as_str(), "object" | "Object" | "unknown" | "any"))
        }
        _ => false,
    }
}

/// The local names an export list (`export { a, b as c };`) exports: the variables among them
/// stay at module level, as an exported variable does.
fn export_listed(items: &[Item]) -> rustc_hash::FxHashSet<&str> {
    items
        .iter()
        .filter_map(|i| match &i.kind {
            ItemKind::Import(imp) if imp.from.is_empty() => Some(imp),
            _ => None,
        })
        .flat_map(|imp| imp.names.iter().map(|n| n.name.name.as_str()))
        .collect()
}

/// Does the item declare something named `main` (a function, a variable, a class, an import, …)?
/// Then the generated function can't be named `main` too (#1567).
fn binds_main(item: &Item) -> bool {
    let is_main = |i: &Ident| i.name == "main";
    match &item.kind {
        ItemKind::Function(f) => is_main(&f.sig.name),
        ItemKind::ExternFn(sig) => is_main(&sig.name),
        ItemKind::Struct(t) | ItemKind::Class(t) => is_main(&t.name),
        ItemKind::Interface(i) => is_main(&i.name),
        ItemKind::Enum(e) => is_main(&e.name),
        ItemKind::TypeAlias(t) => is_main(&t.name),
        ItemKind::Namespace(n) => is_main(&n.name),
        ItemKind::Var(v) => bound_names(&v.pattern).iter().any(|n| n == "main"),
        // An export list (`export { main };`, empty `from`) binds nothing.
        ItemKind::Import(i) => {
            !i.from.is_empty()
                && (i.namespace.as_ref().is_some_and(is_main)
                    || i.names
                        .iter()
                        .any(|n| is_main(n.alias.as_ref().unwrap_or(&n.name))))
        }
        ItemKind::Extend(_) | ItemKind::Augment(_) => false,
    }
}

/// `const f = (...xs: T[]) => …` (or a function expression): a non-generic arrow constant with
/// a rest parameter and typed parameters, which sema checks as the function `function f(...xs:
/// T[])` at module level (a function value cannot take rest arguments yet), so it stays there
/// like a function declaration.
fn rest_arrow(v: &VarDecl) -> bool {
    let Some(Expr {
        kind:
            ExprKind::Arrow {
                type_params,
                params,
                ..
            },
        ..
    }) = &v.init
    else {
        return false;
    };
    v.kind == VarKind::Const
        && v.ty.is_none()
        && matches!(v.pattern.kind, PatternKind::Ident(_))
        && type_params.is_empty()
        && params.iter().any(|p| p.rest)
        && params.iter().all(|p| p.ty.is_some())
}

/// The names a declaration pattern binds.
fn bound_names(p: &Pattern) -> Vec<String> {
    match &p.kind {
        PatternKind::Ident(i) => vec![i.name.clone()],
        PatternKind::Wildcard => vec![],
        PatternKind::Object { fields, rest } => fields
            .iter()
            .flat_map(|(_, p)| bound_names(p))
            .chain(rest.iter().map(|r| r.name.clone()))
            .collect(),
        PatternKind::Array { elems, rest } => elems
            .iter()
            .flat_map(bound_names)
            .chain(rest.iter().map(|r| r.name.clone()))
            .collect(),
        PatternKind::Default { pattern, .. } => bound_names(pattern),
    }
}
