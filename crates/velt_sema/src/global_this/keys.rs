//! What the rewrite of `globalThis` reads around a property (see the parent module): which
//! modules name it, the string constants that may be keys, the keys an asserted type lists,
//! and the names declarations bind.

use std::sync::Arc;

use rustc_hash::FxHashMap;
use velt_syntax::ast::{self, ExprKind as E, ItemKind as I, StmtKind as S};
use velt_syntax::visit::{self, Visit};

use crate::SourceModule;

pub(super) const GLOBAL_THIS: &str = "globalThis";

/// The names of `globalThis` in Node: itself, and `global`.
pub(super) fn names_global(name: &str) -> bool {
    name == GLOBAL_THIS || name == "global"
}

/// Does `module` name `globalThis` in an expression?
pub(super) fn mentions(module: &ast::Module) -> bool {
    struct Finds(bool);
    impl Visit<'_> for Finds {
        fn expr(&mut self, e: &ast::Expr) {
            self.0 |= matches!(&e.kind, E::Ident(id) if names_global(&id.name));
        }
    }
    let mut f = Finds(false);
    visit::walk_module(module, &mut f);
    f.0
}

/// The module-level string constants of `module` (`const K = "k"`, or `"k" as const`),
/// including those the parser moved into a script's generated `main`.
pub(super) fn string_consts(module: &ast::Module) -> FxHashMap<String, String> {
    let mut out = FxHashMap::default();
    let symbol_global = !binds_anywhere(module, "Symbol");
    let mut add = |v: &ast::VarDecl| {
        if let Some((n, s)) = const_key(v, symbol_global) {
            out.insert(n, s);
        }
    };
    for item in &module.items {
        match &item.kind {
            I::Var(v) => add(v),
            I::Function(f) if velt_syntax::is_script_main(&f.sig.name) => {
                for s in &f.body.stmts {
                    if let S::Var(v) = &s.kind {
                        add(v);
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// The value name a declaration statement binds: a function's, a class's, a struct's, an enum's
/// or a namespace's.
pub(super) fn item_value_name(item: &ast::Item) -> Option<String> {
    match &item.kind {
        I::Function(f) => Some(f.sig.name.name.clone()),
        I::Class(t) | I::Struct(t) => Some(t.name.name.clone()),
        I::Enum(e) => Some(e.name.name.clone()),
        I::Namespace(n) => Some(n.name.name.clone()),
        _ => None,
    }
}

/// Does `module` bind `name` anywhere, at any depth: a variable, a parameter (of a function,
/// a method, an arrow), a `catch` or `for…of` binding, a function, class, struct, enum or
/// namespace, or an import? `Symbol.for` makes a key of `globalThis` only in a module that
/// binds `Symbol` nowhere (`const_key`): a program that names something `Symbol` gets main's
/// refusal for the whole module, whatever the scopes.
pub(super) fn binds_anywhere(module: &ast::Module, name: &str) -> bool {
    struct Binds<'n> {
        name: &'n str,
        found: bool,
    }
    impl Binds<'_> {
        fn ident(&mut self, i: &ast::Ident) {
            self.found |= i.name == self.name;
        }
        fn pattern(&mut self, p: &ast::Pattern) {
            let mut names = vec![];
            pattern_names(p, &mut names);
            self.found |= names.iter().any(|n| n == self.name);
        }
        fn params(&mut self, params: &[ast::Param]) {
            self.found |= params_names(params).iter().any(|n| n == self.name);
        }
    }
    impl<'a> Visit<'a> for Binds<'_> {
        fn item(&mut self, item: &'a ast::Item) {
            match &item.kind {
                I::Function(f) => self.ident(&f.sig.name),
                I::Class(t) | I::Struct(t) => self.ident(&t.name),
                I::Enum(e) => self.ident(&e.name),
                I::Namespace(n) => self.ident(&n.name),
                I::Import(imp) => {
                    imp.namespace.iter().for_each(|n| self.ident(n));
                    for n in &imp.names {
                        self.ident(n.alias.as_ref().unwrap_or(&n.name));
                    }
                }
                _ => {}
            }
        }
        fn function(&mut self, sig: &'a ast::FnSig, _body: &'a ast::Block) {
            self.params(&sig.params);
        }
        fn stmt(&mut self, s: &'a ast::Stmt) {
            match &s.kind {
                S::ForOf { pattern, .. } => self.pattern(pattern),
                S::Try {
                    catch: Some((Some(p), _)),
                    ..
                } => self.pattern(p),
                _ => {}
            }
        }
        fn var_decl(&mut self, v: &'a ast::VarDecl) {
            self.pattern(&v.pattern);
        }
        fn expr(&mut self, e: &'a ast::Expr) {
            match &e.kind {
                E::Arrow { params, .. } => {
                    for p in params {
                        self.ident(&p.name);
                        p.pattern.iter().for_each(|pat| self.pattern(pat));
                        // `velt_syntax`'s walk doesn't go into an arrow's defaults.
                        if let Some(d) = &p.default {
                            visit::walk_expr(d, self);
                        }
                    }
                }
                E::Function(d) => {
                    self.ident(&d.sig.name);
                    self.params(&d.sig.params);
                }
                _ => {}
            }
        }
    }
    let mut b = Binds { name, found: false };
    visit::walk_module(module, &mut b);
    b.found
}

/// The index of each of `modules` by its path, the first of a path given twice.
pub(super) fn by_path(modules: &[SourceModule]) -> FxHashMap<&str, usize> {
    let mut out = FxHashMap::default();
    for (i, m) in modules.iter().enumerate() {
        out.entry(m.path.as_str()).or_insert(i);
    }
    out
}

/// The string constants module `i` sees: its own, and those it imports by name.
pub(super) fn visible_consts(
    m: &SourceModule,
    by_path: &FxHashMap<&str, usize>,
    consts: &[Arc<FxHashMap<String, String>>],
    i: usize,
) -> FxHashMap<String, String> {
    let mut out = (*consts[i]).clone();
    for item in &m.ast.items {
        let I::Import(imp) = &item.kind else { continue };
        let Some((_, path)) = m.imports.iter().find(|(spec, _)| *spec == imp.from) else {
            continue;
        };
        let Some(&from) = by_path.get(path.as_str()) else {
            continue;
        };
        for n in &imp.names {
            if let Some(v) = consts[from].get(&n.name.name) {
                let local = n.alias.as_ref().unwrap_or(&n.name);
                out.insert(local.name.clone(), v.clone());
            }
        }
    }
    out
}

/// The name and string of `const K = "k";`: a key of `globalThis` where `K` is in scope. A
/// constant declared with a type (`const K: string = "k"`) is not one, as in TypeScript, unless
/// the type is the string itself (`const K: "k" = "k"`). `Symbol.for("k")` names the registry
/// only in a module that binds `Symbol` nowhere (`symbol_global`, [`binds_anywhere`]).
pub(super) fn const_key(v: &ast::VarDecl, symbol_global: bool) -> Option<(String, String)> {
    let (ast::VarKind::Const, ast::PatternKind::Ident(n), Some(init)) =
        (v.kind, &v.pattern.kind, &v.init)
    else {
        return None;
    };
    // `const K = Symbol.for("k")`: the registry's symbol, the same one in every module.
    if let Some(k) = registry_symbol(init).filter(|_| symbol_global) {
        return v.ty.is_none().then(|| (n.name.clone(), symbol_key(&k)));
    }
    let s = string_lit(init)?;
    if !casts_keep(init, &s) {
        return None;
    }
    // A string spelled as a symbol's key would name the symbol's property: kept as a key no
    // property has, refused where it is used (`walk::key`).
    let s = match reserved_key(&s) {
        true => format!("{RESERVED}{s}"),
        false => s,
    };
    let typed_as_itself = |t: &ast::TypeExpr| matches!(&t.kind, ast::TypeExprKind::Literal(ast::SignedLit { lit: ast::Lit::Str(l), .. }) if *l == s);
    match &v.ty {
        Some(t) if !typed_as_itself(t) => None,
        _ => Some((n.name.clone(), s)),
    }
}

/// Do the casts around a constant's string `s` keep its literal type (`as const`, `as "k"`)?
/// `"k" as string` makes it a `string`, which is no key (TypeScript's TS7053).
fn casts_keep(e: &ast::Expr, s: &str) -> bool {
    match &e.kind {
        E::Paren(x) => casts_keep(x, s),
        E::Call { args, .. } if is_satisfies(e) => casts_keep(&args[0], s),
        E::Cast { expr, ty } => {
            let keeps = match &ty.kind {
                ast::TypeExprKind::Named { path, args } => {
                    args.is_empty() && path.len() == 1 && path[0].name == "const"
                }
                ast::TypeExprKind::Literal(ast::SignedLit {
                    lit: ast::Lit::Str(l),
                    ..
                }) => l == s,
                _ => false,
            };
            keeps && casts_keep(expr, s)
        }
        _ => true,
    }
}

/// `"k"`, `` `k` `` or `"k" as const`.
pub(super) fn string_lit(e: &ast::Expr) -> Option<String> {
    match &e.kind {
        E::Lit(ast::Lit::Str(s)) => Some(s.clone()),
        E::Template { quasis, exprs } if exprs.is_empty() => quasis.first().cloned(),
        E::Paren(x) | E::Cast { expr: x, .. } => string_lit(x),
        // `"k" satisfies string`: the literal keeps its type.
        E::Call { args, .. } if is_satisfies(e) => string_lit(&args[0]),
        _ => None,
    }
}

/// `k` of `Symbol.for("k")`.
fn registry_symbol(e: &ast::Expr) -> Option<String> {
    let E::Call { callee, args, .. } = &e.kind else {
        return None;
    };
    let E::Member { object, prop, .. } = &callee.kind else {
        return None;
    };
    let named_symbol =
        matches!(&object.kind, E::Ident(i) if super::global_spelling(&i.name) == "Symbol");
    match args.as_slice() {
        [k] if named_symbol && prop.name == "for" => string_lit(k),
        _ => None,
    }
}

/// The key of the property of `globalThis` that `Symbol.for(k)` names. No string key is
/// spelled with the brackets (a string key's variable is `globalThis.<key>`), so it can't be
/// mistaken for one in practice, and the registry makes it one symbol for the process.
pub(super) fn symbol_key(k: &str) -> String {
    format!("[Symbol.for({k:?})]")
}

/// The mark of a string constant spelled as a symbol's key (`const_key`), which no key has.
pub(super) const RESERVED: char = '\u{1}';

/// Is string `s` spelled as the key of a symbol's property (`[Symbol.…`)?
pub(super) fn reserved_key(s: &str) -> bool {
    s.starts_with("[Symbol.")
}

/// Is `key` the key of a symbol ([`symbol_key`])?
pub(super) fn is_symbol_key(key: &str) -> bool {
    key.starts_with("[Symbol.for(") && key.ends_with(")]")
}

/// `any` or `unknown`: an assertion that says nothing about the properties.
pub(super) fn says_nothing(t: &ast::TypeExpr) -> bool {
    matches!(&t.kind, ast::TypeExprKind::Named { path, args }
        if args.is_empty() && path.len() == 1 && matches!(path[0].name.as_str(), "any" | "unknown"))
}

/// The names parameters bind.
pub(super) fn params_names(params: &[ast::Param]) -> Vec<String> {
    let mut names: Vec<String> = params.iter().map(|p| p.name.name.clone()).collect();
    for p in params.iter().filter_map(|p| p.pattern.as_ref()) {
        pattern_names(p, &mut names);
    }
    names
}

/// The names pattern `p` binds.
pub(super) fn pattern_names(p: &ast::Pattern, out: &mut Vec<String>) {
    match &p.kind {
        ast::PatternKind::Ident(id) => out.push(id.name.clone()),
        ast::PatternKind::Wildcard => {}
        ast::PatternKind::Object { fields, rest } => {
            fields.iter().for_each(|(_, p)| pattern_names(p, out));
            out.extend(rest.iter().map(|r| r.name.clone()));
        }
        ast::PatternKind::Array { elems, rest } => {
            elems.iter().for_each(|p| pattern_names(p, out));
            out.extend(rest.iter().map(|r| r.name.clone()));
        }
        ast::PatternKind::Default { pattern, .. } => pattern_names(pattern, out),
    }
}

/// The module-level type aliases of `module` without type parameters, by name.
pub(super) fn type_aliases(module: &ast::Module) -> FxHashMap<String, ast::TypeExpr> {
    let mut out = FxHashMap::default();
    for item in &module.items {
        if let I::TypeAlias(a) = &item.kind {
            if a.generics.is_empty() {
                out.insert(a.name.name.clone(), a.ty.clone());
            }
        }
    }
    out
}

/// The property names the asserted type `t` lists, when they are a fixed set: an object type's
/// fields, or the keys of a mapped type over a union of string literals
/// (`{ [K in "a" | "b"]?: T }`), also through the module's type aliases (`aliases`).
pub(super) fn listed_keys(
    t: &ast::TypeExpr,
    aliases: &FxHashMap<String, ast::TypeExpr>,
) -> Option<Vec<String>> {
    use ast::TypeExprKind as T;
    match &t.kind {
        T::Object(fields) if !fields.is_empty() => {
            Some(fields.iter().map(|f| f.name.name.clone()).collect())
        }
        T::Mapped(m) if m.name.is_none() => literal_keys(&m.source, aliases, 0),
        T::Named { path, args } if path.len() == 1 && args.is_empty() => {
            let t = aliases.get(&path[0].name)?;
            match t.kind {
                T::Named { .. } => None,
                _ => listed_keys(t, aliases),
            }
        }
        _ => None,
    }
}

/// The strings of a string literal type or a union of them (through `aliases`).
fn literal_keys(
    t: &ast::TypeExpr,
    aliases: &FxHashMap<String, ast::TypeExpr>,
    depth: usize,
) -> Option<Vec<String>> {
    use ast::TypeExprKind as T;
    if depth > 16 {
        return None;
    }
    match &t.kind {
        T::Literal(ast::SignedLit {
            lit: ast::Lit::Str(s),
            ..
        }) => Some(vec![s.clone()]),
        T::Union(ms) => {
            let mut out = vec![];
            for m in ms {
                for k in literal_keys(m, aliases, depth + 1)? {
                    if !out.contains(&k) {
                        out.push(k);
                    }
                }
            }
            Some(out)
        }
        T::Named { path, args } if path.len() == 1 && args.is_empty() => {
            literal_keys(aliases.get(&path[0].name)?, aliases, depth + 1)
        }
        _ => None,
    }
}

/// `e satisfies T`, which the parser gives as a call of the prelude's `satisfies<T>(e)`.
fn is_satisfies(e: &ast::Expr) -> bool {
    matches!(&e.kind, E::Call { callee, args, .. }
        if args.len() == 1 && matches!(&callee.kind, E::Ident(id) if id.name == velt_common::std_hook!(satisfies)))
}
