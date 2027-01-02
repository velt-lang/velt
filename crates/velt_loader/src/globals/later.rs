//! The globals ([`super`]) a load left out, for the code the program's source generators write,
//! which the load cannot read: what of them that code uses is loaded up front for a check again
//! ([`LoadOptions::preload`](crate::LoadOptions::preload)), as if the generated code were part of
//! the module it is generated for.

use std::path::Path;

use velt_syntax::ast;

use super::{Global, Words};

/// The globals the program doesn't load ([`crate::Loaded::later`]), a conditional one where its std module is.
#[derive(Clone, Default)]
pub struct LaterGlobals(Vec<Later>);

/// One of them: its canonical path, the names that load it and a conditional one's words.
#[derive(Clone)]
struct Later {
    path: String,
    names: Vec<String>,
    words: Vec<String>,
}

impl LaterGlobals {
    /// Those of `globals` which are not one of `modules` (preloaded), for a program that declares
    /// a generated function; `canonical` gives a global's path.
    pub(crate) fn of(
        globals: &[Global],
        modules: &[velt_sema::SourceModule],
        canonical: impl Fn(&Path) -> String,
    ) -> Self {
        if !modules.iter().any(|m| !m.is_std && generates(&m.ast)) {
            return LaterGlobals::default();
        }
        // One loaded with all of std isn't the program's ([`velt_sema::SourceModule::extra`]).
        let of_program = |m: &velt_sema::SourceModule| m.is_std && !m.extra;
        let loaded = |path: &str| modules.iter().any(|m| of_program(m) && m.path == path);
        let later = globals.iter().filter_map(|g| {
            let path = canonical(&g.file);
            let words = match &g.when {
                Some((module, words)) => loaded(module).then(|| words.clone())?,
                None => vec![],
            };
            let names = g.names.clone();
            (!loaded(&path)).then_some(Later { path, names, words })
        });
        LaterGlobals(later.collect())
    }

    /// Those a load of `modules` left out, read from the std root `std` again: for a caller that has
    /// no more of the load (the language server's).
    pub fn of_loaded(std: &Path, modules: &[velt_sema::SourceModule]) -> Self {
        let globals = super::global_modules(std, |file| {
            let src = vpm::probe::read_to_string(file).ok()?;
            let (module, _) = velt_syntax::parse_file(velt_common::FileId(0), &src);
            Some((src, module))
        });
        let canonical = |file: &Path| crate::locate::Origin::Std(std.to_path_buf()).canonical(file);
        Self::of(&globals, modules, canonical)
    }

    /// The paths of those the code `text`, parsed as `module`, uses; `declaring`: the module it
    /// is generated for, whose own names hide the globals'.
    pub fn used_by(
        &self,
        text: &str,
        module: &ast::Module,
        declaring: Option<&ast::Module>,
    ) -> Vec<String> {
        if self.0.is_empty() {
            return vec![];
        }
        let said = Words::of(text);
        let mut own = super::bound_names(module);
        own.extend(declaring.map(super::bound_names).unwrap_or_default());
        let mut stripped = None;
        (self.0.iter())
            .filter(|g| {
                super::names_any(&g.names, (&said, module), &own, &mut stripped)
                    || super::says_any(&said, module, &g.words)
            })
            .map(|g| g.path.clone())
            .collect()
    }
}

/// Whether `module` declares a generated function (`declare generated("…") function`).
fn generates(module: &ast::Module) -> bool {
    let declares =
        |i: &ast::Item| matches!(&i.kind, ast::ItemKind::Function(f) if f.sig.generator.is_some());
    module.items.iter().any(declares)
}
