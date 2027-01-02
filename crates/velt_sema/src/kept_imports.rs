//! An import that names more or fewer things of its module, in a reload of a kept check (`crate::kept`):
//! the names are bound in the module's scope again, and nothing else of the program changes. The bodies
//! that name one are checked again with it: whoever asks for the reload names them (`veltc`
//! `dev/edits/import_names.rs`), as it finds what no reload takes: a changed path, an export of the name, a
//! name outside the bodies.

use velt_syntax::ast::{self, ItemKind};

use crate::collect::exports::{bound_name, import_target, namespace_exports, namespace_module};
use crate::ctx::Ctx;
use crate::type_meanings::{type_key, type_only_key};

/// What `veltc`'s change detection calls an edit of the names of a module's imports: no body's name.
pub const IMPORTS: &str = "import";

/// Do the imports `old` and `new` differ in the names they take alone (and not in whether that is none,
/// which imports the module for its effects)? `new` with the names of `old`.
pub(crate) fn with_names_of(new: &ast::Item, old: &ast::Item) -> Option<ast::Item> {
    let (ItemKind::Import(a), ItemKind::Import(b)) = (&old.kind, &new.kind) else {
        return None;
    };
    if new.exported || a.from.is_empty() || a.names.is_empty() || b.names.is_empty() {
        return None;
    }
    let mut item = new.clone();
    if let ItemKind::Import(i) = &mut item.kind {
        i.names.clone_from(&a.names);
    }
    Some(item)
}

/// Binds in module `m`, which is the edited one now and was `old`, what its imports name now and did not,
/// and unbinds what they no longer name. `Err` where that is more than names of the module's own scope: what
/// a cold check reports, evaluates otherwise or finds under a name already.
pub(crate) fn bind_again(cx: &mut Ctx, m: usize, old: &crate::SourceModule) -> Result<(), String> {
    let new = cx.modules[m];
    let names = |module: &ast::Module| -> Vec<(usize, ast::ImportName)> {
        (module.items.iter().enumerate())
            .filter_map(|(at, item)| match &item.kind {
                ItemKind::Import(i) if !item.exported && !i.from.is_empty() => Some((at, i)),
                _ => None,
            })
            .flat_map(|(at, i)| i.names.iter().map(move |n| (at, n.clone())))
            .collect()
    };
    let (was, is) = (names(&old.ast), names(&new.ast));
    let same = |a: &(usize, ast::ImportName), b: &(usize, ast::ImportName)| {
        a.0 == b.0
            && a.1.name.name == b.1.name.name
            && bound_name(&a.1).name == bound_name(&b.1).name
            && a.1.type_only == b.1.type_only
    };
    let gone = was.iter().filter(|a| !is.iter().any(|b| same(a, b)));
    let come: Vec<_> = (is.iter().filter(|b| !was.iter().any(|a| same(a, b)))).collect();
    for (_, n) in gone {
        let name = &bound_name(n).name;
        if name == "main" {
            return Err("the import of `main` is gone".into());
        }
        let scope = &mut cx.scopes[m];
        if scope.namespaces.contains_key(name) || scope.items.has_members(name) {
            return Err(format!("the import of the namespace `{name}` changed"));
        }
        for key in [name.clone(), type_key(name), type_only_key(name)] {
            scope.items.remove(&key);
        }
        scope.type_only.remove(name);
        scope.via_export_type.remove(name);
    }
    let said = cx.diags.len();
    for (at, n) in come {
        let ItemKind::Import(import) = &new.ast.items[*at].kind else {
            continue;
        };
        let name = &bound_name(n).name;
        let Some(t) = import_target(cx, m, &import.from) else {
            return Err(format!("`{}` is not loaded", import.from));
        };
        if namespace_module(cx, t, &n.name.name).is_some()
            || !namespace_exports(cx, t, &n.name.name).is_empty()
        {
            return Err(format!("the import of the namespace `{name}` changed"));
        }
        // (The root's `main` is where the program starts, one it imports too.)
        if name == "main" || cx.prelude_or_hook(name).is_some() {
            return Err(format!(
                "the import of `{name}` hides a global or is `main`"
            ));
        }
        crate::collect::imports::import_name(cx, m, t, import, n);
        if cx.diags.len() != said || cx.scopes[m].items.get(name).is_none() {
            return Err(format!("the import of `{name}` is an error"));
        }
    }
    // Each module is evaluated as before, and in the same order.
    let evaluates = crate::module_state::evaluates;
    match (new.imports.iter()).find(|(spec, _)| evaluates(old, spec) != evaluates(new, spec)) {
        Some((spec, _)) => Err(format!(
            "`{spec}` is imported for its types alone, or no longer"
        )),
        None => Ok(()),
    }
}
