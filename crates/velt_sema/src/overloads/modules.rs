//! What each module has of overloads ([`Own`]), and what the rewrite of one is told of the others
//! ([`Told`]).

use rustc_hash::FxHashMap;
use velt_syntax::ast;

use super::{has_overloads, type_name};
use crate::SourceModule;

/// Per class name, what [`Class`] says of it.
pub(super) type Classes = FxHashMap<String, Class>;

/// The number of signatures of each of a class's overloaded methods, and the name of its base class.
pub(super) type Class = (FxHashMap<String, usize>, Option<String>);

/// What one module has of overloads and of what may bring them.
pub(super) struct Own {
    /// Does an item have overloads ([`has_overloads`])?
    pub any: bool,
    /// Its overloaded functions: the name, the number of signatures, and is it exported?
    pub fns: Vec<(String, usize, bool)>,
    /// Its classes, for [`Classes`].
    pub classes: Vec<(String, Class)>,
    /// The base classes of its classes with an overloaded `override` method.
    pub overrides: Vec<String>,
    /// Where its imports are.
    pub imports: Vec<usize>,
}

impl Own {
    pub fn of(module: &ast::Module) -> Own {
        let mut own = Own {
            any: module.items.iter().any(has_overloads),
            fns: vec![],
            classes: vec![],
            overrides: vec![],
            imports: vec![],
        };
        for (at, item) in module.items.iter().enumerate() {
            if let ast::ItemKind::Class(d) | ast::ItemKind::Struct(d) = &item.kind {
                let overrides = |m: &ast::Method| m.is_override && !m.decl.overloads.is_empty();
                let base = d.extends.as_ref().and_then(type_name);
                (own.overrides).extend(base.filter(|_| d.methods.iter().any(overrides)));
            }
            match &item.kind {
                ast::ItemKind::Function(f) if !f.overloads.is_empty() => {
                    let name = f.sig.name.name.clone();
                    own.fns.push((name, f.overloads.len(), item.exported));
                }
                ast::ItemKind::Class(d) => {
                    let counts = d
                        .methods
                        .iter()
                        .filter(|m| !m.decl.overloads.is_empty())
                        .map(|m| (m.decl.sig.name.name.clone(), m.decl.overloads.len()))
                        .collect();
                    let base = d.extends.as_ref().and_then(type_name);
                    own.classes.push((d.name.name.clone(), (counts, base)));
                }
                ast::ItemKind::Import(_) => own.imports.push(at),
                _ => {}
            }
        }
        own
    }

    /// The imports of `m`, whose this is.
    pub fn imports<'a>(
        &'a self,
        m: &'a SourceModule,
    ) -> impl Iterator<Item = (&'a ast::Item, &'a ast::Import)> {
        self.imports.iter().filter_map(|&at| {
            let item = m.ast.items.get(at)?;
            match &item.kind {
                ast::ItemKind::Import(imp) => Some((item, imp)),
                _ => None,
            }
        })
    }
}

/// What the rewrite of a module is told of the others.
#[derive(Clone, PartialEq)]
pub(super) struct Told {
    /// For each of its imports that brings an overloaded function, by its place among the items: these
    /// functions, with their numbers of signatures.
    pub imported: Vec<(usize, FxHashMap<String, usize>)>,
    /// The classes its overloaded `override` methods may override one of: the base classes of theirs.
    pub bases: Classes,
}

impl Told {
    pub fn of(
        m: &SourceModule,
        own: &Own,
        sets: &FxHashMap<String, FxHashMap<String, usize>>,
        classes: &Classes,
    ) -> Told {
        let local: FxHashMap<String, usize> =
            own.fns.iter().map(|(n, k, _)| (n.clone(), *k)).collect();
        let imported = |&at: &usize| {
            let ast::ItemKind::Import(imp) = &m.ast.items.get(at)?.kind else {
                return None;
            };
            let target = match imp.from.is_empty() {
                true => Some(&local),
                false => (m.imports.iter())
                    .find(|(spec, _)| *spec == imp.from)
                    .and_then(|(_, path)| sets.get(path)),
            };
            let names = imp.names.iter().map(|n| &n.name.name);
            let found: FxHashMap<String, usize> = names
                .filter_map(|n| Some((n.clone(), *target?.get(n)?)))
                .collect();
            (!found.is_empty()).then_some((at, found))
        };
        let mut bases = Classes::default();
        let mut todo: Vec<&str> = own.overrides.iter().map(String::as_str).collect();
        while let Some(name) = todo.pop() {
            let Some(class) = classes.get(name).filter(|_| !bases.contains_key(name)) else {
                continue;
            };
            bases.insert(name.to_string(), class.clone());
            todo.extend(class.1.as_deref());
        }
        Told {
            imported: own.imports.iter().filter_map(imported).collect(),
            bases,
        }
    }
}

/// Does a base class along the chain from `base` have at least `k + 1` signatures of method
/// `name` (so that signature `k` overrides one)?
pub(super) fn base_has_signature<'a>(
    classes: &'a Classes,
    mut base: Option<&'a str>,
    name: &str,
    k: usize,
) -> bool {
    for _ in 0..64 {
        let Some((counts, next)) = base.and_then(|b| classes.get(b)) else {
            return false;
        };
        if counts.get(name).is_some_and(|&n| n > k) {
            return true;
        }
        base = next.as_deref();
    }
    false
}

/// Per module path, the overloaded functions it exports (with their signature counts),
/// following re-exports.
pub(super) fn exported_sets(
    modules: &[SourceModule],
    own: &[std::sync::Arc<Own>],
) -> FxHashMap<String, FxHashMap<String, usize>> {
    let mut sets: FxHashMap<String, FxHashMap<String, usize>> = FxHashMap::default();
    // Every overloaded function of each module (an export list `export { f }` names local ones).
    let mut locals: FxHashMap<String, FxHashMap<String, usize>> = FxHashMap::default();
    for (m, own) in modules.iter().zip(own) {
        for (name, n, exported) in &own.fns {
            let of = |sets: &mut FxHashMap<String, FxHashMap<String, usize>>| {
                let set = sets.entry(m.path.clone()).or_default();
                set.insert(name.clone(), *n);
            };
            of(&mut locals);
            if *exported {
                of(&mut sets);
            }
        }
    }
    // Re-exports, until nothing changes (chains of them are short).
    loop {
        let mut changed = false;
        for (m, own) in modules.iter().zip(own) {
            for (_, imp) in own.imports(m).filter(|(item, _)| item.exported) {
                let source = match imp.from.is_empty() {
                    true => locals.get(&m.path).cloned(),
                    false => m
                        .imports
                        .iter()
                        .find(|(spec, _)| *spec == imp.from)
                        .and_then(|(_, path)| sets.get(path).cloned()),
                };
                let Some(source) = source else { continue };
                let mut found = vec![];
                if imp.all {
                    found.extend(source.iter().map(|(n, c)| (n.clone(), *c)));
                }
                for n in &imp.names {
                    if let Some(c) = source.get(&n.name.name) {
                        let alias = n.alias.as_ref().unwrap_or(&n.name);
                        found.push((alias.name.clone(), *c));
                    }
                }
                let set = sets.entry(m.path.clone()).or_default();
                for (n, c) in found {
                    if set.insert(n, c) != Some(c) {
                        changed = true;
                    }
                }
            }
        }
        if !changed {
            return sets;
        }
    }
}
