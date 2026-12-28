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
//! (`Renamed::is_the_same`), and the name at the cursor is the new one.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use velt_common::{FileId, SourceMap, Span};
use velt_sema::ide::{DefKind, DefRef};
use velt_syntax::ast::{self, ExprKind as E, ItemKind as I};
use velt_syntax::visit::{self, Visit};

use crate::analysis::Analysis;
use crate::index;
use crate::names::{self, Role, What};
use crate::references::{declarations, named_at, uses};
use crate::text_scan;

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
    // (A type's name may not be a built-in type's either.)
    if !is_name(new_name) || def.kind.is_type() && crate::completion::is_keyword(new_name) {
        return Err(format!("`{new_name}` cannot be a name"));
    }
    let file = analysis.file();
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
        places: Default::default(),
    };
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
    what.is_the_same(&edits, new_name)?;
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

    /// Refuses `edits` unless the program is what it was after them, but for the name: read again, each
    /// name in it denotes what it did ([`names`]), none is given twice that wasn't, and every word that
    /// is spelled as the old name or the new one is understood.
    fn is_the_same(&self, edits: &[(Span, String)], new: &str) -> Result<(), String> {
        let modules = &self.analysis.modules;
        let by_path: HashMap<&str, usize> = (modules.iter().enumerate())
            .map(|(i, m)| (m.path.as_str(), i))
            .collect();
        let imports = |m: usize| {
            let to = modules[m].imports.iter();
            to.filter_map(|(spec, path)| Some((spec.as_str(), *by_path.get(path.as_str())?)))
                .collect::<HashMap<_, _>>()
        };
        let moves: Vec<Moves> = (0..modules.len())
            .map(|m| Moves::of(edits, modules[m].file, new))
            .collect();
        let mut parsed: HashMap<usize, ast::Module> = HashMap::new();
        for (m, moves) in moves.iter().enumerate().filter(|(_, e)| !e.0.is_empty()) {
            let file = self.analysis.sm.get(modules[m].file);
            let (_, before) = parsed_as(&file.path, file.text());
            let (after, errors) = parsed_as(&file.path, &moves.applied(file.text()));
            if errors > before {
                return Err(self.refusal(new, m, moves.0[0].lo));
            }
            parsed.insert(m, after);
        }
        let own: Vec<usize> = (0..modules.len())
            .filter(|m| !analysis_is_library(self.analysis, *m))
            .collect();
        let resolved = |after: bool| {
            let ast = |m: usize| match parsed.get(&m).filter(|_| after) {
                Some(parsed) => parsed,
                None => &*modules[m].ast,
            };
            let modules: Vec<names::Module> = (0..modules.len())
                .map(|m| names::Module {
                    ast: ast(m),
                    imports: imports(m),
                })
                .collect();
            names::resolve(&modules, &own)
        };
        let (before, after) = (resolved(false), resolved(true));
        for &m in &own {
            let (before, after) = (&before[&m], &after[&m]);
            let moved = |what: &What| match what {
                What::Declared(at) => {
                    let to = at.iter().map(|(m, lo)| (*m, moves[*m].to(*lo, Role::Own)));
                    What::Declared(to.collect())
                }
                other => other.clone(),
            };
            let mut left = after.at.clone();
            for ((lo, role), what) in &before.at {
                let to = left.remove(&(moves[m].to(*lo, *role), *role));
                if to != Some(moved(what)) {
                    return Err(self.refusal(new, m, *lo));
                }
            }
            // The definition's own name is another for those who import it, and no other is.
            let mut renamed: Vec<&str> = (before.public.iter())
                .map(|n| if *n == self.name { new } else { n })
                .collect();
            renamed.sort_unstable();
            let public = after.public == before.public || after.public == renamed;
            if !left.is_empty() || !public || after.twice.len() > before.twice.len() {
                let lo = moves[m].0.first().map_or(0, |e| e.lo);
                return Err(self.refusal(new, m, lo));
            }
            if !moves[m].0.is_empty() {
                self.is_understood(m, before, new)?;
            }
        }
        Ok(())
    }

    /// Refuses a word of module `m` spelled as the old name or as `new` that neither its syntax nor its
    /// check says anything of.
    fn is_understood(&self, m: usize, names: &names::Names, new: &str) -> Result<(), String> {
        let file = self.analysis.modules[m].file;
        let text = self.analysis.sm.get(file).text();
        let checked: HashSet<(u32, u32)> = (self.ide.names_in(file))
            .map(|(s, _)| (s.lo, s.hi))
            .collect();
        for t in text_scan::scan(text, text.len()) {
            let word = &text[t.lo as usize..t.hi as usize];
            let known = || {
                let at = |role| names.at.contains_key(&(t.lo, role));
                let in_text = |s: &Span| s.lo <= t.lo && t.hi <= s.hi;
                at(Role::Own)
                    || at(Role::Outer)
                    || names.given_outside.contains(&t.lo)
                    || checked.contains(&(t.lo, t.hi))
                    || names.texts.iter().any(in_text)
            };
            if (word == new || word == self.name) && !known() {
                return Err(self.refusal(new, m, t.lo));
            }
        }
        Ok(())
    }

    fn refusal(&self, new: &str, m: usize, at: u32) -> String {
        let (sm, file) = (&self.analysis.sm, self.analysis.modules[m].file);
        let name = sm.get(file).path.file_name().unwrap_or_default();
        let (line, _) = sm.line_col(file, at);
        format!(
            "`{new}` cannot take the place of `{}`: {}:{line} would mean something else",
            self.name,
            name.display()
        )
    }
}

/// `text` parsed as the file at `path`, and how many errors that gives.
fn parsed_as(path: &std::path::Path, text: &str) -> (ast::Module, usize) {
    let mut sm = SourceMap::new();
    let file = sm.add(path, text);
    let text = sm.get(file).text();
    let (module, diags) = match vpm::sources::is_plain_ts(path) {
        true => velt_syntax::parse_ts_file(file, text),
        false => velt_syntax::parse_file(file, text),
    };
    (module, diags.iter().filter(|d| d.is_error()).count())
}

/// The edits of one file, in order, with where each one's new name is in its text.
struct Moves<'a>(Vec<Move<'a>>);

struct Move<'a> {
    lo: u32,
    hi: u32,
    text: &'a str,
    /// Where this module's own name is in `text`: after the property's or the other module's, if that is
    /// written too.
    own: u32,
}

impl<'a> Moves<'a> {
    fn of(edits: &'a [(Span, String)], file: FileId, new: &str) -> Moves<'a> {
        let here = edits.iter().filter(|(at, _)| at.file == file);
        let mut moves: Vec<Move> = here
            .map(|(at, text)| {
                let first = text.strip_prefix(new);
                let first = first.is_some_and(|rest| rest.is_empty() || rest.starts_with(' '));
                Move {
                    lo: at.lo,
                    hi: at.hi,
                    text,
                    own: if first {
                        0
                    } else {
                        (text.len() - new.len()) as u32
                    },
                }
            })
            .collect();
        moves.sort_by_key(|e| e.lo);
        Moves(moves)
    }

    fn applied(&self, text: &str) -> String {
        let mut out = text.to_string();
        for e in self.0.iter().rev() {
            out.replace_range(e.lo as usize..e.hi as usize, e.text);
        }
        out
    }

    /// Where the name at `lo`, which stands there as `role`, is after the edits.
    fn to(&self, lo: u32, role: Role) -> u32 {
        let before = self.0.iter().take_while(|e| e.lo < lo);
        let at = before.fold(lo, |at, e| at + e.text.len() as u32 - (e.hi - e.lo));
        let here = self.0.iter().find(|e| e.lo == lo && role == Role::Own);
        at + here.map_or(0, |e| e.own)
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
