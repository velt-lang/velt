//! An enum used as a value (`Object.values(Color)`, `for (const k in N)`, `Color[key]`, `N[0]`,
//! #6080): the object TypeScript compiles it to. Before checking, each enum of the program whose
//! name some code uses as a value gets it as a constant beside it, under a name no source can
//! spell; a numeric one also the names of its members by value:
//!
//! ```text
//! enum Dir { Up = "up" }     const <enum Dir> = { Up: Dir.Up };
//! enum N { A, B = 5 }        const <enum N> = { "0": "A", "5": "B", A: N.A, B: N.B };
//!                            const <names N>: Record<number, string> = { "0": "A", "5": "B" };
//! ```
//!
//! An enum in a function has its constants at the start of the module, named with its place too.
//!
//! The enum's name as a value is the first ([`Ctx::enum_object`]). `N[x]` reads the second, where a
//! number that is no member's gives `undefined`, as in JavaScript: written `<names N>[x]` here,
//! which is `N[x]` again where `N` is no enum, or `x` a member's name (`N[k]` with `k: keyof typeof
//! N`, [`FnCx::enum_index`]). `typeof N` is the object type of the members alone, as TypeScript's
//! keys of it are.

use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::Span;
use velt_syntax::ast::{self, ExprKind as E, ItemKind as I};
use velt_syntax::visit::{self, Visit};

use crate::ast_walk_mut::{walk_expr, MutWalk};
use crate::body::FnCx;
use crate::collect::enum_values::{enum_values, is_string_enum};
use crate::ctx::{Ctx, Item};
use crate::hir::{DefId, TyId, TyKind};
use crate::SourceModule;

const OBJECT: &str = "<enum ";
const NAMES: &str = "<names ";

/// The program with the constants of the enums it uses as values (`None`: it uses none so).
pub(crate) fn rewrite(modules: &[SourceModule]) -> Option<Vec<SourceModule>> {
    let own = || modules.iter().filter(|m| !m.is_std);
    let declared = crate::kept_scans::each("enums", modules, |_, m| {
        let mut declared = Declared::default();
        if !m.is_std {
            visit::walk_module(&m.ast, &mut declared);
        }
        declared.names
    });
    let enums = Enums {
        names: (declared.iter().flat_map(|names| names.iter()))
            .map(String::as_str)
            .collect(),
    };
    if enums.names.is_empty() {
        return None;
    }
    // The names a module exports an item under (`export { N as M }`), with the item's.
    let mut renamed: FxHashMap<&str, Vec<&str>> = FxHashMap::default();
    for i in own().flat_map(|m| &m.ast.items) {
        if let (I::Import(import), true) = (&i.kind, i.exported) {
            for n in &import.names {
                if let Some(alias) = &n.alias {
                    renamed.entry(&alias.name).or_default().push(&n.name.name);
                }
            }
        }
    }
    // The enums each module uses, by the names it has for them.
    let mut used: FxHashSet<String> = FxHashSet::default();
    let mut read: Vec<FxHashSet<String>> = vec![];
    let values = crate::kept_scans::each("enums: values", modules, |_, m| {
        let mut u = Uses::default();
        if !m.is_std {
            visit::walk_module(&m.ast, &mut u);
        }
        let values = u.named.into_iter().filter(|(_, (n, members))| n > members);
        values.map(|(name, _)| name).collect::<Vec<String>>()
    });
    for (m, values) in modules.iter().zip(&values) {
        let mut here = FxHashSet::default();
        for name in values.iter() {
            let sources = enums.named_by(&m.ast, name, &renamed);
            if !sources.is_empty() {
                here.insert(name.clone());
                used.extend(sources.into_iter().map(str::to_string));
            }
        }
        read.push(here);
    }
    if used.is_empty() {
        return None;
    }
    let used = Arc::new(used);
    let work: Vec<_> = (modules.iter().zip(read).enumerate())
        .filter(|(_, (m, _))| !m.is_std)
        .map(|(i, (m, read))| (i, m, (read, used.clone())))
        .collect();
    let made = crate::kept_scans::map("enums: made", &work, |(_, m, (read, used))| {
        with_constants(m, read, used)
    });
    let mut out = modules.to_vec();
    for ((i, ..), made) in work.iter().zip(&made) {
        if let Some(made) = made.as_ref() {
            out[*i] = made.clone();
        }
    }
    Some(out)
}

/// `m`, which has the names `read` for enums it uses as values, with the constants of those of its
/// own enums that are `used` so somewhere (`None`: nothing changes).
fn with_constants(
    m: &SourceModule,
    read: &FxHashSet<String>,
    used: &FxHashSet<String>,
) -> Option<SourceModule> {
    // Those of enums in functions first: a function may run before the items after it.
    let mut inner = Inner { used, made: vec![] };
    visit::walk_module(&m.ast, &mut inner);
    let made = inner.made;
    let is_used = |i: &ast::Item| matches!(&i.kind, I::Enum(e) if used.contains(&e.name.name));
    if read.is_empty() && made.is_empty() && !m.ast.items.iter().any(is_used) {
        return None;
    }
    let mut m = m.clone();
    let ast = Arc::make_mut(&mut m.ast);
    if !read.is_empty() {
        ast.items.iter_mut().for_each(|i| Rw(read).item(i));
    }
    let mut items = made;
    for i in std::mem::take(&mut ast.items) {
        let made = match &i.kind {
            I::Enum(e) if used.contains(&e.name.name) => constants(e, i.span, false),
            _ => vec![],
        };
        items.push(i);
        items.extend(made);
    }
    ast.items = items;
    Some(m)
}

/// The names of a module's enums, also of those in functions.
#[derive(Default)]
struct Declared {
    names: Vec<String>,
}

impl<'a> Visit<'a> for Declared {
    fn item(&mut self, item: &'a ast::Item) {
        if let I::Enum(e) = &item.kind {
            self.names.push(e.name.name.clone());
        }
    }
}

/// The names of the program's enums.
struct Enums<'a> {
    names: FxHashSet<&'a str>,
}

impl<'a> Enums<'a> {
    /// The enums that `name` (`N`, or `ns.N`) may be in module `m`, by the names of their
    /// declarations: as declared, imported (`import { N as M }`) or exported under another name.
    fn named_by(
        &self,
        m: &'a ast::Module,
        name: &str,
        renamed: &FxHashMap<&'a str, Vec<&'a str>>,
    ) -> Vec<&'a str> {
        let mut todo: Vec<&str> = vec![];
        let (ns, last) = match name.split_once('.') {
            Some((ns, n)) => (Some(ns), n),
            None => (None, name),
        };
        for i in &m.items {
            let I::Import(import) = &i.kind else { continue };
            let is_ns = |n: &str| import.namespace.as_ref().is_some_and(|x| x.name == n);
            match ns {
                Some(ns) if is_ns(ns) => todo.push(last),
                Some(_) => {}
                None => todo.extend((import.names.iter()).filter_map(|n| {
                    let local = n.alias.as_ref().unwrap_or(&n.name);
                    (local.name == last).then_some(n.name.name.as_str())
                })),
            }
        }
        if ns.is_none() {
            todo.push(last);
        }
        let mut seen: Vec<&str> = vec![];
        while let Some(n) = todo.pop() {
            if seen.contains(&n) {
                continue;
            }
            seen.push(n);
            todo.extend(renamed.get(n).into_iter().flatten());
        }
        // A default import may be any enum.
        if seen.contains(&"default") {
            return self.names.iter().copied().collect();
        }
        let all = self.names.iter().copied();
        all.filter(|n| seen.contains(n)).collect()
    }
}

/// The constants of the enums in functions.
struct Inner<'u> {
    used: &'u FxHashSet<String>,
    made: Vec<ast::Item>,
}

impl<'a> Visit<'a> for Inner<'_> {
    fn stmt(&mut self, s: &'a ast::Stmt) {
        if let ast::StmtKind::Item(i) = &s.kind {
            if let I::Enum(e) = &i.kind {
                if self.used.contains(&e.name.name) {
                    self.made.extend(constants(e, i.span, true));
                }
            }
        }
    }
}

/// [`crate::init_this::rewrite`], then [`rewrite`].
pub(crate) fn after_initializers(
    modules: &[SourceModule],
    looks: &crate::to_rewrite::Looks,
) -> Option<Vec<SourceModule>> {
    let inits = crate::init_this::rewrite(modules, looks);
    rewrite(inits.as_deref().unwrap_or(modules)).or(inits)
}

/// Per name, `N` or `ns.N`: how often it is an expression, and how often the object of a member
/// (`N.A`, which needs no object).
#[derive(Default)]
struct Uses {
    named: std::collections::BTreeMap<String, (u32, u32)>,
}

impl<'a> Visit<'a> for Uses {
    fn expr(&mut self, e: &'a ast::Expr) {
        match &e.kind {
            E::Ident(id) => self.named.entry(id.name.clone()).or_default().0 += 1,
            E::Member { object, .. } => {
                if let E::Ident(id) = &object.kind {
                    self.named.entry(id.name.clone()).or_default().1 += 1;
                }
                if let Some(name) = through(object) {
                    self.named.entry(name).or_default().1 += 1;
                }
                if let Some(name) = through(e) {
                    self.named.entry(name).or_default().0 += 1;
                }
            }
            _ => {}
        }
    }
}

/// `ns.N` of the expression `ns.N`.
fn through(e: &ast::Expr) -> Option<String> {
    let E::Member { object, prop, .. } = &e.kind else {
        return None;
    };
    match &object.kind {
        E::Ident(ns) => Some(format!("{}.{}", ns.name, prop.name)),
        _ => None,
    }
}

/// `N[x]` as `<names N>[x]` for the names a module has for enums (module docs).
struct Rw<'a>(&'a FxHashSet<String>);

impl MutWalk for Rw<'_> {
    fn expr(&mut self, e: &mut ast::Expr) {
        if let E::Index { object, index, .. } = &mut e.kind {
            let named = matches!(index.kind, E::Lit(ast::Lit::Str(_)));
            let name = match &object.kind {
                E::Ident(id) => Some(id.name.clone()),
                _ => through(object),
            };
            if let Some(name) = name.filter(|n| !named && self.0.contains(n)) {
                let id = ast::Ident {
                    name: format!("{NAMES}{name}>"),
                    span: object.span,
                };
                object.kind = E::Ident(id);
            }
        }
        walk_expr(self, e);
    }
}

/// The name of a constant of enum `e`, one in a function with where it is.
fn constant_name(prefix: &str, e: &ast::EnumDecl, inner: bool) -> String {
    match inner {
        true => format!("{prefix}{}@{}>", e.name.name, e.name.span.lo),
        false => format!("{prefix}{}>", e.name.name),
    }
}

/// The constants of enum `e` (module docs), one in a function if `inner`: they name it from
/// where it is. None when a member's value is an error.
fn constants(e: &ast::EnumDecl, span: Span, inner: bool) -> Vec<ast::Item> {
    let at = e.name.span;
    let mk = |kind| ast::Expr {
        id: ast::NodeId(u32::MAX),
        kind,
        span: at,
    };
    let ident = |name: String| ast::Ident { name, span: at };
    let text = |s: &str| mk(E::Lit(ast::Lit::Str(s.to_string())));
    let strings = is_string_enum(e);
    let (mut object, mut names, mut seen) = (vec![], vec![], vec![]);
    for (v, value) in e.variants.iter().zip(enum_values(e)) {
        let name = &v.name.name;
        let member = mk(E::Member {
            object: Box::new(mk(E::Ident(e.name.clone()))),
            prop: v.name.clone(),
            optional: false,
        });
        object.push(ast::ObjectProp::KeyValue(ident(name.clone()), member));
        if strings {
            continue;
        }
        let Some(value) = value.filter(|v| !seen.contains(v)) else {
            return vec![];
        };
        seen.push(value);
        let key = || ident(value.to_string());
        object.push(ast::ObjectProp::KeyValue(key(), text(name)));
        names.push(ast::ObjectProp::KeyValue(key(), text(name)));
    }
    let constant = |name: String, ty, props| ast::Item {
        kind: I::Var(ast::VarDecl {
            kind: ast::VarKind::Const,
            pattern: ast::Pattern {
                id: ast::NodeId(u32::MAX),
                kind: ast::PatternKind::Ident(ident(name)),
                span: at,
            },
            ty,
            init: Some(mk(E::Object(props))),
            span: at,
            c_const: false,
            c_global: None,
        }),
        exported: false,
        span,
    };
    let mut out = vec![constant(constant_name(OBJECT, e, inner), None, object)];
    if !strings {
        let named = |n: &str, args| ast::TypeExpr {
            kind: ast::TypeExprKind::Named {
                path: vec![ident(n.to_string())],
                args,
            },
            span: at,
        };
        let args = vec![named("number", vec![]), named("string", vec![])];
        let ty = Some(named("Record", args));
        out.push(constant(
            constant_name(NAMES, e, inner),
            ty.map(Box::new),
            names,
        ));
    }
    out
}

impl Ctx<'_> {
    /// The enum `d` is, one a program declares.
    pub(crate) fn declared_enum(&self, d: DefId) -> Option<&ast::EnumDecl> {
        self.enum_info(d).filter(|e| !e.is_union)?.decl
    }

    /// The constant with the object of enum `d` (`names`: of its members' names).
    fn enum_constant(&self, d: DefId, prefix: &str) -> Option<DefId> {
        let e = self.declared_enum(d)?;
        let file = e.name.span.file;
        let module = self.modules.iter().position(|m| m.file == file)?;
        let own = self.scopes[module].items.get(&e.name.name);
        let inner = !matches!(own, Some(Item::Def(x)) if *x == d);
        let name = constant_name(prefix, e, inner);
        match self.scopes[module].items.get(&name) {
            Some(Item::Def(d)) => Some(*d),
            _ => None,
        }
    }

    pub(crate) fn enum_object(&self, d: DefId) -> Option<DefId> {
        self.enum_constant(d, OBJECT)
    }

    /// The type `typeof N` of enum `d`: its members.
    pub(crate) fn enum_object_type(&mut self, d: DefId) -> Option<TyId> {
        let decl = self.declared_enum(d)?;
        let names: Vec<String> = decl.variants.iter().map(|v| v.name.name.clone()).collect();
        let file = decl.name.span.file;
        let module = self.modules.iter().position(|m| m.file == file)?;
        let ty = self.ty.intern(TyKind::Adt(d, vec![]));
        let fields: Vec<(String, TyId)> = names.into_iter().map(|n| (n, ty)).collect();
        Some(self.anon_type(&fields, module))
    }
}

/// The name `N` of `<names N>`.
pub(crate) fn names_of(name: &str) -> Option<&str> {
    name.strip_prefix(NAMES)?.strip_suffix('>')
}

impl FnCx<'_, '_> {
    /// `<names N>` as a value: its constant, or else what `N` is.
    pub(crate) fn enum_names(&mut self, id: &ast::Ident) -> Result<DefId, ast::Ident> {
        let name = names_of(&id.name).unwrap_or(&id.name);
        let plain = ast::Ident {
            name: name.to_string(),
            span: id.span,
        };
        if self.lookup_local(name, id.span).is_some() {
            return Err(plain);
        }
        match self.cx.lookup_item_at(self.module, name, id.span) {
            Some(Item::Def(d)) if self.cx.declared_enum(d).is_some() => {
                self.cx.enum_constant(d, NAMES).ok_or(plain)
            }
            _ => Err(plain),
        }
    }

    /// `object[index]` with `object` a `<names N>`: `N[index]` where `N` is no numeric enum or
    /// `index` is a string, and an `index` of the enum itself (`N[N.A]`) as the number it is.
    pub(crate) fn enum_index(
        &mut self,
        object: &ast::Expr,
        index: &ast::Expr,
    ) -> Option<(ast::Expr, ast::Expr)> {
        let E::Ident(id) = &object.kind else {
            return None;
        };
        names_of(&id.name)?;
        let plain = |id: ast::Ident| ast::Expr {
            kind: E::Ident(id),
            ..object.clone()
        };
        let table = match self.enum_names(id) {
            Ok(_) => id.clone(),
            Err(n) => return Some((plain(n), index.clone())),
        };
        let t = self.trial_type(index)?;
        if self.cx.declared_enum_type(t) {
            let number = ast::TypeExpr {
                kind: ast::TypeExprKind::Named {
                    path: vec![ast::Ident {
                        name: "number".to_string(),
                        span: index.span,
                    }],
                    args: vec![],
                },
                span: index.span,
            };
            let kind = E::Cast {
                expr: Box::new(index.clone()),
                ty: Box::new(number),
            };
            return Some((
                plain(table),
                ast::Expr {
                    kind,
                    ..index.clone()
                },
            ));
        }
        let number = |t: TyId| matches!(self.cx.ty.kind(t), TyKind::Int(_) | TyKind::Float(_));
        match number(t) {
            true => None,
            false => {
                let name = names_of(&table.name)?.to_string();
                let id = ast::Ident {
                    name,
                    span: table.span,
                };
                Some((plain(id), index.clone()))
            }
        }
    }
}

impl Ctx<'_> {
    fn declared_enum_type(&self, t: TyId) -> bool {
        matches!(self.ty.kind(t), TyKind::Adt(d, _) if self.declared_enum(*d).is_some())
    }
}
