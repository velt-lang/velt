//! Rename, for locals, parameters and items (functions, types, constants) declared in the program's own
//! modules. What a rename changes is either
//!
//! - what the name denotes, wherever it is written with that name: at its declaration, in the imports and
//!   re-exports that bring it by its own name, and at the uses of those, in every module; or
//! - where the cursor is at a name an import gives it (`import { f as x }`, `import x from`, and
//!   `import { g }` of a module that exports `f as g`): that local name, in this module only.
//!
//! A rename is right or refused with the reason, never half: a place that isn't understood refuses it,
//! and so does a name that is taken where the new one would stand.

use std::collections::HashSet;

use velt_common::{FileId, Span};
use velt_sema::ide::{DefKind, DefRef};
use velt_syntax::ast::{self, ExprKind as E, ItemKind as I};
use velt_syntax::visit::{self, Visit};

use crate::analysis::Analysis;
use crate::index;
use crate::references::{declarations, named_at, uses};

/// The texts that rename the definition at `offset` to `new_name`, or why it cannot be renamed.
pub fn rename(
    analysis: &Analysis,
    offset: u32,
    new_name: &str,
) -> Result<Vec<(Span, String)>, String> {
    let named = named_at(analysis, offset);
    // A shorthand `{ x }` names a property too.
    let (def, alias) = match named.filter(|(d, _)| can_be_renamed(d)) {
        Some(named) => named,
        None => match (beside(analysis, offset), named_at(analysis, offset)) {
            (Some(def), _) => (def, None),
            (None, named) => named.ok_or("there is no symbol to rename here")?,
        },
    };
    check_kind(analysis, &def)?;
    if !is_identifier(new_name) {
        return Err(format!("`{new_name}` is not a valid identifier"));
    }
    let ide = analysis
        .ide
        .as_ref()
        .ok_or("the program has not been analyzed")?;
    let declared = declarations(analysis, &def);
    let what = Renamed {
        analysis,
        ide,
        refs: uses(ide, &def, &declared),
        name: analysis.snippet(def.span),
        declared,
        def,
    };
    let edits = match what.local_import(offset, alias) {
        Some(import) => what.local(import, new_name)?,
        None => what.everywhere(new_name)?,
    };
    Ok(edits)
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
    ide: &'a velt_sema::ide::Analysis,
    def: DefRef,
    declared: Vec<Span>,
    /// Where it is named.
    refs: Vec<Span>,
    /// As its declaration writes it.
    name: &'a str,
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
                imports.find(|n| n.given().name == written && !self.is_member(here))?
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

    /// Is `at` the last part of a path (`ns.f`)?
    fn is_member(&self, at: Span) -> bool {
        let text = self.analysis.sm.get(at.file).text();
        let before = text[..at.lo as usize].trim_end();
        before.ends_with('.') && !before.ends_with("..")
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
        let places = Places::of(self.analysis, root);
        let mut edits = vec![match import.alias {
            Some(alias) => (alias.span, new.to_string()),
            None => (import.name.span, format!("{old} as {new}")),
        }];
        let listed: Vec<Name> = names_of(self.analysis, root).collect();
        for &at in self.refs.iter().filter(|s| s.file == file) {
            if at == edits[0].0 || self.analysis.snippet(at) != old || self.is_member(at) {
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
        self.is_free(&edits, old, new)?;
        Ok(edits)
    }

    /// The definition itself, wherever its own name is written.
    fn everywhere(&self, new: &str) -> Edits {
        self.has_one_meaning(self.def.module, self.name, false)?;
        let exports = self.exporters();
        let mut edits: Vec<(Span, String)> = vec![];
        for (m, module) in self.analysis.modules.iter().enumerate() {
            let here: Vec<Span> = (self.refs.iter().copied())
                .filter(|s| s.file == module.file && self.analysis.snippet(*s) == self.name)
                .collect();
            if here.is_empty() {
                continue;
            }
            let places = Places::of(self.analysis, m);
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
                } else if self.is_member(at) && m != self.def.module {
                    if !self.is_in_namespace(m, &exports) {
                        return Err(format!(
                            "`{}` is reached through a namespace that another module makes",
                            self.name
                        ));
                    }
                    edits.push((at, new.to_string()));
                } else if own {
                    edits.push((at, places.text(at, self.name, new)?));
                } else if !listed.iter().any(given_here) {
                    return Err(format!("a use of `{}` cannot be followed", self.name));
                }
            }
        }
        for (m, _) in exports.iter().enumerate().filter(|(_, e)| **e) {
            let items = index::module_items(self.analysis, m, true);
            if items.iter().any(|d| d.name == new) {
                return Err(format!(
                    "`{new}` is exported already where `{}` is",
                    self.name
                ));
            }
        }
        self.is_free(&edits, self.name, new)?;
        Ok(edits)
    }

    /// Does module `m` import a module that exports it as a namespace?
    fn is_in_namespace(&self, m: usize, exports: &[bool]) -> bool {
        let items = self.analysis.modules[m].ast.items.iter();
        items.into_iter().any(|item| match &item.kind {
            I::Import(i) => i.namespace.is_some() && self.target(m, i).is_some_and(|t| exports[t]),
            _ => false,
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

    /// Refuses `new` where it is taken: another's name visible at a place that is edited, or another's
    /// use where `old`, which is renamed, is visible.
    fn is_free(&self, edits: &[(Span, String)], old: &str, new: &str) -> Result<(), String> {
        let taken = || Err(format!("`{new}` is taken where `{old}` stands"));
        if new == old {
            return Ok(());
        }
        let is_it = |d: &DefRef| self.declared.contains(&d.span);
        let mut files: Vec<FileId> = vec![];
        for (at, _) in edits {
            if !files.contains(&at.file) {
                files.push(at.file);
            }
            // A name of the prelude is taken where it is used: below.
            let visible = self.ide.scope_at(at.file, at.lo);
            let other = visible.iter().find(|(n, d)| n == new && !is_it(d));
            if other.is_some_and(|(_, d)| !self.analysis.is_std(d.module)) {
                return taken();
            }
        }
        for file in files {
            let Some(m) = self.analysis.modules.iter().position(|m| m.file == file) else {
                continue;
            };
            let names: Vec<Name> = names_of(self.analysis, m).collect();
            if names.iter().any(|n| n.binds() && n.given().name == new) {
                return taken();
            }
            if self.def.kind.is_type() && Places::of(self.analysis, m).generics.contains(new) {
                return taken();
            }
            // What nothing in the module declares: the prelude's, or a global's.
            let module = &self.analysis.modules[m].ast;
            if !velt_syntax::scope::free_values(module, &|n| n == new).is_empty() {
                return taken();
            }
            let is_apart = |at: Span| names.iter().any(|n| n.name.span == at && n.writes_both());
            for (at, d) in self.ide.names_in(file) {
                let other = self.analysis.snippet(at) == new
                    && !is_it(d)
                    && !is_member_kind(d.kind)
                    && !self.is_member(at)
                    && !is_apart(at);
                let visible = || self.ide.scope_at(file, at.lo);
                if other && visible().iter().any(|(n, d)| n == old && is_it(d)) {
                    return taken();
                }
            }
        }
        Ok(())
    }
}

fn analysis_is_library(analysis: &Analysis, m: usize) -> bool {
    analysis.is_std(m) || analysis.modules[m].is_dependency()
}

/// Is it named after a value or type (`o.x`), not by itself?
fn is_member_kind(kind: DefKind) -> bool {
    matches!(
        kind,
        DefKind::Method
            | DefKind::StaticMethod
            | DefKind::Getter
            | DefKind::Field
            | DefKind::StaticField
            | DefKind::Constructor
            | DefKind::Variant
    )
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
    /// The names of type parameters.
    generics: HashSet<String>,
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

    fn generics(&mut self, params: &[ast::GenericParam]) {
        self.generics
            .extend(params.iter().map(|p| p.name.name.clone()));
    }

    /// The shorthands of `p`. The walk of a module doesn't visit the default values in it.
    fn pattern(&mut self, p: &ast::Pattern) {
        visit::walk_pattern(p, self);
        self.shorthands_of(p);
    }

    /// The names of `el` and of the elements in it, which aren't expressions of their own.
    fn tags_of(&mut self, el: &ast::JsxElement) {
        for name in el.name.iter().chain(&el.closing_name) {
            if let ast::JsxName::Ident(i) = name {
                self.tags.insert(i.span);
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
                self.generics(&t.generics);
                let params = t.constructor.iter().flat_map(|c| &c.sig.params);
                let params: HashSet<Span> = params.map(|p| p.name.span).collect();
                let fields = t.fields.iter().map(|f| f.name.span);
                self.fields.extend(fields.filter(|s| params.contains(s)));
            }
            I::Interface(i) => self.generics(&i.generics),
            I::TypeAlias(t) => self.generics(&t.generics),
            I::Extend(x) => self.generics(&x.generics),
            _ => {}
        }
    }

    fn function(&mut self, sig: &'a ast::FnSig, _: &'a ast::Block) {
        self.generics(&sig.generics);
        let patterns = sig.params.iter().filter_map(|p| p.pattern.as_ref());
        patterns.for_each(|p| self.pattern(p));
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
            E::Arrow {
                type_params,
                params,
                ..
            } => {
                self.generics(type_params);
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
            _ => {}
        }
    }
}

fn is_identifier(name: &str) -> bool {
    let mut chars = name.chars();
    let head = chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_' || c == '$');
    head && chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$')
        && !crate::completion::is_keyword(name)
}
