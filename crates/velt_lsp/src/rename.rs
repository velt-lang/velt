//! Rename, for locals, parameters and items (functions, types, constants) declared in the program's own
//! modules. What a rename changes is either
//!
//! - what the name denotes, wherever it is written with that name: at its declaration, in the imports and
//!   re-exports that bring it by its own name, and at the uses of those, in every module; or
//! - where the cursor is at a name an import gives it (`import { f as x }`, `import x from`, and
//!   `import { g }` of a module that exports `f as g`): that local name, in this module only.
//!
//! A rename is right or refused with the reason, never half. Whatever was edited, it is held against one
//! rule before it is given: with the edits made and the files read again, every name denotes what it did
//! (`Renamed::is_the_same`), and the name at the cursor is the new one. Then the edited program is checked
//! ([`is_right`]).

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;

use velt_common::{SourceMap, Span};
use velt_sema::ide::{DefKind, DefRef};
use velt_syntax::ast::{self, ExprKind as E, ItemKind as I};
use velt_syntax::visit::{self, Visit};

use crate::analysis::Analysis;
use crate::index;
use crate::references::{declarations, named_at, uses};

mod checked;
mod indirect;
mod same;
mod type_parameters;

pub use checked::is_right;
pub(crate) use same::parsed_as;

/// The texts of a rename, and where what it renames is declared, or why there is none.
type Rename = Result<(Vec<(Span, String)>, Span), String>;

/// The texts that rename the definition at `offset` to `new_name`, and where that is declared, or why it
/// cannot be renamed.
pub fn rename(analysis: &Analysis, offset: u32, new_name: &str) -> Rename {
    let named = named_at(analysis, offset);
    if let Some(key) = index_key(analysis, offset).filter(|_| named.is_none()) {
        return match is_name(new_name) {
            true => Ok((vec![(key.span, new_name.to_string())], key.span)),
            false => Err(format!("`{new_name}` cannot be a name")),
        };
    }
    let of_prelude = || {
        let ide = analysis.ide.as_ref()?;
        let visible = ide.scope_at(analysis.file(), offset);
        visible
            .into_iter()
            .find(|(n, d)| n == new_name && d.kind.is_type() && analysis.is_std(d.module))
    };
    let of_types = || !is_type_name(new_name) || of_prelude().is_some();
    // Sema has no reference for one, but may have the function's for the whole of an overload.
    if let Some(edits) = type_parameters::rename(analysis, offset, new_name) {
        return match is_name(new_name) && !of_types() {
            true => edits,
            false => Err(format!("`{new_name}` cannot be a name")),
        };
    }
    let before = same::resolved(analysis, &HashMap::new());
    // A shorthand `{ x }` names a property too.
    let (def, alias) = match named.filter(|(d, _)| can_be_renamed(d)) {
        Some(named) => named,
        None => match (
            beside(analysis, offset).or_else(|| indirect::at(analysis, &before, offset)),
            named_at(analysis, offset),
        ) {
            (Some(def), _) => (def, None),
            (None, named) => named.ok_or("there is no symbol to rename here")?,
        },
    };
    check_kind(analysis, &def)?;
    if !is_name(new_name) || def.kind.is_type() && of_types() {
        return Err(format!("`{new_name}` cannot be a name"));
    }
    let file = analysis.file();
    let ide = analysis
        .ide
        .as_ref()
        .ok_or("the program has not been analyzed")?;
    let declared = declarations(analysis, &def);
    let mut what = Renamed {
        analysis,
        refs: uses(ide, &def, &declared),
        name: analysis.snippet(def.span),
        declared,
        def,
        places: Default::default(),
    };
    indirect::add(&mut what, &before);
    what.starts_nothing(new_name)?;
    let edits = match what.local_import(offset, alias) {
        Some(import) => what.local(import, new_name)?,
        None => what.everywhere(new_name)?,
    };
    let at_cursor = |at: &Span| at.file == file && at.lo <= offset && offset <= at.hi;
    if !edits.iter().any(|(at, _)| at_cursor(at)) {
        return Err(format!(
            "this is another name of `{}`: rename it where it is exported",
            what.name
        ));
    }
    what.is_the_same(&before, &edits, new_name)?;
    Ok((edits, what.def.span))
}

/// The names that modules no longer export after `edits`, each with its module's file. A type in an
/// exported namespace is reached by the namespace's name.
pub fn exports_lost(analysis: &Analysis, edits: &[(Span, String)]) -> Vec<(PathBuf, String)> {
    let mut lost = vec![];
    for (at, text) in edits {
        let Some(module) = analysis.modules.iter().find(|m| m.file == at.file) else {
            continue;
        };
        let changed = |id: &ast::Ident| (id.span == *at).then(|| id.name.clone());
        let name = module.ast.items.iter().find_map(|item| match &item.kind {
            // `export { a }` and `export { a as b }`: what others see is written last.
            I::Import(i) if item.exported => {
                (i.names.iter()).find_map(|n| changed(n.alias.as_ref().unwrap_or(&n.name)))
            }
            I::Namespace(n) if item.exported && item.span.lo <= at.lo && at.hi <= item.span.hi => {
                Some(n.name.name.clone())
            }
            _ if item.exported => index::item_names(item).into_iter().find_map(changed),
            _ => None,
        });
        // `new as old` keeps the name for others.
        let kept = |name: &String| text.rsplit(' ').next() == Some(name);
        let path = &analysis.sm.get(at.file).path;
        lost.extend(name.filter(|n| !kept(n)).map(|name| (path.clone(), name)));
    }
    lost
}

/// The key's name of an index signature at `offset` (`text` of `[text: string]: number`). Nothing can use it,
/// so a rename changes it alone.
fn index_key(analysis: &Analysis, offset: u32) -> Option<&ast::Ident> {
    struct Keys<'a>(u32, Option<&'a ast::Ident>);
    impl<'a> Visit<'a> for Keys<'a> {
        fn ty(&mut self, t: &'a ast::TypeExpr) {
            if let ast::TypeExprKind::IndexSig { key, .. } = &t.kind {
                let at = key.name.span;
                if at.lo <= self.0 && self.0 <= at.hi {
                    self.1 = Some(&key.name);
                }
            }
        }
    }
    let mut keys = Keys(offset, None);
    visit::walk_module(&analysis.module().ast, &mut keys);
    keys.1
}

/// What else is named at `offset`, by the same letters, that can be renamed.
fn beside(analysis: &Analysis, offset: u32) -> Option<DefRef> {
    let names = analysis.ide.as_ref()?.names_in(analysis.file());
    let here = names.filter(|(s, _)| s.lo <= offset && offset <= s.hi);
    let (_, def) = here.min_by_key(|(s, d)| (s.hi - s.lo, !can_be_renamed(d)))?;
    can_be_renamed(def).then(|| def.clone())
}

fn can_be_renamed(def: &DefRef) -> bool {
    matches!(
        def.kind,
        DefKind::Local
            | DefKind::Parameter
            | DefKind::Function
            | DefKind::Struct
            | DefKind::Class
            | DefKind::Interface
            | DefKind::Enum
            | DefKind::TypeAlias
            | DefKind::Constant
    ) && def.name != "this"
        && def.span != Span::DUMMY
}

fn check_kind(analysis: &Analysis, def: &DefRef) -> Result<(), String> {
    if !can_be_renamed(def) {
        return Err(format!("`{}` cannot be renamed", def.name));
    }
    if analysis.is_std(def.module) {
        return Err(format!(
            "`{}` is declared in the standard library",
            def.name
        ));
    }
    if (analysis.modules.get(def.module)).is_some_and(|m| m.is_dependency()) {
        return Err(format!("`{}` is declared in another package", def.name));
    }
    Ok(())
}

/// A name of an import (or of a re-export or an export list), with the module it is of.
#[derive(Clone, Copy)]
struct Name<'a> {
    item: &'a ast::Item,
    import: &'a ast::Import,
    name: &'a ast::Ident,
    alias: Option<&'a ast::Ident>,
}

impl<'a> Name<'a> {
    /// What the importing module calls it, or the re-exporting one exports it as.
    fn given(&self) -> &'a ast::Ident {
        self.alias.unwrap_or(self.name)
    }

    /// `import { … } from`, `import x from`: it binds a name in its module.
    fn binds(&self) -> bool {
        !self.item.exported
    }

    /// `export { … }` of the module's own names.
    fn is_list(&self) -> bool {
        self.item.exported && self.import.from.is_empty()
    }

    /// Is the name of the module it comes from written, apart from the one given? (Not the
    /// `default` of `import x from`.)
    fn writes_both(&self) -> bool {
        self.alias.is_some_and(|a| a.span != self.name.span)
    }
}

/// The names in the imports and exports of module `m`.
fn names_of(analysis: &Analysis, m: usize) -> impl Iterator<Item = Name<'_>> {
    let items = analysis.modules[m].ast.items.iter();
    items.flat_map(|item| {
        let import = match &item.kind {
            I::Import(import) => Some(import),
            _ => None,
        };
        import.into_iter().flat_map(move |import| {
            import.names.iter().map(move |n| Name {
                item,
                import,
                name: &n.name,
                alias: n.alias.as_ref(),
            })
        })
    })
}

struct Renamed<'a> {
    analysis: &'a Analysis,
    def: DefRef,
    declared: Vec<Span>,
    /// Where it is named.
    refs: Vec<Span>,
    /// As its declaration writes it.
    name: &'a str,
    /// Those of the modules looked at so far.
    places: RefCell<HashMap<usize, Rc<Places>>>,
}

type Edits = Result<Vec<(Span, String)>, String>;

impl<'a> Renamed<'a> {
    /// The import that gives the name at `offset` (which is `alias`, if one is there), if that name is
    /// this module's own.
    fn local_import(&self, offset: u32, alias: Option<&ast::Ident>) -> Option<Name<'a>> {
        let root = self.analysis.root;
        let mut imports = names_of(self.analysis, root).filter(|n| n.binds());
        if let Some(alias) = alias {
            return imports.find(|n| n.given().span == alias.span);
        }
        let file = self.analysis.file();
        let here = (self.refs.iter())
            .find(|s| s.file == file && s.lo <= offset && offset <= s.hi)
            .copied()?;
        let mut imports = imports.filter(|n| self.refs.contains(&n.name.span));
        let import = match names_of(self.analysis, root).find(|n| n.name.span == here) {
            // At the other module's name.
            Some(n) if n.writes_both() => return None,
            Some(n) if n.binds() => n,
            _ => {
                let written = self.analysis.snippet(here);
                imports.find(|n| n.given().name == written && !self.is_member(root, here))?
            }
        };
        let exports = self.exporters();
        let own = import.alias.is_none()
            && import.name.name == self.name
            && self.target(root, import.import).is_some_and(|t| exports[t]);
        (!own).then_some(import)
    }

    fn target(&self, m: usize, import: &ast::Import) -> Option<usize> {
        index::import_target(self.analysis, m, &import.from)
    }

    /// Per module: does it export the definition under its own name?
    fn exporters(&self) -> Vec<bool> {
        let modules = &self.analysis.modules;
        let mut exports = vec![false; modules.len()];
        let own = &modules[self.def.module].ast.items;
        exports[self.def.module] = own.iter().any(|item| {
            let names = index::item_names(item);
            item.exported && names.iter().any(|n| self.declared.contains(&n.span))
        });
        let as_it_is = |n: &Name| n.alias.is_none() && n.name.name == self.name;
        loop {
            let mut more = false;
            for m in 0..modules.len() {
                if exports[m] || analysis_is_library(self.analysis, m) {
                    continue;
                }
                let local = m == self.def.module || self.imports_as_it_is(m, &exports);
                let of_all = |item: &ast::Item| match &item.kind {
                    I::Import(i) => {
                        item.exported && i.all && self.target(m, i).is_some_and(|t| exports[t])
                    }
                    _ => false,
                };
                exports[m] = modules[m].ast.items.iter().any(of_all)
                    || names_of(self.analysis, m).any(|n| {
                        as_it_is(&n)
                            && self.refs.contains(&n.name.span)
                            && match n.is_list() {
                                true => local,
                                false => {
                                    !n.binds()
                                        && self.target(m, n.import).is_some_and(|t| exports[t])
                                }
                            }
                    });
                more |= exports[m];
            }
            if !more {
                return exports;
            }
        }
    }

    /// Does module `m` import it by its own name?
    fn imports_as_it_is(&self, m: usize, exports: &[bool]) -> bool {
        names_of(self.analysis, m).any(|n| {
            n.binds()
                && n.alias.is_none()
                && n.name.name == self.name
                && self.target(m, n.import).is_some_and(|t| exports[t])
        })
    }

    fn places(&self, m: usize) -> Rc<Places> {
        let mut places = self.places.borrow_mut();
        let of = || Rc::new(Places::of(self.analysis, m));
        places.entry(m).or_insert_with(of).clone()
    }

    /// Is `at`, in module `m`, a later part of a path (`ns.f`)?
    fn is_member(&self, m: usize, at: Span) -> bool {
        self.places(m).members.contains_key(&at)
    }

    /// Refuses the name of the function a program starts with, which is one by its name alone, whatever
    /// calls it. In a script, whose statements the parser makes the start, `main` is a name like others.
    fn starts_nothing(&self, new: &str) -> Result<(), String> {
        let mut functions = (self.analysis.modules[self.def.module].ast.items.iter()).filter_map(
            |item| match &item.kind {
                I::Function(f) => Some(&f.sig.name),
                _ => None,
            },
        );
        let is_script = functions.clone().any(velt_syntax::is_script_main);
        let is_function = functions.any(|name| name.span == self.def.span);
        match !is_script && is_function && (new == "main" || self.name == "main") {
            true => Err("a program starts with the function `main`".into()),
            false => Ok(()),
        }
    }

    /// `import` gives it a local name: that one, here only.
    fn local(&self, import: Name, new: &str) -> Edits {
        let root = self.analysis.root;
        let old = &import.given().name;
        if let Some(target) = self.target(root, import.import) {
            self.has_one_meaning(target, &import.name.name, true)?;
        }
        self.has_one_meaning(self.def.module, self.name, false)?;
        let file = self.analysis.file();
        let places = self.places(root);
        let mut edits = vec![match import.alias {
            Some(alias) => (alias.span, new.to_string()),
            None => (import.name.span, format!("{old} as {new}")),
        }];
        let listed: Vec<Name> = names_of(self.analysis, root).collect();
        for &at in self.refs.iter().filter(|s| s.file == file) {
            if at == edits[0].0 || self.analysis.snippet(at) != old || self.is_member(root, at) {
                continue;
            }
            match listed.iter().find(|n| n.name.span == at) {
                Some(n) if !n.is_list() => {}
                // What is exported keeps its name.
                Some(n) if n.alias.is_none() => edits.push((at, format!("{new} as {old}"))),
                Some(_) => edits.push((at, new.to_string())),
                None => edits.push((at, places.text(at, old, new)?)),
            }
        }
        Ok(edits)
    }

    /// The definition itself, wherever its own name is written.
    fn everywhere(&self, new: &str) -> Edits {
        self.has_one_meaning(self.def.module, self.name, false)?;
        // A declared namespace exports its types as members. They keep
        // their own names even through an import that renames the namespace.
        let namespace_type = self.def.kind.is_type()
            && self.analysis.modules[self.def.module]
                .ast
                .items
                .iter()
                .any(|i| {
                    let at = self.def.span;
                    (matches!(i.kind, I::Namespace(_))
                        || matches!(&i.kind, I::Augment(a) if a.module.is_none()))
                        && i.span.lo <= at.lo
                        && at.hi <= i.span.hi
                });
        let exports = self.exporters();
        let mut edits: Vec<(Span, String)> = vec![];
        for (m, module) in self.analysis.modules.iter().enumerate() {
            let here: Vec<Span> = (self.refs.iter().copied())
                .filter(|s| s.file == module.file && self.analysis.snippet(*s) == self.name)
                .collect();
            if here.is_empty() {
                continue;
            }
            let places = self.places(m);
            let own = m == self.def.module || self.imports_as_it_is(m, &exports);
            let listed: Vec<Name> = names_of(self.analysis, m).collect();
            let given_here = |n: &Name| {
                n.binds() && n.given().name == self.name && self.refs.contains(&n.name.span)
            };
            for at in here {
                if let Some(n) = listed.iter().find(|n| n.name.span == at) {
                    let of_module = || self.target(m, n.import).is_some_and(|t| exports[t]);
                    let changes = match n.is_list() {
                        true => own,
                        false => n.name.name == self.name && of_module(),
                    };
                    if changes {
                        edits.push((at, new.to_string()));
                    }
                } else if namespace_type && self.is_member(m, at) {
                    edits.push((at, new.to_string()));
                } else if self.is_member(m, at) && m != self.def.module {
                    let first = places.members.get(&at).and_then(|f| f.as_deref());
                    match first.and_then(|ns| self.namespace(m, ns)) {
                        Some(from) if exports[from] => edits.push((at, new.to_string())),
                        // Another module's name for it, which stays.
                        Some(_) => {}
                        None => {
                            return Err(format!(
                                "`{}` is reached through a namespace that another module makes",
                                self.name
                            ))
                        }
                    }
                } else if own {
                    edits.push((at, places.text(at, self.name, new)?));
                } else if !listed.iter().any(given_here) {
                    return Err(format!("a use of `{}` cannot be followed", self.name));
                }
            }
        }
        Ok(edits)
    }

    /// The module that module `m` imports as the namespace `name`.
    fn namespace(&self, m: usize, name: &str) -> Option<usize> {
        let mut items = self.analysis.modules[m].ast.items.iter();
        items.find_map(|item| match &item.kind {
            I::Import(i) if !item.exported => {
                let ns = i.namespace.as_ref().filter(|ns| ns.name == name);
                ns.and_then(|_| self.target(m, i))
            }
            _ => None,
        })
    }

    /// Refuses a name that is a type's and a value's (`type T` beside `const T`): a use of one doesn't say
    /// what becomes of the other.
    fn has_one_meaning(&self, m: usize, name: &str, exported: bool) -> Result<(), String> {
        let items = index::module_items(self.analysis, m, exported);
        let named = items.iter().filter(|d| d.name == name);
        let kinds: HashSet<_> = named
            .filter_map(|d| Some(std::mem::discriminant(&d.item()?.kind)))
            .collect();
        let namespaces = &self.analysis.modules[m].ast.items;
        let is_namespace = namespaces
            .iter()
            .any(|i| matches!(&i.kind, I::Namespace(n) if n.name.name == name));
        if kinds.len() + usize::from(is_namespace) > 1 {
            return Err(format!(
                "`{name}` names more than one thing (a type and a value, say): rename each by hand"
            ));
        }
        Ok(())
    }
}

fn analysis_is_library(analysis: &Analysis, m: usize) -> bool {
    analysis.is_std(m) || analysis.modules[m].is_dependency()
}

/// The places of a module where a name says more than what it denotes.
#[derive(Default)]
struct Places {
    /// `{ x }`, in an object or a pattern: the property's name too.
    shorthands: HashSet<Span>,
    /// `<Card>`: a small first letter makes it an element of the page.
    tags: HashSet<Span>,
    /// `constructor(readonly x: number)`: a field's name too.
    fields: HashSet<Span>,
    /// `f` of `ns.f`, `ns?.f` and `<ns.f>`, as a value and as a type, with the name before it where
    /// that is all.
    members: HashMap<Span, Option<String>>,
}

impl Places {
    fn of(analysis: &Analysis, m: usize) -> Places {
        let mut places = Places::default();
        visit::walk_module(&analysis.modules[m].ast, &mut places);
        places
    }

    /// What stands at `at` instead of `old`.
    fn text(&self, at: Span, old: &str, new: &str) -> Result<String, String> {
        if self.fields.contains(&at) {
            return Err(format!("`{old}` is a field too (`this.{old}`)"));
        }
        if self.tags.contains(&at) && new.starts_with(|c: char| c.is_ascii_lowercase()) {
            return Err(format!(
                "`<{old}>` would become `<{new}>`, an element of the page: a component's name begins with a capital"
            ));
        }
        Ok(match self.shorthands.contains(&at) {
            true => format!("{old}: {new}"),
            false => new.to_string(),
        })
    }

    fn path(&mut self, path: &[ast::Ident]) {
        for (i, id) in path.iter().enumerate().skip(1) {
            let first = (i == 1).then(|| path[0].name.clone());
            self.members.insert(id.span, first);
        }
    }

    /// The shorthands of `p`. The walk of a module doesn't visit the default values in it.
    fn pattern(&mut self, p: &ast::Pattern) {
        visit::walk_pattern(p, self);
        self.shorthands_of(p);
    }

    /// The names of `el` and of the elements in it, which aren't expressions of their own.
    fn tags_of(&mut self, el: &ast::JsxElement) {
        for name in el.name.iter().chain(&el.closing_name) {
            match name {
                ast::JsxName::Ident(i) => {
                    self.tags.insert(i.span);
                }
                ast::JsxName::Member(path) => self.path(path),
                ast::JsxName::Namespaced(..) => {}
            }
        }
        for attr in &el.attrs {
            if let ast::JsxAttr::Named {
                value: Some(ast::JsxAttrValue::Element(inner)),
                ..
            } = attr
            {
                self.tags_of(inner);
            }
        }
        for child in &el.children {
            if let ast::JsxChild::Element(inner) = child {
                self.tags_of(inner);
            }
        }
    }

    fn shorthands_of(&mut self, p: &ast::Pattern) {
        match &p.kind {
            ast::PatternKind::Ident(_) | ast::PatternKind::Wildcard => {}
            ast::PatternKind::Object { fields, .. } => {
                for (key, p) in fields {
                    let of = match &p.kind {
                        ast::PatternKind::Default { pattern, .. } => pattern,
                        _ => p,
                    };
                    if matches!(&of.kind, ast::PatternKind::Ident(i) if i.span == key.span) {
                        self.shorthands.insert(key.span);
                    }
                    self.shorthands_of(p);
                }
            }
            ast::PatternKind::Array { elems, .. } => {
                elems.iter().for_each(|p| self.shorthands_of(p));
            }
            ast::PatternKind::Default { pattern, .. } => self.shorthands_of(pattern),
        }
    }
}

impl<'a> Visit<'a> for Places {
    fn item(&mut self, item: &'a ast::Item) {
        match &item.kind {
            I::Class(t) | I::Struct(t) => {
                let params = t.constructor.iter().flat_map(|c| &c.sig.params);
                let params: HashSet<Span> = params.map(|p| p.name.span).collect();
                let fields = t.fields.iter().map(|f| f.name.span);
                self.fields.extend(fields.filter(|s| params.contains(s)));
            }
            _ => {}
        }
    }

    fn function(&mut self, sig: &'a ast::FnSig, _: &'a ast::Block) {
        let patterns = sig.params.iter().filter_map(|p| p.pattern.as_ref());
        patterns.for_each(|p| self.pattern(p));
    }

    fn ty(&mut self, t: &'a ast::TypeExpr) {
        if let ast::TypeExprKind::Named { path, .. } | ast::TypeExprKind::Query(path) = &t.kind {
            self.path(path);
        }
    }

    fn var_decl(&mut self, v: &'a ast::VarDecl) {
        self.pattern(&v.pattern);
    }

    fn stmt(&mut self, s: &'a ast::Stmt) {
        match &s.kind {
            ast::StmtKind::ForOf { pattern, .. } => self.pattern(pattern),
            ast::StmtKind::Try {
                catch: Some((Some(pattern), _)),
                ..
            } => self.pattern(pattern),
            _ => {}
        }
    }

    fn expr(&mut self, e: &'a ast::Expr) {
        match &e.kind {
            E::Object(props) | E::StructLit { props, .. } => {
                for p in props {
                    match p {
                        ast::ObjectProp::Shorthand(key) => {
                            self.shorthands.insert(key.span);
                        }
                        // `{ x = 1 }` where it is assigned to.
                        ast::ObjectProp::KeyValue(key, value) => {
                            if let E::Assign { target, .. } = &value.kind {
                                if matches!(&target.kind, E::Ident(i) if i.span == key.span) {
                                    self.shorthands.insert(key.span);
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
            E::Arrow { params, .. } => {
                for p in params {
                    if let Some(p) = &p.pattern {
                        self.pattern(p);
                    }
                    if let Some(default) = &p.default {
                        visit::walk_expr(default, self);
                    }
                }
            }
            E::Jsx(element) => self.tags_of(element),
            E::Member { object, prop, .. } => {
                let first = match &object.kind {
                    E::Ident(id) => Some(id.name.clone()),
                    _ => None,
                };
                self.members.insert(prop.span, first);
            }
            _ => {}
        }
    }
}

/// Is `name` one a program may give a type and use as one? The parser says, as of a value's
/// ([`is_name`]), and the check, which knows some by their names. (Those of the prelude, such as `any`,
/// are asked for besides.)
fn is_type_name(name: &str) -> bool {
    struct Named<'n>(&'n str, usize);
    impl<'a> Visit<'a> for Named<'_> {
        fn ty(&mut self, t: &'a ast::TypeExpr) {
            if let ast::TypeExprKind::Named { path, .. } = &t.kind {
                self.1 += usize::from(path.len() == 1 && path[0].name == self.0);
            }
        }
    }
    let uses = format!(
        "type {name} = 1;\nfunction f(a: {name}, b: {name}[], c: {name} | 2, d: () => {name}): {name} {{ return a as {name}; }}\n"
    );
    let (module, errors) = parsed_as("name.velt".as_ref(), &uses);
    let mut found = Named(name, 0);
    visit::walk_module(&module, &mut found);
    let built_in = velt_sema::is_built_in_type_name(name) || velt_sema::is_built_in_generic(name);
    errors == 0 && found.1 == 6 && !built_in
}

/// Is `name` one a program may give a value and use as one? The parser says: the words it reads as
/// something else, or doesn't let a declaration have, are its own.
fn is_name(name: &str) -> bool {
    let ident = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
    if name.is_empty() || !name.chars().all(ident) {
        return false;
    }
    let parsed = |src: String| {
        let mut sm = SourceMap::new();
        let file = sm.add("name.velt", src);
        let (module, diags) = velt_syntax::parse_file(file, sm.get(file).text());
        (!diags.iter().any(|d| d.is_error())).then_some(module)
    };
    let declares =
        format!("const {name} = 1;\nfunction f({name}: number) {{ const {{ {name} }} = o; }}\n");
    let declares = parsed(declares).is_some_and(|m| match m.items.first().map(|i| &i.kind) {
        Some(I::Var(v)) => matches!(&v.pattern.kind, ast::PatternKind::Ident(i) if i.name == name),
        _ => false,
    });
    let uses = format!(
        "function f() {{ {name}; {name} = 1; {name}(1); g({name}, [{name}]); {name}.x; {name}++; `${{{name}}}`; }}\n"
    );
    let found = |m: ast::Module| velt_syntax::scope::free_values(&m, &|n| n == name).len();
    declares && parsed(uses).map(found) == Some(8)
}
