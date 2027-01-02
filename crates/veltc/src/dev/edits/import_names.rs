//! A save that changes the names an import takes of its module (`import { Button, Switch } from "./ui"`),
//! and nothing else of the import. The module is loaded already, so the names are bound again and the
//! bodies that name one are checked again with it (velt_sema `kept_imports.rs`).
//!
//! By name, in the text, as `users` does it: none is missed. Where a name that comes or goes is written
//! outside a body (a type, a decorator, a list of exports, the root file's statements), what it means there
//! isn't asked again: such a save is checked cold. So are an import of another module or for its effects,
//! an import more or fewer, and one of a whole module.

use super::{users::words, Def, File};
use velt_syntax::ast;

/// The names in braces of an import, and the rest of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Names {
    /// Its text around them.
    around: String,
    /// The text between the braces.
    text: String,
    /// Each as written: marked as a type, its name in the module, its name here.
    names: Vec<(bool, String, String)>,
}

impl Names {
    /// Those of `item` of the source `src`.
    pub(super) fn of(src: &str, item: &ast::Item) -> Option<Names> {
        let (lo, hi) = velt_syntax::bodies::import_list(src, item)?;
        let ast::ItemKind::Import(import) = &item.kind else {
            return None;
        };
        let names = (import.names.iter())
            .filter(|n| lo <= n.name.span.lo && n.name.span.hi <= hi)
            .map(|n| {
                let here = n.alias.as_ref().unwrap_or(&n.name);
                (n.type_only, n.name.name.clone(), here.name.clone())
            })
            .collect();
        let part = |from: u32, to: u32| src.get(from as usize..to as usize);
        Some(Names {
            around: format!("{}{}", part(item.span.lo, lo)?, part(hi, item.span.hi)?),
            text: part(lo, hi)?.to_string(),
            names,
        })
    }

    /// The names here that only one of the two has, or that mean something else; `None` where more than
    /// names differ.
    fn changed(&self, new: &Names) -> Option<Vec<String>> {
        // With none it is an import for the module's effects.
        if self.around != new.around || self.names.is_empty() || new.names.is_empty() {
            return None;
        }
        let only = |a: &Names, b: &Names| -> Vec<String> {
            (a.names.iter().filter(|n| !b.names.contains(n)))
                .map(|n| n.2.clone())
                .collect()
        };
        Some([only(self, new), only(new, self)].concat())
    }
}

/// Is `new` the import `old` with other names? The names that changed.
pub(super) fn changed(old: &Def, new: &Def) -> Option<Vec<String>> {
    old.names.as_ref()?.changed(new.names.as_ref()?)
}

/// The bodies of `new` that name one of `changed`, names its imports take and those of `old` don't, or the
/// other way round; why the save must be checked cold.
pub(super) fn users(old: &File, new: &File, changed: &[String]) -> Result<Vec<String>, String> {
    let named = |text: &str| -> Option<String> {
        let found = words(text).find(|(_, w)| changed.iter().any(|c| c == w));
        found.map(|(_, w)| w.to_string())
    };
    let mut out = vec![];
    for file in [old, new] {
        if let Some(name) = file.script.iter().find_map(|s| named(s)) {
            return Err(format!(
                "the program's top-level statements name `{name}`, whose import changed"
            ));
        }
        // (Another import that binds the name is an error, which the check finds.)
        for def in file.defs.iter().filter(|d| !d.shape.starts_with("import")) {
            if let Some(name) = named(&def.shape) {
                return Err(format!(
                    "`{}` names `{name}`, whose import changed, outside a body",
                    def.name
                ));
            }
            for body in def.bodies.iter().filter(|b| named(&b.text).is_some()) {
                if !out.contains(&body.name) {
                    out.push(body.name.clone());
                }
            }
        }
    }
    Ok(out)
}
