//! What a file of a program is called in every build that has it (#5249): the name of its module.
//!
//! That is `std/…` for std's, a package's name and the path inside it for a package's (`json/parse`)
//! and the path from the root file for the program's own (`main`, `shapes/circle`): never where the
//! file is on disk. The name of each definition begins with it, where it is read here; those of the
//! root file, which has the program's entry, say none.
//!
//! Two files can have one name, as those of a package the program has in two versions: neither has
//! a name here then, and what is in them is told from nothing else by its name.

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::{FileId, Span};

use crate::hir::{Def, Program};

/// What the root file is called.
const ROOT: &str = "main";

/// The names of a program's modules (module docs).
#[derive(Debug, Default)]
pub struct ModuleNames {
    of: FxHashMap<FileId, String>,
    /// Std's files that declare C functions, whose names say no module.
    std: FxHashSet<FileId>,
}

/// The name of `def`, and where it is; `None` for one whose name doesn't begin with its module's.
fn named(def: &Def) -> Option<(&str, Span)> {
    match def {
        Def::Fn(f) => Some((&f.name, f.span)),
        Def::Adt(a) => Some((&a.name, a.span)),
        Def::Enum(e) => Some((&e.name, e.span)),
        Def::Interface(i) => Some((&i.name, i.span)),
        Def::Global(g) => Some((&g.name, g.span)),
        Def::ExternFn(_) | Def::Absent => None,
    }
}

impl ModuleNames {
    /// `std`: whether a file is std's.
    pub fn of(p: &Program, std: impl Fn(FileId) -> bool) -> ModuleNames {
        let mut names: FxHashMap<FileId, FxHashSet<&str>> = FxHashMap::default();
        let mut files: FxHashMap<&str, FxHashSet<FileId>> = FxHashMap::default();
        let root = p.entry.map(|d| p.def(d)).and_then(named).map(|n| n.1.file);
        if let Some(root) = root {
            names.entry(root).or_default().insert(ROOT);
            files.entry(ROOT).or_default().insert(root);
        }
        for (name, span) in p.defs.iter().filter_map(named) {
            if Some(span.file) == root {
                continue;
            }
            let Some((module, _)) = name.split_once("::") else {
                continue;
            };
            if span != Span::DUMMY {
                names.entry(span.file).or_default().insert(module);
                files.entry(module).or_default().insert(span.file);
            }
        }
        // Std is the same whole in two programs that ask, whatever it calls its files.
        let one = |m: &str| velt_common::std_modules::is_std(m) || files[m].len() == 1;
        let of = names.into_iter().filter_map(|(f, of)| {
            let mut of = of.into_iter();
            let name = of.next()?;
            (of.next().is_none() && one(name)).then(|| (f, name.to_string()))
        });
        let declaring = p.defs.iter().filter_map(|d| match d {
            Def::ExternFn(f) => Some(f.span.file),
            _ => None,
        });
        ModuleNames {
            of: of.collect(),
            std: declaring.filter(|f| std(*f)).collect(),
        }
    }

    /// The name of the module of `file`.
    pub fn name(&self, file: FileId) -> Option<&str> {
        self.of.get(&file).map(String::as_str)
    }

    /// Is `def` told from every other definition by its name?
    pub fn tells(&self, def: &Def) -> bool {
        match def {
            Def::ExternFn(f) => {
                let file = f.span.file;
                self.std.contains(&file) || self.name(file).is_some()
            }
            d => named(d).is_some_and(|(name, span)| {
                velt_common::std_modules::is_std(name) || self.name(span.file).is_some()
            }),
        }
    }
}

#[cfg(test)]
#[path = "module_names_tests.rs"]
mod tests;
